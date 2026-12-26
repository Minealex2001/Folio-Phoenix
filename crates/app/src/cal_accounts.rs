//! Calendar accounts (iCloud, CalDAV, Microsoft, Google) on the app side: the HTTP client
//! the providers use, signing in (discovery and the list of calendars), storing an account with its
//! calendars and its secret, and syncing one calendar of an account (first the changes made here,
//! then the server's). Screens call these from the background executor: everything here blocks.
//!
//! Rules (owner, 2026-12-12): read and write; every calendar of an account is shown and can be
//! hidden; when an event changed both here and on the server the server wins and the local change is
//! kept aside as a conflict («Recuperar»); the secret lives where `acct_secrets` says, never in the
//! account's config.

use folio_i18n::tr;
use std::path::Path;
use std::sync::Arc;
use web_time::Duration;

use anyhow::{Result, anyhow};
use folio_core::calendar::caldav::CalDavProvider;
use folio_core::calendar::{google::GoogleProvider, graph::GraphProvider};
use folio_core::calendar::model::PALETTE;
use folio_core::calendar::{
    Account, AccountStatus, Credentials, ExternalItem, FetchError, FetchErrorKind, HttpClient, HttpRequest, HttpResponse, Registry, RemoteCalendar, SeriesScope, Source,
    SyncState, WriteOp,
};
use folio_secrets::Place;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::acct_secrets;
use crate::cal_model as m;
use crate::writer::WriterHandle;

// ------------------------------------------------------------------ log helpers

/// The host of an address, for the log: a calendar address may carry a token in its path.
pub fn host_of(url: &str) -> crate::diag::Value {
    let host = url.trim().parse::<ureq::http::Uri>().ok().and_then(|u| u.host().map(str::to_string));
    crate::diag::text(host.unwrap_or_else(|| "-".into()))
}

/// A calendar provider as a fixed word.
pub fn provider_word(p: &str) -> &'static str {
    match p {
        "ics" => "ics",
        "caldav" => "caldav",
        "icloud" => "icloud",
        "microsoft" => "microsoft",
        "google" => "google",
        "system" | "syscal" => "system",
        crate::syscal::FAR => "system of another computer",
        _ if crate::syscal::is_system(p) => "system",
        _ => "other",
    }
}

/// A fetch error's class as a fixed word.
pub fn kind_word(k: FetchErrorKind) -> crate::diag::Value {
    match k {
        FetchErrorKind::Offline => "offline",
        FetchErrorKind::NotFound => "not found",
        FetchErrorKind::Auth => "access denied",
        FetchErrorKind::BadData => "bad data",
        FetchErrorKind::Config => "config",
        FetchErrorKind::Other => "other",
        FetchErrorKind::AuthExpired => "session expired",
        FetchErrorKind::Conflict => "conflict",
        FetchErrorKind::Throttled { .. } => "throttled by the server",
        FetchErrorKind::SyncTokenInvalid => "invalid sync token",
    }
    .into()
}

// ------------------------------------------------------------------ HTTP

const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
const HTTP_CONNECT: Duration = Duration::from_secs(10);
const HTTP_MAX: u64 = 50 * 1024 * 1024;

/// The providers' HTTP client: any method, no automatic redirects (the CalDAV code follows them and
/// decides where the credentials may go), every status is an answer, a time-out and a size cap.
/// Nothing about a request (body, `Authorization`) is ever logged.
pub struct UreqClient {
    agent: ureq::Agent,
}

impl UreqClient {
    pub fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .timeout_global(Some(HTTP_TIMEOUT))
            .timeout_connect(Some(HTTP_CONNECT))
            .user_agent("Folio")
            .build()
            .into();
        Self { agent }
    }
}

impl HttpClient for UreqClient {
    fn send(&self, req: HttpRequest) -> Result<HttpResponse, FetchError> {
        if !crate::attach::is_http_url(&req.url) {
            crate::diag::warn("accounts: address rejected (not http or https)", &[]);
            return Err(FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-http-only")));
        }
        let t0 = web_time::Instant::now();
        let (method, host) = (req.method.clone(), host_of(&req.url));
        let mut b = ureq::http::Request::builder().method(req.method.as_str()).uri(req.url.as_str());
        for (k, v) in &req.headers {
            b = b.header(k.as_str(), v.as_str());
        }
        let r = b.body(req.body).map_err(|_| FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-bad-url")))?;
        let mut resp = self.agent.run(r).map_err(|e| {
            use ureq::Error as E;
            let detail = if matches!(e, E::BadUri(_)) { crate::diag::text("invalid address") } else { crate::diag::err(&e) };
            crate::diag::warn("accounts: HTTP request failed", &[("method", crate::diag::text(&method)), ("host", host.clone()), ("error", detail), ("ms", crate::diag::since(t0))]);
            match e {
                E::Timeout(_) => FetchError::new(FetchErrorKind::Offline, tr!("cal-accounts-timeout")),
                E::BadUri(_) => FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-bad-url")),
                E::HostNotFound => FetchError::new(FetchErrorKind::Offline, tr!("cal-accounts-no-host")),
                _ => FetchError::new(FetchErrorKind::Offline, tr!("cal-accounts-offline")),
            }
        })?;
        let status = resp.status().as_u16();
        let headers = resp.headers().iter().map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string())).collect();
        let body = resp
            .body_mut()
            .with_config()
            .limit(HTTP_MAX)
            .read_to_vec()
            .map_err(|e| {
                crate::diag::warn("accounts: HTTP response cut off or too large", &[("method", crate::diag::text(&method)), ("host", host.clone()), ("status", status.into()), ("error", crate::diag::err(&e))]);
                FetchError::new(FetchErrorKind::Offline, tr!("cal-accounts-cut-off"))
            })?;
        if status >= 400 {
            // The server's own words about the failure (never a calendar: those answer 2xx).
            let said = String::from_utf8_lossy(&body[..body.len().min(600)]).into_owned();
            crate::diag::warn("accounts: server answered with an error", &[("method", crate::diag::text(&method)), ("host", host), ("status", status.into()), ("bytes", body.len().into()), ("ms", crate::diag::since(t0)), ("server_text", crate::diag::text(said))]);
        } else {
            crate::diag::debug("accounts: HTTP request", &[("method", crate::diag::text(&method)), ("host", host), ("status", status.into()), ("bytes", body.len().into()), ("ms", crate::diag::since(t0))]);
        }
        Ok(HttpResponse { status, headers, body })
    }
}

/// The account providers, added to the app's registry (`cal_data::registry`).
pub fn register(reg: Registry) -> Registry {
    let http: Arc<dyn HttpClient> = Arc::new(UreqClient::new());
    let zone = local_zone();
    reg.with(Arc::new(CalDavProvider::caldav(http.clone()).with_local_zone(zone.clone())))
        .with(Arc::new(CalDavProvider::icloud(http.clone()).with_local_zone(zone.clone())))
        .with(Arc::new(graph_provider(http.clone()).with_local_zone(zone.clone())))
        .with(Arc::new(google_provider(http).with_local_zone(zone)))
        .with(Arc::new(crate::syscal::SystemProvider::new(crate::syscal::backend())))
}

/// The system's zone, when the built-in zone table knows it: events of accounts are written in it, so
/// a weekly meeting keeps its local hour across daylight saving changes. Otherwise (or unreadable):
/// `None`, and they are written in UTC as before.
pub fn local_zone() -> Option<String> {
    #[cfg(debug_assertions)]
    if let Ok(z) = std::env::var("FOLIO_TEST_ZONE") {
        return Some(z).filter(|z| folio_core::calendar::tz::known_builtin(z));
    }
    iana_time_zone::get_timezone().ok().filter(|z| folio_core::calendar::tz::known_builtin(z))
}

fn graph_provider(http: Arc<dyn HttpClient>) -> GraphProvider {
    let p = GraphProvider::new(http);
    // Debug builds may talk to a local fake Graph (`FOLIO_MS_TEST_GRAPH=http://127.0.0.1:<port>`).
    #[cfg(debug_assertions)]
    if let Some(base) = std::env::var("FOLIO_MS_TEST_GRAPH").ok().filter(|v| !v.is_empty()) {
        return p.with_base(base);
    }
    p
}

fn google_provider(http: Arc<dyn HttpClient>) -> GoogleProvider {
    let p = GoogleProvider::new(http);
    // Debug builds may talk to a local fake (`FOLIO_GOOGLE_TEST_API=http://127.0.0.1:<port>`).
    #[cfg(debug_assertions)]
    if let Some(base) = std::env::var("FOLIO_GOOGLE_TEST_API").ok().filter(|v| !v.is_empty()) {
        return p.with_base(base);
    }
    p
}

/// The client for sign-in calls (the token endpoints).
pub fn http() -> &'static UreqClient {
    static C: std::sync::OnceLock<UreqClient> = std::sync::OnceLock::new();
    C.get_or_init(UreqClient::new)
}

/// Whether an account signs in through the service's page (its secret is a refresh token).
pub fn is_oauth(provider: &str) -> bool {
    crate::cal_oauth::Service::of(provider).is_some()
}

/// Whether an account keeps a secret at all. The system calendar has none: the system's permission
/// is its only key.
pub fn has_secret(provider: &str) -> bool {
    !crate::syscal::is_system(provider) && !crate::syscal::is_far(provider)
}

/// «Sincronizar cada» for the calendars of a new account, in minutes: the system calendar is local
/// and cheap to read, a server is not.
pub fn default_interval(provider: &str) -> u32 {
    if crate::syscal::is_system(provider) { 5 } else { 15 }
}

fn now_ms() -> i64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

// ------------------------------------------------------------------ pure helpers

/// The id a notebook is known by: the name of its folder (`notebooks/<id>/notebook.db`).
pub fn notebook_id(db: &Path) -> String {
    db.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "libreta".into())
}

/// The palette key closest to a server colour (`#RRGGBB` or `#RRGGBBAA`), by hue; grey-ish colours
/// become "neutral". `None` (no colour): the next free one is chosen by the caller.
pub fn palette_for(hex: &str) -> Option<&'static str> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() < 6 || !h.is_char_boundary(6) {
        return None;
    }
    let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(|v| v as f32 / 255.0);
    let (r, g, b) = (p(0)?, p(2)?, p(4)?);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    if max - min < 0.12 {
        return Some("neutral");
    }
    let d = max - min;
    let hue = if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    Some(match hue {
        h if !(15.0..345.0).contains(&h) => "danger",
        h if h < 65.0 => "warning",
        h if h < 160.0 => "success",
        h if h < 250.0 => "info",
        h if h < 300.0 => "violet",
        _ => "danger",
    })
}

/// A colour key for each calendar: the server's when it has one, otherwise the palette in order,
/// skipping those already used.
pub fn colors_for(cals: &[RemoteCalendar], used: &[String]) -> Vec<&'static str> {
    let mut taken: Vec<&str> = used.iter().map(|s| s.as_str()).collect();
    cals.iter()
        .map(|c| {
            let k = c.color.as_deref().and_then(palette_for).unwrap_or_else(|| {
                PALETTE.iter().copied().find(|p| *p != "neutral" && !taken.contains(p)).unwrap_or(PALETTE[1])
            });
            taken.push(k);
            k
        })
        .collect()
}

/// The user name stored with an account (needed to build its credentials).
pub fn account_user(a: &Account) -> String {
    a.config.get("user").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| a.display.clone())
}

/// Where the account's secret lives.
pub fn account_place(a: &Account) -> Place {
    acct_secrets::place_of(a.config.get("secret").and_then(Value::as_str).unwrap_or("session"))
}

/// The source that receives new events of an account (`config.default_source`).
pub fn default_source(a: &Account) -> Option<String> {
    a.config.get("default_source").and_then(Value::as_str).map(str::to_string)
}

/// Whether new events can be made in this source from Folio: a calendar of an account that the
/// server lets the user write (stored when the account was connected).
pub fn writable(s: &Source) -> bool {
    // A browser cannot send anything to an account.
    !cfg!(target_arch = "wasm32") && s.config.get("writable").and_then(Value::as_bool) == Some(true)
}

/// Words a sign-in error the way the dialogs say it.
pub fn sign_in_message(provider: &str, e: &FetchError) -> String {
    match e.kind {
        FetchErrorKind::Auth | FetchErrorKind::AuthExpired if provider == "icloud" => {
            tr!("cal-accounts-apple-password")
        }
        FetchErrorKind::Auth | FetchErrorKind::AuthExpired if provider == "microsoft" => tr!("cal-accounts-ms-denied"),
        FetchErrorKind::Auth | FetchErrorKind::AuthExpired if provider == "google" => tr!("cal-accounts-google-denied"),
        FetchErrorKind::Auth | FetchErrorKind::AuthExpired => tr!("cal-accounts-server-denied"),
        FetchErrorKind::Offline => tr!("cal-accounts-connect-failed", detail = e.message.as_str()),
        FetchErrorKind::NotFound | FetchErrorKind::Config => tr!("cal-accounts-no-calendars", detail = e.message.as_str()),
        _ => e.message.clone(),
    }
}

// ------------------------------------------------------------------ signing in

/// What a successful sign-in found, before anything is stored.
pub struct Found {
    pub account: Account,
    pub calendars: Vec<RemoteCalendar>,
    pub password: Zeroizing<String>,
}

/// The system calendar: check the permission (the system may show its prompt and this waits for the
/// answer) and list its calendars. Nothing is stored. Blocking.
pub fn sign_in_system(reg: &Registry) -> Result<Found, FetchError> {
    let p = reg.get(crate::syscal::PROVIDER).ok_or_else(|| FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-no-account-type")))?;
    let draft = Account { id: format!("acc_{}", crate::ids::uuid_v4()), provider: crate::syscal::PROVIDER.into(), display: String::new(), config: json!({}) };
    let cred = Credentials::new("", "");
    let account = p.discover(&draft, &cred).map_err(|e| log_sign_in("system", &e))?;
    let calendars = p.list_calendars(&account, &cred).map_err(|e| log_sign_in("system", &e))?;
    crate::diag::info("calendar: system account checked", &[("calendars", calendars.len().into())]);
    Ok(Found { account, calendars, password: Zeroizing::new(String::new()) })
}

/// Check the sign-in and list the calendars. Nothing is stored. Blocking.
pub fn sign_in(reg: &Registry, provider: &str, server: &str, user: &str, password: Zeroizing<String>) -> Result<Found, FetchError> {
    let p = reg.get(provider).ok_or_else(|| FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-no-account-type")))?;
    let mut cfg = serde_json::Map::new();
    cfg.insert("user".into(), json!(user.trim()));
    if !server.trim().is_empty() {
        cfg.insert("url".into(), json!(server.trim()));
    }
    let draft = Account { id: format!("acc_{}", crate::ids::uuid_v4()), provider: provider.into(), display: user.trim().into(), config: Value::Object(cfg) };
    let cred = Credentials::new(user.trim(), password.as_str());
    let t0 = web_time::Instant::now();
    let word = provider_word(provider);
    crate::diag::info("accounts: signing in", &[("kind", word.into()), ("host", host_of(server)), ("with_address", (!server.trim().is_empty()).into())]);
    let account = p.discover(&draft, &cred).map_err(|e| log_sign_in(word, &e))?;
    let calendars = p.list_calendars(&account, &cred).map_err(|e| log_sign_in(word, &e))?;
    crate::diag::info("accounts: signed in", &[("kind", word.into()), ("calendars", calendars.len().into()), ("ms", crate::diag::since(t0))]);
    Ok(Found { account, calendars, password })
}

/// After the browser sign-in ([`crate::cal_oauth::sign_in`]): who signed in and their calendars.
/// The secret kept is the refresh token. Nothing is stored. Blocking.
pub fn sign_in_oauth(reg: &Registry, provider: &str, tokens: crate::cal_oauth::Tokens) -> Result<Found, FetchError> {
    let p = reg.get(provider).ok_or_else(|| FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-no-account-type")))?;
    let refresh = tokens.refresh.clone().ok_or_else(|| FetchError::new(FetchErrorKind::BadData, if provider == "google" { tr!("cal-accounts-google-no-session") } else { tr!("cal-accounts-ms-no-session") }))?;
    let draft = Account { id: format!("acc_{}", crate::ids::uuid_v4()), provider: provider.into(), display: String::new(), config: json!({}) };
    let cred = Credentials::new("", tokens.access.as_str());
    let word = provider_word(provider);
    let account = p.discover(&draft, &cred).map_err(|e| log_sign_in(word, &e))?;
    let calendars = p.list_calendars(&account, &cred).map_err(|e| log_sign_in(word, &e))?;
    crate::diag::info("accounts: signed in with the browser", &[("kind", word.into()), ("calendars", calendars.len().into())]);
    crate::cal_oauth::remember_access(&account.id, &tokens);
    Ok(Found { account, calendars, password: refresh })
}

/// After signing in again through the browser: check that it is the same account and keep its new
/// refresh token. Blocking.
pub fn reauth_oauth(reg: &Registry, writer: &WriterHandle, db: &Path, account: &Account, tokens: crate::cal_oauth::Tokens) -> Result<(), FetchError> {
    let keep = crate::cal_oauth::Tokens { access: tokens.access.clone(), refresh: None, expires_ms: tokens.expires_ms };
    let found = sign_in_oauth(reg, &account.provider, tokens)?;
    crate::cal_oauth::forget_access(&found.account.id);
    let (was, now) = (account_user(account), account_user(&found.account));
    if !was.eq_ignore_ascii_case(&now) {
        crate::diag::warn("accounts: signed in with a different account than the one being renewed", &[("kind", provider_word(&account.provider).into())]);
        return Err(FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-other-account", now = now.as_str(), was = was.as_str())));
    }
    update_secret(writer, db, account, &found.password).map_err(other)?;
    crate::cal_oauth::remember_access(&account.id, &keep);
    Ok(())
}

fn log_sign_in(word: &'static str, e: &FetchError) -> FetchError {
    crate::diag::warn("accounts: could not sign in", &[("kind", word.into()), ("class", kind_word(e.kind)), ("error", crate::diag::text(&e.message))]);
    e.clone()
}

/// One calendar as the user left it in «Elige qué calendarios ver».
#[derive(Clone, Debug)]
pub struct Chosen {
    pub remote: RemoteCalendar,
    pub name: String,
    pub color: String,
    pub visible: bool,
}

/// Store a new account: its secret first (where `place` says), then the account and one source per
/// calendar in one writer job. `default_remote` is the calendar new events go to. Returns the
/// account id. On a failure nothing is left half-stored (the secret is removed again). An account
/// without a secret ([`has_secret`]) stores none and its config says nothing about one.
pub fn save_account(
    writer: &WriterHandle,
    db: &Path,
    place: Place,
    mut found: Found,
    chosen: Vec<Chosen>,
    default_remote: Option<String>,
    sort: i64,
) -> Result<String> {
    let nb = notebook_id(db);
    let key = folio_secrets::account_key(&nb, &found.account.id);
    let secret = has_secret(&found.account.provider);
    let store = acct_secrets::store_for(place, db, writer);
    if secret && let Err(e) = store.put(&key, found.password.as_bytes()) {
        crate::diag::error("accounts: could not save the account access", &[("kind", provider_word(&found.account.provider).into()), ("place", crate::diag::text(acct_secrets::place_key(place))), ("error", crate::diag::err(&e))]);
        return Err(anyhow!("{e}"));
    }
    let every = default_interval(&found.account.provider);
    let mut sources = Vec::new();
    for (i, c) in chosen.iter().enumerate() {
        let mut s = crate::cal_data::new_source(&found.account.provider, &c.name, json!({ "writable": c.remote.writable }), &c.color, every, sort * 100 + i as i64);
        s.visible = c.visible;
        sources.push((s, c.remote.id.clone()));
    }
    let (found_provider, n_sources) = (found.account.provider.clone(), sources.len());
    let default_source = default_remote.and_then(|r| sources.iter().find(|(_, rid)| *rid == r).map(|(s, _)| s.id.clone()));
    if let Some(obj) = found.account.config.as_object_mut() {
        if secret {
            obj.insert("secret".into(), json!(acct_secrets::place_key(place)));
        }
        if let Some(d) = &default_source {
            obj.insert("default_source".into(), json!(d));
        }
    }
    let account = found.account.clone();
    let id = account.id.clone();
    let r = writer
        .run_job_now("account", move |s| {
            s.cal_put_account(&account, sort)?;
            for (src, remote) in &sources {
                s.cal_put_account_source(src, &account.id, remote)?;
            }
            Ok(())
        })
        .recv_timeout(Duration::from_secs(20))
        .map_err(|_| anyhow!(tr!("cal-accounts-no-answer")))
        .and_then(|r| r.map_err(|e| anyhow!(e)));
    if let Err(e) = r {
        crate::diag::error("accounts: could not save the account in the notebook", &[("kind", provider_word(&found_provider).into()), ("error", crate::diag::err(&e))]);
        if secret {
            let _ = store.delete(&key);
        }
        return Err(e);
    }
    crate::diag::info("accounts: account saved", &[("kind", provider_word(&found_provider).into()), ("account", crate::diag::text(&id)), ("calendars", n_sources.into()), ("secret_in", crate::diag::text(if secret { acct_secrets::place_key(place) } else { "-" }))]);
    Ok(id)
}

/// Replace the secret of an existing account after «Volver a iniciar sesión» and mark it ok.
pub fn update_secret(writer: &WriterHandle, db: &Path, account: &Account, password: &str) -> Result<()> {
    let key = folio_secrets::account_key(&notebook_id(db), &account.id);
    // An account that came from another computer has no place for its access here yet.
    let new_place = account.config.get("secret").is_none().then(|| {
        acct_secrets::probe_keyring();
        acct_secrets::best_place(crate::keys::is_encrypted(db))
    });
    acct_secrets::store_for(new_place.unwrap_or_else(|| account_place(account)), db, writer).put(&key, password.as_bytes()).map_err(|e| {
        crate::diag::error("accounts: could not save the new access", &[("kind", provider_word(&account.provider).into()), ("error", crate::diag::err(&e))]);
        anyhow!("{e}")
    })?;
    crate::diag::info("accounts: access renewed, the account is fine again", &[("kind", provider_word(&account.provider).into()), ("account", crate::diag::text(&account.id))]);
    let id = account.id.clone();
    run(writer, move |s| {
        if let (Some(place), Some(mut a)) = (new_place, s.cal_account(&id)?) {
            if let Some(o) = a.account.config.as_object_mut() {
                o.insert("secret".into(), json!(acct_secrets::place_key(place)));
            }
            s.cal_put_account(&a.account, a.sort)?;
        }
        s.cal_set_account_status(&id, AccountStatus::Ok, None)
    })
}

/// An account was deleted on another computer: its password or token goes from this one too.
pub fn forget_secret(writer: &WriterHandle, db: &Path, account: &str, place: &str) {
    let key = folio_secrets::account_key(&notebook_id(db), account);
    crate::cal_oauth::forget_access(account);
    if let Err(e) = acct_secrets::store_for(acct_secrets::place_of(place), db, writer).delete(&key) {
        crate::diag::warn("accounts: could not delete the saved access", &[("account", crate::diag::text(account)), ("error", crate::diag::err(&e))]);
    }
}

/// [`forget_secret`] for a notebook that is not open.
pub fn forget_secret_closed(db: &Path, account: &str, place: &str) {
    let key = folio_secrets::account_key(&notebook_id(db), account);
    crate::cal_oauth::forget_access(account);
    if let Err(e) = acct_secrets::delete_closed(acct_secrets::place_of(place), db, &key) {
        crate::diag::warn("accounts: could not delete the saved access", &[("account", crate::diag::text(account)), ("error", crate::diag::err(&e))]);
    }
}

/// Forget an account in this notebook: its calendars, events, pending changes and secret. Nothing is
/// deleted on the server.
pub fn delete_account(writer: &WriterHandle, db: &Path, account: &Account) -> Result<()> {
    let id = account.id.clone();
    run(writer, move |s| s.cal_delete_account(&id)).inspect_err(|e| crate::diag::warn("accounts: could not delete the account", &[("account", crate::diag::text(&account.id)), ("error", crate::diag::err(e))]))?;
    if has_secret(&account.provider) {
        let key = folio_secrets::account_key(&notebook_id(db), &account.id);
        if let Err(e) = acct_secrets::store_for(account_place(account), db, writer).delete(&key) {
            crate::diag::warn("accounts: could not delete the saved access", &[("account", crate::diag::text(&account.id)), ("error", crate::diag::err(&e))]);
        }
    }
    crate::diag::info("accounts: account forgotten in this notebook", &[("kind", provider_word(&account.provider).into()), ("account", crate::diag::text(&account.id))]);
    crate::cal_oauth::forget_access(&account.id);
    Ok(())
}

fn run<T: Send + 'static>(writer: &WriterHandle, f: impl FnOnce(&mut folio_store::Store) -> Result<T> + Send + 'static) -> Result<T> {
    writer
        .run_job_now("account", f)
        .recv_timeout(Duration::from_secs(20))
        .map_err(|_| anyhow!(tr!("cal-accounts-no-answer")))?
        .map_err(|e| anyhow!(e))
}

/// The credentials of an account, read right before a call. `None`: the secret is gone (a session
/// secret after a restart, a keyring entry removed by hand): the account needs a new sign-in.
pub fn credentials(db: &Path, writer: &WriterHandle, account: &Account) -> Result<Option<Credentials>, FetchError> {
    if !has_secret(&account.provider) {
        return Ok(Some(Credentials::new("", "")));
    }
    // Two calendars of one account renew its access one after the other: the second finds the new
    // access token cached instead of renewing with a refresh token the first just replaced.
    let lock = one_at_a_time(&format!("account:{}", account.id));
    let _turn = lock.lock().unwrap_or_else(|e| e.into_inner());
    let key = folio_secrets::account_key(&notebook_id(db), &account.id);
    let store = acct_secrets::store_for(account_place(account), db, writer);
    let secret = match store.get(&key) {
        Ok(Some(v)) => Zeroizing::new(String::from_utf8_lossy(&v).into_owned()),
        Ok(None) => {
            crate::diag::warn("accounts: no saved access (sign in again)", &[("kind", provider_word(&account.provider).into()), ("account", crate::diag::text(&account.id)), ("place", crate::diag::text(acct_secrets::place_key(account_place(account))))]);
            return Ok(None);
        }
        Err(e) => {
            crate::diag::error("accounts: could not read the saved access", &[("kind", provider_word(&account.provider).into()), ("place", crate::diag::text(acct_secrets::place_key(account_place(account)))), ("error", crate::diag::err(&e))]);
            return Err(FetchError::new(FetchErrorKind::Other, tr!("cal-accounts-read-secret-failed", detail = e.to_string())));
        }
    };
    if !is_oauth(&account.provider) {
        return Ok(Some(Credentials::new(account_user(account), secret.as_str())));
    }
    // The secret is a refresh token: hand out a current access token, renewing it (and keeping the
    // new refresh token Microsoft sends back) when the cached one is about to expire.
    let now = now_ms();
    if let Some(access) = crate::cal_oauth::cached_access(&account.id, now) {
        return Ok(Some(Credentials::new(account_user(account), access.as_str())));
    }
    let service = crate::cal_oauth::Service::of(&account.provider).ok_or_else(|| FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-no-account-type")))?;
    let t = crate::cal_oauth::refresh(service, http(), &secret, now)?;
    if let Some(r) = &t.refresh
        && r.as_str() != secret.as_str()
    {
        store.put(&key, r.as_bytes()).map_err(|e| {
            crate::diag::error("accounts: could not save the new refresh token", &[("error", crate::diag::err(&e))]);
            FetchError::new(FetchErrorKind::Other, tr!("cal-accounts-save-secret-failed", detail = e.to_string()))
        })?;
    }
    crate::cal_oauth::remember_access(&account.id, &t);
    Ok(Some(Credentials::new(account_user(account), t.access.as_str())))
}

// ------------------------------------------------------------------ changes made here

/// The cached item `id` of a source. A create that the server already accepted lives under the
/// server's id; CalDAV names it `<id>.ics` in the calendar, so that name is looked for as well.
fn find_item(s: &folio_store::Store, source_id: &str, id: &str) -> Result<Option<ExternalItem>> {
    if let Some((it, _)) = s.cal_source_item(source_id, id)? {
        return Ok(Some(it));
    }
    let suffix = format!("/{id}.ics");
    for (sid, it) in s.cal_source_items_between(i64::MIN / 4, i64::MAX / 4)? {
        if sid == source_id && it.external_id.ends_with(&suffix) {
            return Ok(Some(it));
        }
    }
    Ok(None)
}

/// Queue a change to an event of an account's calendar (it shows at once, marked as pending, and
/// goes to the server at the next sync of that calendar). Returns the changes that undo it.
pub fn local_change(writer: &WriterHandle, source_id: &str, op: WriteOp) -> Result<Vec<WriteOp>> {
    let src = source_id.to_string();
    run(writer, move |s| {
        let id = op.id().to_string();
        let before = find_item(s, &src, &id)?;
        let op = match (op, &before) {
            // The id may have changed when the server accepted it.
            (WriteOp::Update { etag, data, scope, .. }, Some(b)) => WriteOp::Update { id: b.external_id.clone(), etag, data, scope },
            (WriteOp::Delete { etag, scope, .. }, Some(b)) => WriteOp::Delete { id: b.external_id.clone(), etag, scope },
            (op, _) => op,
        };
        let undo = match (&op, before) {
            (WriteOp::Create { id, .. }, _) => vec![WriteOp::Delete { id: id.clone(), etag: None, scope: SeriesScope::All }],
            (WriteOp::Update { id, .. }, Some(b)) => vec![WriteOp::Update { id: id.clone(), etag: None, data: b.data, scope: SeriesScope::All }],
            (WriteOp::Delete { .. }, Some(b)) => {
                let mut data = b.data;
                data.raw = None;
                vec![WriteOp::Create { id: crate::ids::uuid_v4(), data }]
            }
            _ => vec![],
        };
        s.cal_local_change(&src, op)?;
        Ok(undo)
    })
}

/// Undo changes made with [`local_change`].
pub fn undo_changes(writer: &WriterHandle, source_id: &str, ops: Vec<WriteOp>) -> Result<()> {
    for op in ops {
        local_change(writer, source_id, op)?;
    }
    Ok(())
}

/// The cached copy of an event of an account's calendar, to open it in the sheet or move it.
pub fn cached_item(db: &Path, source_id: &str, id: &str) -> Result<Option<ExternalItem>> {
    find_item(&crate::opener::open_reader(db)?, source_id, id)
}

// ------------------------------------------------------------------ syncing

/// A lock per key (a calendar or an account), shared by every thread of the process.
fn one_at_a_time(key: &str) -> Arc<std::sync::Mutex<()>> {
    static LOCKS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Arc<std::sync::Mutex<()>>>>> = std::sync::OnceLock::new();
    let mut all = LOCKS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    all.entry(key.to_string()).or_default().clone()
}

/// What syncing one calendar did.
#[derive(Clone, Debug, Default)]
pub struct Synced {
    pub sent: usize,
    pub conflicts: usize,
    pub warnings: Vec<String>,
}

/// Sync one calendar of an account: send the queued changes, then fetch the server's. Stores the
/// outcome on the source (and on the account when the sign-in is no longer valid). Blocking.
pub fn sync_source(reg: &Registry, writer: &WriterHandle, db: &Path, source: &Source, now_ms: i64) -> Result<Synced, FetchError> {
    // The background sync, «Sincronizar ahora» and a change made here can meet on one calendar: they
    // take turns, or a queued new event could be sent twice.
    let lock = one_at_a_time(&format!("source:{}", source.id));
    let _turn = lock.lock().unwrap_or_else(|e| e.into_inner());
    let oauth = is_oauth(&source.provider);
    let word = provider_word(&source.provider);
    let t0 = web_time::Instant::now();
    crate::diag::info("calendar: sync starting", &[("kind", word.into()), ("source", crate::diag::text(&source.id)), ("interval_min", source.interval_min.into()), ("last_ok_ago_s", source.last_ok_ms.map(|t| (now_ms - t) / 1000).into())]);
    let mut r = sync_inner(reg, writer, db, source, !oauth);
    if oauth && matches!(&r, Err(e) if e.kind == FetchErrorKind::AuthExpired) {
        // An access token refused before its time (revoked, clock skew): once more with a new one
        // before asking the user to sign in again.
        crate::diag::info("calendar: access rejected early, retrying with a new one", &[("kind", word.into()), ("attempt", 2.into())]);
        r = sync_inner(reg, writer, db, source, true);
    }
    match &r {
        Ok(o) => crate::diag::info(
            "calendar: sync finished",
            &[("kind", word.into()), ("source", crate::diag::text(&source.id)), ("sent", o.sent.into()), ("conflicts", o.conflicts.into()), ("read_warnings", o.warnings.len().into()), ("ms", crate::diag::since(t0))],
        ),
        Err(e) => {
            let retry = if let FetchErrorKind::Throttled { retry_after_s } = e.kind { retry_after_s } else { None };
            crate::diag::warn(
                "calendar: sync failed",
                &[("kind", word.into()), ("source", crate::diag::text(&source.id)), ("class", kind_word(e.kind)), ("error", crate::diag::text(&e.message)), ("retry_after_s", retry.into()), ("ms", crate::diag::since(t0))],
            );
        }
    }
    let id = source.id.clone();
    match &r {
        Ok(_) => {
            let _ = run(writer, move |s| s.cal_set_source_status(&id, now_ms, Some(now_ms), None));
        }
        Err(e) => {
            let packed = m::pack_error(e.kind, &e.message);
            let _ = run(writer, move |s| s.cal_set_source_status(&id, now_ms, None, Some(&packed)));
        }
    }
    r
}

/// Refresh one source of the calendar screen: a calendar of an account syncs with its account, any
/// other source (an ICS subscription) is fetched whole. The answer is the name the source gave itself
/// (only subscriptions have one).
pub fn refresh(reg: &Registry, writer: &WriterHandle, db: &Path, source: &Source, now_ms: i64) -> Result<Option<String>, FetchError> {
    let linked = crate::opener::open_reader(db).ok().and_then(|r| r.cal_source_link(&source.id).ok().flatten()).is_some();
    if linked {
        sync_source(reg, writer, db, source, now_ms).map(|_| None)
    } else {
        crate::cal_data::refresh_source(reg, writer, source, now_ms)
    }
}

fn other(e: anyhow::Error) -> FetchError {
    FetchError::new(FetchErrorKind::Other, format!("{e:#}"))
}

/// `last_try`: a refused sign-in marks the account «Volver a iniciar sesión» (otherwise the caller
/// tries again with a new access token first).
fn sync_inner(reg: &Registry, writer: &WriterHandle, db: &Path, source: &Source, last_try: bool) -> Result<Synced, FetchError> {
    let reader = crate::opener::open_reader(db).map_err(other)?;
    let link = reader.cal_source_link(&source.id).map_err(other)?.ok_or_else(|| FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-no-source-account")))?;
    let stored = reader.cal_account(&link.account_id).map_err(other)?.ok_or_else(|| FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-account-gone")))?;
    if stored.status == AccountStatus::Reauth {
        return Err(FetchError::new(FetchErrorKind::AuthExpired, tr!("cal-accounts-sign-in-again")));
    }
    let account = stored.account;
    let p = reg.get(&account.provider).ok_or_else(|| FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-no-account-type")))?;
    let system = crate::syscal::is_system(&account.provider);
    let reauth = |msg: &str| {
        crate::diag::warn("calendar: the account needs to sign in again or get permission", &[("kind", provider_word(&account.provider).into()), ("account", crate::diag::text(&account.id)), ("last_try", last_try.into()), ("reason", crate::diag::text(msg))]);
        if system {
            // The system's permission was taken away (or never given): it comes back from the
            // system's settings, not from a new sign-in. The calendar keeps the error (its kind says
            // «permission») and the account explains it; the next sync tries again.
            return FetchError::new(FetchErrorKind::Auth, msg);
        }
        crate::cal_oauth::forget_access(&account.id);
        if !last_try {
            return FetchError::new(FetchErrorKind::AuthExpired, tr!("cal-accounts-sign-in-again"));
        }
        let (id, msg) = (account.id.clone(), msg.to_string());
        let _ = run(writer, move |s| s.cal_set_account_status(&id, AccountStatus::Reauth, Some(&msg)));
        FetchError::new(FetchErrorKind::AuthExpired, tr!("cal-accounts-sign-in-again"))
    };
    let cred = match credentials(db, writer, &account) {
        Ok(Some(c)) => c,
        Ok(None) => return Err(reauth(&tr!("cal-accounts-no-stored-access"))),
        Err(e) if e.kind == FetchErrorKind::AuthExpired => return Err(reauth(&e.message)),
        Err(e) => return Err(e),
    };
    let mut out = Synced::default();
    // 1. What changed here.
    let pending = reader.cal_outbox(Some(&source.id)).map_err(other)?;
    drop(reader);
    crate::diag::debug("calendar: local changes to send", &[("source", crate::diag::text(&source.id)), ("n", pending.len().into()), ("had_sync_token", link.sync_state.0.is_some().into())]);
    for entry in pending {
        match p.write(&account, &link.remote_id, &entry.op, &cred) {
            Ok(w) => {
                out.sent += 1;
                run(writer, move |s| s.cal_outbox_done(&entry, &w)).map_err(other)?;
            }
            Err(e) if e.kind == FetchErrorKind::Conflict => {
                crate::diag::warn("calendar: conflict sending a change (the server wins, the local change is kept aside)", &[("source", crate::diag::text(&source.id)), ("error", crate::diag::text(&e.message))]);
                out.conflicts += 1;
                run(writer, move |s| s.cal_outbox_conflict(&entry)).map_err(other)?;
            }
            Err(e) if matches!(e.kind, FetchErrorKind::AuthExpired | FetchErrorKind::Auth) => return Err(reauth(&e.message)),
            Err(e) => {
                crate::diag::warn("calendar: could not send a local change", &[("source", crate::diag::text(&source.id)), ("class", kind_word(e.kind)), ("error", crate::diag::text(&e.message))]);
                let msg = e.message.clone();
                run(writer, move |s| s.cal_outbox_failed(&entry, &msg)).map_err(other)?;
                // Offline or throttled: stop here and try again at the next sync.
                return Err(e);
            }
        }
    }
    // 2. What changed on the server.
    let delta = match p.sync(&account, &link.remote_id, &link.sync_state, &cred) {
        Err(e) if e.kind == FetchErrorKind::SyncTokenInvalid => {
            crate::diag::info("calendar: sync token no longer valid, reading everything again", &[("source", crate::diag::text(&source.id))]);
            p.sync(&account, &link.remote_id, &SyncState(None), &cred)
        }
        r => r,
    };
    let delta = match delta {
        Err(e) if matches!(e.kind, FetchErrorKind::AuthExpired | FetchErrorKind::Auth) => return Err(reauth(&e.message)),
        r => r?,
    };
    out.warnings = delta.warnings.clone();
    let (n_up, n_rm, full, token_changed) = (
        delta.changes.iter().filter(|c| matches!(c, folio_core::calendar::Change::Upsert { .. })).count(),
        delta.changes.iter().filter(|c| matches!(c, folio_core::calendar::Change::Remove { .. })).count(),
        delta.full,
        delta.next != link.sync_state,
    );
    let id = source.id.clone();
    let applied = run(writer, move |s| s.cal_apply_delta(&id, &delta)).map_err(other).inspect_err(|e| crate::diag::error("calendar: could not save what the server sent", &[("source", crate::diag::text(&source.id)), ("error", crate::diag::text(&e.message))]))?;
    crate::diag::info(
        "calendar: server changes applied",
        &[("source", crate::diag::text(&source.id)), ("new_or_changed", n_up.into()), ("deleted", n_rm.into()), ("full_read", full.into()), ("sync_token_changed", token_changed.into()), ("conflicts", applied.conflicts.len().into())],
    );
    out.conflicts += applied.conflicts.len();
    if stored.status == AccountStatus::Error {
        let aid = account.id.clone();
        let _ = run(writer, move |s| s.cal_set_account_status(&aid, AccountStatus::Ok, None));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_colours_map_to_the_palette() {
        assert_eq!(palette_for("#FF2968"), Some("danger"));
        assert_eq!(palette_for("#1BADF8FF"), Some("info"));
        assert_eq!(palette_for("#63DA38"), Some("success"));
        assert_eq!(palette_for("#FFCC00"), Some("warning"));
        assert_eq!(palette_for("#CC73E1"), Some("violet"));
        assert_eq!(palette_for("#8E8E93"), Some("neutral"));
        assert_eq!(palette_for("rojo"), None);
        let cal = |c: Option<&str>| RemoteCalendar { id: "x".into(), name: "x".into(), color: c.map(Into::into), writable: true, is_primary: false, change_tag: None };
        let got = colors_for(&[cal(None), cal(Some("#FF2968")), cal(None)], &["accent".into()]);
        assert_eq!(got, vec!["info", "danger", "warning"]);
    }

    #[test]
    fn notebook_ids_come_from_the_folder() {
        assert_eq!(notebook_id(Path::new("/datos/notebooks/abc-123/notebook.db")), "abc-123");
    }

    #[test]
    fn sign_in_errors_are_worded_per_service() {
        let e = FetchError::new(FetchErrorKind::Auth, "401");
        assert!(sign_in_message("icloud", &e).contains("contraseña de app"));
        assert!(sign_in_message("caldav", &e).contains("usuario"));
    }

    fn fake_file(path: &Path, access: &str) {
        let body = format!(
            r##"{{"access":"{access}","calendars":[{{"id":"c1","name":"Trabajo","color":"#3a7bd5","account":"Exchange","events":[{{"id":"e1","title":"Inventada","date":"{}"}}]}},{{"id":"c2","name":"Casa"}}]}}"##,
            {
                let d = now_ms().div_euclid(86_400_000) + 2;
                let (y, m, dd) = folio_core::calendar::date::civil_from_days(d);
                format!("{y:04}-{m:02}-{dd:02}")
            }
        );
        folio_store::fs::write(path, body).unwrap();
    }

    /// The system calendar as an account: no secret anywhere, five-minute syncs, a permission taken
    /// away is an error the account explains (never «Volver a iniciar sesión»), and it comes back by
    /// itself once the permission does; forgetting it removes its events.
    #[test]
    fn a_system_calendar_account_needs_no_secret_and_survives_a_revoked_permission() {
        let dir = tempfile::TempDir::new().unwrap();
        let nb = dir.path().join("notebooks").join("nb-sys");
        folio_store::fs::create_dir_all(&nb).unwrap();
        let db = nb.join("notebook.db");
        drop(folio_store::Store::create(&db, folio_store::StoreOptions::default()).unwrap());
        let writer = crate::writer::WriterHandle::spawn(&db, Default::default()).unwrap();
        let json = dir.path().join("syscal.json");
        fake_file(&json, "granted");
        let reg = Registry::new().with(Arc::new(crate::syscal::SystemProvider::new(Arc::new(crate::syscal::Fake::from_file(&json)))));

        let found = sign_in_system(&reg).expect("sign in");
        assert_eq!(found.calendars.len(), 2);
        assert!(found.calendars.iter().all(|c| !c.writable));
        let chosen: Vec<Chosen> = found.calendars.iter().map(|c| Chosen { remote: c.clone(), name: c.name.clone(), color: "info".into(), visible: true }).collect();
        // The keyring place is asked for on purpose: nothing may be written there.
        let id = save_account(&writer, &db, Place::Keyring, found, chosen, None, 0).expect("save");
        let reader = crate::opener::open_reader(&db).unwrap();
        let acct = reader.cal_account(&id).unwrap().unwrap().account;
        assert!(acct.config.get("secret").is_none(), "{}", acct.config);
        assert!(default_source(&acct).is_none());
        let sources: Vec<Source> = reader.cal_account_sources(&id).unwrap().into_iter().map(|(s, _)| s).collect();
        assert!(sources.iter().all(|s| s.interval_min == 5 && !writable(s)));
        drop(reader);
        let cred = credentials(&db, &writer, &acct).unwrap().expect("credentials without a secret");
        let _ = cred;

        let work = sources.iter().find(|s| s.name.starts_with("Trabajo")).unwrap().clone();
        sync_source(&reg, &writer, &db, &work, 1).expect("sync");
        let reader = crate::opener::open_reader(&db).unwrap();
        let items: Vec<ExternalItem> = reader.cal_source_items_between(i64::MIN / 4, i64::MAX / 4).unwrap().into_iter().filter(|(s, _)| *s == work.id).map(|(_, i)| i).collect();
        assert_eq!(items.len(), 1);
        assert!(!items[0].editable);
        drop(reader);

        // Taken away in the system's settings.
        fake_file(&json, "denied");
        let e = sync_source(&reg, &writer, &db, &work, 2).unwrap_err();
        assert_eq!(e.kind, FetchErrorKind::Auth);
        let reader = crate::opener::open_reader(&db).unwrap();
        assert_eq!(reader.cal_account(&id).unwrap().unwrap().status, AccountStatus::Ok, "never «Volver a iniciar sesión»");
        let src = reader.cal_sources().unwrap().into_iter().find(|s| s.id == work.id).unwrap();
        assert_eq!(m::unpack_error(src.last_error.as_deref().unwrap()), ("auth", crate::syscal::no_access().as_str()));
        drop(reader);

        // Given back: the next sync works and clears the error.
        fake_file(&json, "granted");
        sync_source(&reg, &writer, &db, &src, 3).expect("sync after the permission came back");
        let reader = crate::opener::open_reader(&db).unwrap();
        assert!(reader.cal_sources().unwrap().into_iter().find(|s| s.id == work.id).unwrap().last_error.is_none());
        drop(reader);

        delete_account(&writer, &db, &acct).unwrap();
        let reader = crate::opener::open_reader(&db).unwrap();
        assert!(reader.cal_accounts().unwrap().is_empty());
        assert!(reader.cal_sources().unwrap().is_empty());
        assert!(reader.cal_source_items_between(i64::MIN / 4, i64::MAX / 4).unwrap().is_empty());
    }

    /// The whole account path against a real CalDAV server with at least one calendar: sign in,
    /// store, sync, create an event here and send it, change it on the server and sync it back,
    /// forget the account. Ignored by default; the same variables as the core's server test.
    #[test]
    #[ignore = "needs a CalDAV server: FOLIO_TEST_CALDAV_URL/_USER/_PASS"]
    fn an_account_syncs_both_ways() {
        use folio_core::calendar::{ItemData, When, WriteOp};
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let (Some(url), Some(user), Some(pass)) = (env("FOLIO_TEST_CALDAV_URL"), env("FOLIO_TEST_CALDAV_USER"), env("FOLIO_TEST_CALDAV_PASS")) else {
            return;
        };
        let dir = tempfile::TempDir::new().unwrap();
        let nb = dir.path().join("notebooks").join("nb-test");
        folio_store::fs::create_dir_all(&nb).unwrap();
        let db = nb.join("notebook.db");
        drop(folio_store::Store::create(&db, folio_store::StoreOptions::default()).unwrap());
        let writer = crate::writer::WriterHandle::spawn(&db, Default::default()).unwrap();
        let reg = register(Registry::new());

        let bad = sign_in(&reg, "caldav", &url, &user, Zeroizing::new("no-es-esta".into()));
        assert!(matches!(bad.as_ref().map_err(|e| e.kind), Err(FetchErrorKind::Auth | FetchErrorKind::AuthExpired)), "{:?}", bad.err());
        let found = sign_in(&reg, "caldav", &url, &user, Zeroizing::new(pass.clone())).expect("sign in");
        assert!(!found.calendars.is_empty(), "the server needs a calendar");
        let colors = colors_for(&found.calendars, &[]);
        let chosen: Vec<Chosen> = found
            .calendars
            .iter()
            .zip(colors)
            .map(|(c, k)| Chosen { remote: c.clone(), name: c.name.clone(), color: k.into(), visible: true })
            .collect();
        let first = chosen[0].remote.id.clone();
        let id = save_account(&writer, &db, Place::Session, found, chosen, Some(first.clone()), 0).expect("save");

        let reader = crate::opener::open_reader(&db).unwrap();
        let acct = reader.cal_account(&id).unwrap().unwrap().account;
        assert!(acct.config.get("secret").is_some());
        assert!(!acct.config.to_string().contains(&pass), "the password never goes in the config");
        let src_id = default_source(&acct).expect("default source");
        let src = reader.cal_sources().unwrap().into_iter().find(|s| s.id == src_id).unwrap();
        drop(reader);

        let got = refresh(&reg, &writer, &db, &src, 1).expect("first sync");
        assert_eq!(got, None);

        // An event made in Folio reaches the server.
        let ev = format!("folio-test-{}", crate::ids::uuid_v4());
        let data = ItemData {
            title: "Prueba de Folio".into(),
            notes: String::new(),
            location: String::new(),
            start: When::Instant(1_800_000_000_000),
            end: Some(When::Instant(1_800_003_600_000)),
            rrule: None,
            exdates: vec![],
            url: None,
            alarms: vec![],
            attendees: vec![],
            raw: None,
        };
        let undo_create = local_change(&writer, &src_id, WriteOp::Create { id: ev.clone(), data: data.clone() }).unwrap();
        let synced = sync_source(&reg, &writer, &db, &src, 2).expect("send");
        assert_eq!(synced.sent, 1);
        let reader = crate::opener::open_reader(&db).unwrap();
        assert!(reader.cal_outbox(None).unwrap().is_empty());
        let items = reader.cal_source_items_between(20_000, 21_500).unwrap();
        let mine: Vec<_> = items.iter().filter(|(s, i)| *s == src_id && i.data.title == "Prueba de Folio").collect();
        assert_eq!(mine.len(), 1, "the event is cached once, under the server's id");
        let link = reader.cal_source_link(&src_id).unwrap().unwrap();
        drop(reader);

        // «Deshacer» after the server renamed it still finds it, and a second undo puts it back.
        undo_changes(&writer, &src_id, undo_create).unwrap();
        assert_eq!(sync_source(&reg, &writer, &db, &src, 3).expect("undo").sent, 1);
        let reader = crate::opener::open_reader(&db).unwrap();
        assert!(!reader.cal_source_items_between(20_000, 21_500).unwrap().iter().any(|(_, i)| i.data.title == "Prueba de Folio"));
        drop(reader);
        let _ = data;
        let ev = format!("folio-test-{}", crate::ids::uuid_v4());
        let data = ItemData { title: "Prueba de Folio".into(), ..ItemData::new("x", When::Instant(1_800_000_000_000), Some(When::Instant(1_800_003_600_000))) };
        local_change(&writer, &src_id, WriteOp::Create { id: ev, data }).unwrap();
        assert_eq!(sync_source(&reg, &writer, &db, &src, 3).expect("send again").sent, 1);
        let reader = crate::opener::open_reader(&db).unwrap();
        let item = reader.cal_source_items_between(20_000, 21_500).unwrap().into_iter().find(|(_, i)| i.data.title == "Prueba de Folio").unwrap().1;
        drop(reader);
        let item = &item;

        // An edit here reaches the server; undoing it puts the old title back there.
        let mut edited = item.data.clone();
        edited.title = "Prueba editada".into();
        let undo_edit = local_change(&writer, &src_id, WriteOp::Update { id: item.external_id.clone(), etag: None, data: edited, scope: SeriesScope::All }).unwrap();
        assert_eq!(sync_source(&reg, &writer, &db, &src, 3).expect("edit").sent, 1);
        let p = reg.get("caldav").unwrap();
        let cred = Credentials::new(user.clone(), pass.clone());
        let server = p.sync(&acct, &first, &SyncState(None), &cred).unwrap();
        assert!(server.changes.iter().any(|c| matches!(c, folio_core::calendar::Change::Upsert { item, .. } if item.data.title == "Prueba editada")));
        undo_changes(&writer, &src_id, undo_edit).unwrap();
        assert_eq!(sync_source(&reg, &writer, &db, &src, 3).expect("undo edit").sent, 1);
        let server = p.sync(&acct, &first, &SyncState(None), &cred).unwrap();
        assert!(server.changes.iter().any(|c| matches!(c, folio_core::calendar::Change::Upsert { item, .. } if item.data.title == "Prueba de Folio")));

        // Deleting it here deletes it there.
        let (sid, op) = (src_id.clone(), WriteOp::Delete { id: item.external_id.clone(), etag: None, scope: folio_core::calendar::SeriesScope::All });
        run(&writer, move |s| s.cal_local_change(&sid, op).map(|_| ())).unwrap();
        assert_eq!(sync_source(&reg, &writer, &db, &src, 3).expect("delete").sent, 1);
        let reader = crate::opener::open_reader(&db).unwrap();
        assert!(!reader.cal_source_items_between(20_000, 21_500).unwrap().iter().any(|(_, i)| i.data.title == "Prueba de Folio"));
        assert!(reader.cal_source_link(&src_id).unwrap().unwrap().sync_state.0.is_some() || link.sync_state.0.is_none());
        drop(reader);

        // A lost secret asks for a new sign-in instead of failing over and over.
        let acct2 = acct.clone();
        let key = folio_secrets::account_key(&notebook_id(&db), &acct2.id);
        acct_secrets::store_for(Place::Session, &db, &writer).delete(&key).unwrap();
        let e = sync_source(&reg, &writer, &db, &src, 4).unwrap_err();
        assert_eq!(e.kind, FetchErrorKind::AuthExpired);
        let reader = crate::opener::open_reader(&db).unwrap();
        assert_eq!(reader.cal_account(&id).unwrap().unwrap().status, AccountStatus::Reauth);
        drop(reader);
        update_secret(&writer, &db, &acct, &pass).unwrap();
        sync_source(&reg, &writer, &db, &src, 5).expect("after signing in again");

        delete_account(&writer, &db, &acct).unwrap();
        let reader = crate::opener::open_reader(&db).unwrap();
        assert!(reader.cal_accounts().unwrap().is_empty());
        assert!(reader.cal_sources().unwrap().is_empty());
        assert!(acct_secrets::store_for(Place::Session, &db, &writer).get(&key).unwrap().is_none());
    }
}


