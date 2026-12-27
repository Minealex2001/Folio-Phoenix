//! Accounts of calendars (iCloud, CalDAV, Microsoft, Google) and subscriptions, the same on a computer and on a phone:
//! signing in (discovery and the list of calendars), storing an account with its calendars and its secret, and syncing
//! one calendar (first the changes made here, then the server's). Everything here blocks: never on the thread that draws.
//!
//! Rules (owner, 2026-12-12): read and write; every calendar of an account is shown and can be
//! hidden; when an event changed both here and on the server the server wins and the local change is
//! kept aside as a conflict («Recuperar»); the secret lives where [`Room::secrets`] says, never in the
//! account's config.

mod http;
pub mod conflict;
pub mod due;
pub mod oauth;
pub mod subs;

use std::sync::Arc;

use anyhow::{Result, anyhow};
use folio_core::calendar::caldav::CalDavProvider;
use folio_core::calendar::model::PALETTE;
use folio_core::calendar::{
    Account, AccountStatus, Credentials, ExternalItem, FetchError, FetchErrorKind, HttpClient, IcsProvider, Registry, RemoteCalendar, SeriesScope, Source, SyncState, WriteOp,
};
use folio_core::calendar::{ItemData, Wall, series};
use folio_core::calendar::{google::GoogleProvider, graph::GraphProvider};
use folio_i18n::tr;
use folio_secrets::{Place, SecretStore};
use folio_store::Store;
use serde_json::{Value, json};
use zeroize::Zeroizing;

pub use http::{MAX_ICS_BYTES, UreqClient, UreqGet, host_of, kind_word, provider_word};

/// The calendars the system already has: an account without a secret.
pub const SYSTEM: &str = "system";

fn is_system(provider: &str) -> bool {
    provider == SYSTEM
}
fn is_far(provider: &str) -> bool {
    provider == folio_store::CAL_SYSTEM_FAR
}

/// The notebook the accounts are of.
pub trait Room: Send + Sync {
    /// What its secrets are filed under: the name of its folder.
    fn id(&self) -> String;
    /// A connection to read.
    fn read(&self) -> Result<Store>;
    /// Do this in the notebook, and wait for it.
    fn write(&self, f: Box<dyn FnOnce(&mut Store) -> Result<()> + Send>) -> Result<()>;
    fn secrets(&self, place: Place) -> Arc<dyn SecretStore>;
    /// Where the secret of an account that came from another device goes.
    fn best_place(&self) -> Place;
}

/// Subscriptions and accounts. (The app adds the calendars of the system.)
pub fn registry() -> Registry {
    register(Registry::new().with(Arc::new(IcsProvider::new(Arc::new(UreqGet::new())))))
}

/// The providers of the accounts, added to a registry.
pub fn register(reg: Registry) -> Registry {
    let http: Arc<dyn HttpClient> = Arc::new(UreqClient::new());
    let zone = local_zone();
    reg.with(Arc::new(CalDavProvider::caldav(http.clone()).with_local_zone(zone.clone())))
        .with(Arc::new(CalDavProvider::icloud(http.clone()).with_local_zone(zone.clone())))
        .with(Arc::new(graph_provider(http.clone()).with_local_zone(zone.clone())))
        .with(Arc::new(google_provider(http).with_local_zone(zone)))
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
    crate::oauth::Service::of(provider).is_some()
}

/// Whether an account keeps a secret at all. The system calendar has none: the system's permission
/// is its only key.
pub fn has_secret(provider: &str) -> bool {
    !is_system(provider) && !is_far(provider)
}

/// «Sincronizar cada» for the calendars of a new account, in minutes: the system calendar is local
/// and cheap to read, a server is not.
pub fn default_interval(provider: &str) -> u32 {
    if is_system(provider) { 5 } else { 15 }
}

fn now_ms() -> i64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

// ------------------------------------------------------------------ pure helpers

pub use folio_interop::cal::palette_for;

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
    place_of(a.config.get("secret").and_then(Value::as_str).unwrap_or("session"))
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

/// Check the sign-in and list the calendars. Nothing is stored. Blocking.
pub fn sign_in(reg: &Registry, provider: &str, server: &str, user: &str, password: Zeroizing<String>) -> Result<Found, FetchError> {
    let p = reg.get(provider).ok_or_else(|| FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-no-account-type")))?;
    let mut cfg = serde_json::Map::new();
    cfg.insert("user".into(), json!(user.trim()));
    if !server.trim().is_empty() {
        cfg.insert("url".into(), json!(server.trim()));
    }
    let draft = Account { id: format!("acc_{}", uuid::Uuid::new_v4()), provider: provider.into(), display: user.trim().into(), config: Value::Object(cfg) };
    let cred = Credentials::new(user.trim(), password.as_str());
    let t0 = web_time::Instant::now();
    let word = provider_word(provider);
    folio_log::info("accounts: signing in", &[("kind", word.into()), ("host", host_of(server)), ("with_address", (!server.trim().is_empty()).into())]);
    let account = p.discover(&draft, &cred).map_err(|e| log_sign_in(word, &e))?;
    let calendars = p.list_calendars(&account, &cred).map_err(|e| log_sign_in(word, &e))?;
    folio_log::info("accounts: signed in", &[("kind", word.into()), ("calendars", calendars.len().into()), ("ms", folio_log::since(t0))]);
    Ok(Found { account, calendars, password })
}

/// After the browser sign-in ([`crate::oauth::sign_in`]): who signed in and their calendars.
/// The secret kept is the refresh token. Nothing is stored. Blocking.
pub fn sign_in_oauth(reg: &Registry, provider: &str, tokens: crate::oauth::Tokens) -> Result<Found, FetchError> {
    let p = reg.get(provider).ok_or_else(|| FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-no-account-type")))?;
    let refresh = tokens.refresh.clone().ok_or_else(|| FetchError::new(FetchErrorKind::BadData, if provider == "google" { tr!("cal-accounts-google-no-session") } else { tr!("cal-accounts-ms-no-session") }))?;
    let draft = Account { id: format!("acc_{}", uuid::Uuid::new_v4()), provider: provider.into(), display: String::new(), config: json!({}) };
    let cred = Credentials::new("", tokens.access.as_str());
    let word = provider_word(provider);
    let account = p.discover(&draft, &cred).map_err(|e| log_sign_in(word, &e))?;
    let calendars = p.list_calendars(&account, &cred).map_err(|e| log_sign_in(word, &e))?;
    folio_log::info("accounts: signed in with the browser", &[("kind", word.into()), ("calendars", calendars.len().into())]);
    crate::oauth::remember_access(&account.id, &tokens);
    Ok(Found { account, calendars, password: refresh })
}

/// After signing in again through the browser: check that it is the same account and keep its new
/// refresh token. Blocking.
pub fn reauth_oauth(reg: &Registry, room: &dyn Room, account: &Account, tokens: crate::oauth::Tokens) -> Result<(), FetchError> {
    let keep = crate::oauth::Tokens { access: tokens.access.clone(), refresh: None, expires_ms: tokens.expires_ms };
    let found = sign_in_oauth(reg, &account.provider, tokens)?;
    crate::oauth::forget_access(&found.account.id);
    let (was, now) = (account_user(account), account_user(&found.account));
    if !was.eq_ignore_ascii_case(&now) {
        folio_log::warn("accounts: signed in with a different account than the one being renewed", &[("kind", provider_word(&account.provider).into())]);
        return Err(FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-other-account", now = now.as_str(), was = was.as_str())));
    }
    update_secret(room, account, &found.password).map_err(other)?;
    crate::oauth::remember_access(&account.id, &keep);
    Ok(())
}

/// (Said once, by whoever signs in.)
pub fn log_sign_in(word: &'static str, e: &FetchError) -> FetchError {
    folio_log::warn("accounts: could not sign in", &[("kind", word.into()), ("class", kind_word(e.kind)), ("error", folio_log::text(&e.message))]);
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
    room: &dyn Room,
    place: Place,
    mut found: Found,
    chosen: Vec<Chosen>,
    default_remote: Option<String>,
    sort: i64,
) -> Result<String> {
    let nb = room.id();
    let key = folio_secrets::account_key(&nb, &found.account.id);
    let secret = has_secret(&found.account.provider);
    let store = room.secrets(place);
    if secret && let Err(e) = store.put(&key, found.password.as_bytes()) {
        folio_log::error("accounts: could not save the account access", &[("kind", provider_word(&found.account.provider).into()), ("place", folio_log::text(place_key(place))), ("error", folio_log::err(&e))]);
        return Err(anyhow!("{e}"));
    }
    let every = default_interval(&found.account.provider);
    let mut sources = Vec::new();
    for (i, c) in chosen.iter().enumerate() {
        let mut s = new_source(&found.account.provider, &c.name, json!({ "writable": c.remote.writable }), &c.color, every, sort * 100 + i as i64);
        s.visible = c.visible;
        sources.push((s, c.remote.id.clone()));
    }
    let (found_provider, n_sources) = (found.account.provider.clone(), sources.len());
    let default_source = default_remote.and_then(|r| sources.iter().find(|(_, rid)| *rid == r).map(|(s, _)| s.id.clone()));
    if let Some(obj) = found.account.config.as_object_mut() {
        if secret {
            obj.insert("secret".into(), json!(place_key(place)));
        }
        if let Some(d) = &default_source {
            obj.insert("default_source".into(), json!(d));
        }
    }
    let account = found.account.clone();
    let id = account.id.clone();
    let r = run(room, move |s| {
        s.cal_put_account(&account, sort)?;
        for (src, remote) in &sources {
            s.cal_put_account_source(src, &account.id, remote)?;
        }
        Ok(())
    });
    if let Err(e) = r {
        folio_log::error("accounts: could not save the account in the notebook", &[("kind", provider_word(&found_provider).into()), ("error", folio_log::err(&e))]);
        if secret {
            let _ = store.delete(&key);
        }
        return Err(e);
    }
    folio_log::info("accounts: account saved", &[("kind", provider_word(&found_provider).into()), ("account", folio_log::text(&id)), ("calendars", n_sources.into()), ("secret_in", folio_log::text(if secret { place_key(place) } else { "-" }))]);
    Ok(id)
}

/// Replace the secret of an existing account after «Volver a iniciar sesión» and mark it ok.
pub fn update_secret(room: &dyn Room, account: &Account, password: &str) -> Result<()> {
    let key = folio_secrets::account_key(&room.id(), &account.id);
    // An account that came from another computer has no place for its access here yet.
    let new_place = account.config.get("secret").is_none().then(|| room.best_place());
    room.secrets(new_place.unwrap_or_else(|| account_place(account))).put(&key, password.as_bytes()).map_err(|e| {
        folio_log::error("accounts: could not save the new access", &[("kind", provider_word(&account.provider).into()), ("error", folio_log::err(&e))]);
        anyhow!("{e}")
    })?;
    folio_log::info("accounts: access renewed, the account is fine again", &[("kind", provider_word(&account.provider).into()), ("account", folio_log::text(&account.id))]);
    let id = account.id.clone();
    run(room, move |s| {
        if let (Some(place), Some(mut a)) = (new_place, s.cal_account(&id)?) {
            if let Some(o) = a.account.config.as_object_mut() {
                o.insert("secret".into(), json!(place_key(place)));
            }
            s.cal_put_account(&a.account, a.sort)?;
        }
        s.cal_set_account_status(&id, AccountStatus::Ok, None)
    })
}

/// An account was deleted on another computer: its password or token goes from this one too.
pub fn forget_secret(room: &dyn Room, account: &str, place: &str) {
    let key = folio_secrets::account_key(&room.id(), account);
    crate::oauth::forget_access(account);
    if let Err(e) = room.secrets(place_of(place)).delete(&key) {
        folio_log::warn("accounts: could not delete the saved access", &[("account", folio_log::text(account)), ("error", folio_log::err(&e))]);
    }
}

/// Forget an account in this notebook: its calendars, events, pending changes and secret. Nothing is
/// deleted on the server.
pub fn delete_account(room: &dyn Room, account: &Account) -> Result<()> {
    let id = account.id.clone();
    run(room, move |s| s.cal_delete_account(&id)).inspect_err(|e| folio_log::warn("accounts: could not delete the account", &[("account", folio_log::text(&account.id)), ("error", folio_log::err(e))]))?;
    if has_secret(&account.provider) {
        let key = folio_secrets::account_key(&room.id(), &account.id);
        if let Err(e) = room.secrets(account_place(account)).delete(&key) {
            folio_log::warn("accounts: could not delete the saved access", &[("account", folio_log::text(&account.id)), ("error", folio_log::err(&e))]);
        }
    }
    folio_log::info("accounts: account forgotten in this notebook", &[("kind", provider_word(&account.provider).into()), ("account", folio_log::text(&account.id))]);
    crate::oauth::forget_access(&account.id);
    Ok(())
}

fn run<T: Send + 'static>(room: &dyn Room, f: impl FnOnce(&mut Store) -> Result<T> + Send + 'static) -> Result<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    room.write(Box::new(move |s| {
        let _ = tx.send(f(s)?);
        Ok(())
    }))?;
    rx.try_recv().map_err(|_| anyhow!(tr!("cal-accounts-no-answer")))
}

/// The credentials of an account, read right before a call. `None`: the secret is gone (a session
/// secret after a restart, a keyring entry removed by hand): the account needs a new sign-in.
pub fn credentials(room: &dyn Room, account: &Account) -> Result<Option<Credentials>, FetchError> {
    if !has_secret(&account.provider) {
        return Ok(Some(Credentials::new("", "")));
    }
    // Two calendars of one account renew its access one after the other: the second finds the new
    // access token cached instead of renewing with a refresh token the first just replaced.
    let lock = one_at_a_time(&format!("account:{}", account.id));
    let _turn = lock.lock().unwrap_or_else(|e| e.into_inner());
    let key = folio_secrets::account_key(&room.id(), &account.id);
    let store = room.secrets(account_place(account));
    let secret = match store.get(&key) {
        Ok(Some(v)) => Zeroizing::new(String::from_utf8_lossy(&v).into_owned()),
        Ok(None) => {
            folio_log::warn("accounts: no saved access (sign in again)", &[("kind", provider_word(&account.provider).into()), ("account", folio_log::text(&account.id)), ("place", folio_log::text(place_key(account_place(account))))]);
            return Ok(None);
        }
        Err(e) => {
            folio_log::error("accounts: could not read the saved access", &[("kind", provider_word(&account.provider).into()), ("place", folio_log::text(place_key(account_place(account)))), ("error", folio_log::err(&e))]);
            return Err(FetchError::new(FetchErrorKind::Other, tr!("cal-accounts-read-secret-failed", detail = e.to_string())));
        }
    };
    if !is_oauth(&account.provider) {
        return Ok(Some(Credentials::new(account_user(account), secret.as_str())));
    }
    // The secret is a refresh token: hand out a current access token, renewing it (and keeping the
    // new refresh token Microsoft sends back) when the cached one is about to expire.
    let now = now_ms();
    if let Some(access) = crate::oauth::cached_access(&account.id, now) {
        return Ok(Some(Credentials::new(account_user(account), access.as_str())));
    }
    let service = crate::oauth::Service::of(&account.provider).ok_or_else(|| FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-no-account-type")))?;
    let t = crate::oauth::refresh(service, http(), &secret, now)?;
    if let Some(r) = &t.refresh
        && r.as_str() != secret.as_str()
    {
        store.put(&key, r.as_bytes()).map_err(|e| {
            folio_log::error("accounts: could not save the new refresh token", &[("error", folio_log::err(&e))]);
            FetchError::new(FetchErrorKind::Other, tr!("cal-accounts-save-secret-failed", detail = e.to_string()))
        })?;
    }
    crate::oauth::remember_access(&account.id, &t);
    Ok(Some(Credentials::new(account_user(account), t.access.as_str())))
}

// ------------------------------------------------------------------ changes made here

/// The cached item `id` of a source. A create that the server already accepted lives under the
/// server's id; CalDAV names it `<id>.ics` in the calendar, so that name is looked for as well.
pub fn find_item(s: &folio_store::Store, source_id: &str, id: &str) -> Result<Option<ExternalItem>> {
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
pub fn local_change(room: &dyn Room, source_id: &str, op: WriteOp) -> Result<Vec<WriteOp>> {
    let src = source_id.to_string();
    run(room, move |s| {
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
                vec![WriteOp::Create { id: uuid::Uuid::new_v4().to_string(), data }]
            }
            _ => vec![],
        };
        s.cal_local_change(&src, op)?;
        Ok(undo)
    })
}

/// Change (`to`) or take out (`None`) one time of a series, those that follow or all of it: the same split as for an event
/// of the notebook, sent as changes to the server (a time taken out of the series becomes an event of its own).
/// Returns the changes that undo it.
pub fn change_series(room: &dyn Room, source_id: &str, id: &str, occ: Wall, to: Option<ItemData>, scope: SeriesScope, offset: &dyn Fn(i64) -> i64) -> Result<Vec<WriteOp>> {
    let Some(master) = cached_item(room, source_id, id)? else { return Ok(vec![]) };
    let edit = match &to {
        Some(data) => series::edit_occurrence(&master.data, occ, data, scope, offset),
        None => series::delete_occurrence(&master.data, occ, scope, offset),
    };
    let mut undo = Vec::new();
    if let Some(data) = edit.extra {
        undo.extend(local_change(room, source_id, WriteOp::Create { id: uuid::Uuid::new_v4().to_string(), data })?);
    }
    let op = match edit.master {
        Some(data) => WriteOp::Update { id: master.external_id, etag: None, data, scope: SeriesScope::All },
        None => WriteOp::Delete { id: master.external_id, etag: None, scope: SeriesScope::All },
    };
    undo.extend(local_change(room, source_id, op)?);
    Ok(undo)
}

/// Undo changes made with [`local_change`].
pub fn undo_changes(room: &dyn Room, source_id: &str, ops: Vec<WriteOp>) -> Result<()> {
    for op in ops {
        local_change(room, source_id, op)?;
    }
    Ok(())
}

/// The cached copy of an event of an account's calendar, to open it in the sheet or move it.
pub fn cached_item(room: &dyn Room, source_id: &str, id: &str) -> Result<Option<ExternalItem>> {
    find_item(&room.read()?, source_id, id)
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
pub fn sync_source(reg: &Registry, room: &dyn Room, source: &Source, now_ms: i64) -> Result<Synced, FetchError> {
    // The background sync, «Sincronizar ahora» and a change made here can meet on one calendar: they
    // take turns, or a queued new event could be sent twice.
    let lock = one_at_a_time(&format!("source:{}", source.id));
    let _turn = lock.lock().unwrap_or_else(|e| e.into_inner());
    let oauth = is_oauth(&source.provider);
    let word = provider_word(&source.provider);
    let t0 = web_time::Instant::now();
    folio_log::info("calendar: sync starting", &[("kind", word.into()), ("source", folio_log::text(&source.id)), ("interval_min", source.interval_min.into()), ("last_ok_ago_s", source.last_ok_ms.map(|t| (now_ms - t) / 1000).into())]);
    let mut r = sync_inner(reg, room, source, !oauth);
    if oauth && matches!(&r, Err(e) if e.kind == FetchErrorKind::AuthExpired) {
        // An access token refused before its time (revoked, clock skew): once more with a new one
        // before asking the user to sign in again.
        folio_log::info("calendar: access rejected early, retrying with a new one", &[("kind", word.into()), ("attempt", 2.into())]);
        r = sync_inner(reg, room, source, true);
    }
    match &r {
        Ok(o) => folio_log::info(
            "calendar: sync finished",
            &[("kind", word.into()), ("source", folio_log::text(&source.id)), ("sent", o.sent.into()), ("conflicts", o.conflicts.into()), ("read_warnings", o.warnings.len().into()), ("ms", folio_log::since(t0))],
        ),
        Err(e) => {
            let retry = if let FetchErrorKind::Throttled { retry_after_s } = e.kind { retry_after_s } else { None };
            folio_log::warn(
                "calendar: sync failed",
                &[("kind", word.into()), ("source", folio_log::text(&source.id)), ("class", kind_word(e.kind)), ("error", folio_log::text(&e.message)), ("retry_after_s", retry.into()), ("ms", folio_log::since(t0))],
            );
        }
    }
    let id = source.id.clone();
    match &r {
        Ok(_) => {
            let _ = run(room, move |s| s.cal_set_source_status(&id, now_ms, Some(now_ms), None));
        }
        Err(e) => {
            let packed = pack_error(e.kind, &e.message);
            let _ = run(room, move |s| s.cal_set_source_status(&id, now_ms, None, Some(&packed)));
        }
    }
    r
}

/// Refresh one source of the calendar screen: a calendar of an account syncs with its account, any
/// other source (an ICS subscription) is fetched whole. The answer is the name the source gave itself
/// (only subscriptions have one).
pub fn refresh(reg: &Registry, room: &dyn Room, source: &Source, now_ms: i64) -> Result<Option<String>, FetchError> {
    let linked = room.read().ok().and_then(|r| r.cal_source_link(&source.id).ok().flatten()).is_some();
    if linked {
        sync_source(reg, room, source, now_ms).map(|_| None)
    } else {
        refresh_source(reg, room, source, now_ms)
    }
}

fn other(e: anyhow::Error) -> FetchError {
    FetchError::new(FetchErrorKind::Other, format!("{e:#}"))
}

/// `last_try`: a refused sign-in marks the account «Volver a iniciar sesión» (otherwise the caller
/// tries again with a new access token first).
fn sync_inner(reg: &Registry, room: &dyn Room, source: &Source, last_try: bool) -> Result<Synced, FetchError> {
    let reader = room.read().map_err(other)?;
    let link = reader.cal_source_link(&source.id).map_err(other)?.ok_or_else(|| FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-no-source-account")))?;
    let stored = reader.cal_account(&link.account_id).map_err(other)?.ok_or_else(|| FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-account-gone")))?;
    if stored.status == AccountStatus::Reauth {
        return Err(FetchError::new(FetchErrorKind::AuthExpired, tr!("cal-accounts-sign-in-again")));
    }
    let account = stored.account;
    let p = reg.get(&account.provider).ok_or_else(|| FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-no-account-type")))?;
    let system = is_system(&account.provider);
    let reauth = |msg: &str| {
        folio_log::warn("calendar: the account needs to sign in again or get permission", &[("kind", provider_word(&account.provider).into()), ("account", folio_log::text(&account.id)), ("last_try", last_try.into()), ("reason", folio_log::text(msg))]);
        if system {
            // The system's permission was taken away (or never given): it comes back from the
            // system's settings, not from a new sign-in. The calendar keeps the error (its kind says
            // «permission») and the account explains it; the next sync tries again.
            return FetchError::new(FetchErrorKind::Auth, msg);
        }
        crate::oauth::forget_access(&account.id);
        if !last_try {
            return FetchError::new(FetchErrorKind::AuthExpired, tr!("cal-accounts-sign-in-again"));
        }
        let (id, msg) = (account.id.clone(), msg.to_string());
        let _ = run(room, move |s| s.cal_set_account_status(&id, AccountStatus::Reauth, Some(&msg)));
        FetchError::new(FetchErrorKind::AuthExpired, tr!("cal-accounts-sign-in-again"))
    };
    let cred = match credentials(room, &account) {
        Ok(Some(c)) => c,
        Ok(None) => return Err(reauth(&tr!("cal-accounts-no-stored-access"))),
        Err(e) if e.kind == FetchErrorKind::AuthExpired => return Err(reauth(&e.message)),
        Err(e) => return Err(e),
    };
    let mut out = Synced::default();
    // 1. What changed here.
    let pending = reader.cal_outbox(Some(&source.id)).map_err(other)?;
    drop(reader);
    folio_log::debug("calendar: local changes to send", &[("source", folio_log::text(&source.id)), ("n", pending.len().into()), ("had_sync_token", link.sync_state.0.is_some().into())]);
    for entry in pending {
        match p.write(&account, &link.remote_id, &entry.op, &cred) {
            Ok(w) => {
                out.sent += 1;
                run(room, move |s| s.cal_outbox_done(&entry, &w)).map_err(other)?;
            }
            Err(e) if e.kind == FetchErrorKind::Conflict => {
                folio_log::warn("calendar: conflict sending a change (the server wins, the local change is kept aside)", &[("source", folio_log::text(&source.id)), ("error", folio_log::text(&e.message))]);
                out.conflicts += 1;
                run(room, move |s| s.cal_outbox_conflict(&entry)).map_err(other)?;
            }
            Err(e) if matches!(e.kind, FetchErrorKind::AuthExpired | FetchErrorKind::Auth) => return Err(reauth(&e.message)),
            Err(e) => {
                folio_log::warn("calendar: could not send a local change", &[("source", folio_log::text(&source.id)), ("class", kind_word(e.kind)), ("error", folio_log::text(&e.message))]);
                let msg = e.message.clone();
                run(room, move |s| s.cal_outbox_failed(&entry, &msg)).map_err(other)?;
                // Offline or throttled: stop here and try again at the next sync.
                return Err(e);
            }
        }
    }
    // 2. What changed on the server.
    let delta = match p.sync(&account, &link.remote_id, &link.sync_state, &cred) {
        Err(e) if e.kind == FetchErrorKind::SyncTokenInvalid => {
            folio_log::info("calendar: sync token no longer valid, reading everything again", &[("source", folio_log::text(&source.id))]);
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
    let applied = run(room, move |s| s.cal_apply_delta(&id, &delta)).map_err(other).inspect_err(|e| folio_log::error("calendar: could not save what the server sent", &[("source", folio_log::text(&source.id)), ("error", folio_log::text(&e.message))]))?;
    folio_log::info(
        "calendar: server changes applied",
        &[("source", folio_log::text(&source.id)), ("new_or_changed", n_up.into()), ("deleted", n_rm.into()), ("full_read", full.into()), ("sync_token_changed", token_changed.into()), ("conflicts", applied.conflicts.len().into())],
    );
    out.conflicts += applied.conflicts.len();
    if stored.status == AccountStatus::Error {
        let aid = account.id.clone();
        let _ = run(room, move |s| s.cal_set_account_status(&aid, AccountStatus::Ok, None));
    }
    Ok(out)
}


/// Fetch one source through its provider and store the result (items on success, the error and the
/// attempt time always). Blocking. The cached copy stays when the fetch fails.
pub fn refresh_source(registry: &Registry, room: &dyn Room, source: &Source, now_ms: i64) -> Result<Option<String>, FetchError> {
    let id = source.id.clone();
    let t0 = web_time::Instant::now();
    let host = host_of(source.config.get("url").and_then(Value::as_str).unwrap_or(""));
    let provider: &'static str = provider_word(&source.provider);
    folio_log::info("calendar: syncing a subscription", &[("kind", provider.into()), ("source", folio_log::text(&source.id)), ("host", host.clone())]);
    let outcome = match registry.get(&source.provider) {
        Some(p) => p.fetch(source),
        None => Err(FetchError::new(FetchErrorKind::Config, tr!("cal-data-no-provider", provider = source.provider.as_str()))),
    };
    match outcome {
        Ok(f) => {
            let (items, name) = (f.items, f.name.filter(|n| !n.trim().is_empty()));
            let (n_items, n_warn) = (items.len(), f.warnings.len());
            // A warning may quote an event title (the log scrubs quotes, but only the technical ones are kept).
            if let Some(w) = f.warnings.iter().find(|w| !w.contains('"')) {
                folio_log::debug("calendar: warning reading the ICS", &[("source", folio_log::text(&source.id)), ("warning", folio_log::text(w))]);
            }
            let r = run(room, move |s| {
                s.cal_replace_items(&id, &items)?;
                s.cal_set_source_status(&id, now_ms, Some(now_ms), None)
            })
            .map(|_| name)
            .map_err(|e| FetchError::new(FetchErrorKind::Other, format!("{e:#}")));
            match &r {
                Ok(_) => folio_log::info("calendar: subscription up to date", &[("kind", provider.into()), ("host", host), ("events", n_items.into()), ("read_warnings", n_warn.into()), ("ms", folio_log::since(t0))]),
                Err(e) => folio_log::warn("calendar: could not save the subscription", &[("kind", provider.into()), ("error", folio_log::text(&e.message))]),
            }
            r
        }
        Err(e) => {
            folio_log::warn("calendar: subscription failed", &[("kind", provider.into()), ("source", folio_log::text(&source.id)), ("host", host), ("class", kind_word(e.kind)), ("error", folio_log::text(&e.message)), ("ms", folio_log::since(t0))]);
            let packed = pack_error(e.kind, &e.message);
            let _ = run(room, move |s| s.cal_set_source_status(&id, now_ms, None, Some(&packed)));
            Err(e)
        }
    }
}

/// A new source for a provider (an id is made here).
pub fn new_source(provider: &str, name: &str, config: Value, color: &str, interval_min: u32, sort: i64) -> Source {
    Source {
        id: format!("src_{}", uuid::Uuid::new_v4()),
        provider: provider.to_string(),
        name: name.to_string(),
        config,
        color: color.to_string(),
        visible: true,
        interval_min,
        last_attempt_ms: None,
        last_ok_ms: None,
        last_error: None,
        sort,
    }
}


/// Whether `new` (just signed in) is an account this notebook already has: the same kind of
/// account, the same user and the same server address. Connecting it twice would show every
/// event twice.
pub fn already_connected(existing: &[Account], new: &Account) -> bool {
    if is_system(&new.provider) {
        // There is one system: connecting it twice would show every event twice.
        return existing.iter().any(|a| is_system(&a.provider));
    }
    let key = |a: &Account| {
        let url = a.config.get("url").and_then(|v| v.as_str()).unwrap_or("").trim().trim_end_matches('/').to_lowercase();
        (a.provider.clone(), account_user(a).trim().to_lowercase(), url)
    };
    let k = key(new);
    existing.iter().any(|a| key(a) == k)
}

/// The calendar new events go to at first: the server's main one, else the first that can be
/// written to, among those that are shown.
pub fn default_pick(cals: &[(bool, bool, bool)]) -> Option<usize> {
    // (shown, writable, primary)
    cals.iter().position(|&(on, w, p)| on && w && p).or_else(|| cals.iter().position(|&(on, w, _)| on && w))
}

/// How an account stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Ok,
    Never,
    Reauth,
    Error,
}

/// How an account stands, the line that says it, and the error.
pub fn state(a: &folio_store::StoredAccount, sources: &[Source], now: i64) -> (State, String, Option<String>) {
    if a.status == AccountStatus::Reauth {
        return (State::Reauth, tr!("cal-acct-reauth"), None);
    }
    let err = sources
        .iter()
        .filter(|s| s.visible)
        .find_map(|s| s.last_error.as_deref())
        .map(|e| unpack_error(e).1.to_string())
        .or_else(|| (a.status == AccountStatus::Error).then(|| a.last_error.clone().unwrap_or_default()));
    if let Some(e) = err {
        let when = sources.iter().filter_map(|s| s.last_attempt_ms).max().map(|a| format!(" · {}", age_text(now - a))).unwrap_or_default();
        return (State::Error, tr!("cal-acct-sync-failed", when = when.as_str()), Some(e).filter(|e| !e.is_empty()));
    }
    match sources.iter().filter_map(|s| s.last_ok_ms).max() {
        Some(ok) => (State::Ok, tr!("cal-acct-up-to-date", age = age_text(now - ok)), None),
        // Its computer has to be on to read it.
        None if is_far(&a.account.provider) => (State::Never, tr!("cal-view-web-waits"), None),
        None => (State::Never, tr!("cal-acct-never"), None),
    }
}

// ------------------------------------------------------------------ words kept

/// A stored source error is `code|message`; the code tells the UI how to word it.
pub fn pack_error(kind: FetchErrorKind, message: &str) -> String {
    let code = match kind {
        FetchErrorKind::Offline => "offline",
        FetchErrorKind::NotFound => "notfound",
        FetchErrorKind::Auth => "auth",
        FetchErrorKind::BadData => "baddata",
        FetchErrorKind::Config => "config",
        FetchErrorKind::Other | FetchErrorKind::SyncTokenInvalid => "other",
        FetchErrorKind::AuthExpired => "reauth",
        FetchErrorKind::Conflict => "conflict",
        FetchErrorKind::Throttled { .. } => "throttled",
    };
    format!("{code}|{message}")
}

/// Split a stored error into (code, message).
pub fn unpack_error(s: &str) -> (&str, &str) {
    s.split_once('|').unwrap_or(("other", s))
}

/// How a place is named in the account's config (`"secret": "keyring"`).
pub fn place_key(p: Place) -> &'static str {
    match p {
        Place::Keyring => "keyring",
        Place::Notebook => "notebook",
        Place::Session => "session",
    }
}

pub fn place_of(key: &str) -> Place {
    match key {
        "keyring" => Place::Keyring,
        "notebook" => Place::Notebook,
        _ => Place::Session,
    }
}


/// "hace 3 h", "hace 12 min", "hace 2 d" for an age in milliseconds.
pub fn age_text(age_ms: i64) -> String {
    let m = (age_ms / 60_000).max(0);
    if m < 1 {
        tr!("cal-model-age-now")
    } else if m < 60 {
        tr!("cal-model-age-min", n = m)
    } else if m < 60 * 48 {
        tr!("cal-model-age-hours", n = m / 60)
    } else {
        tr!("cal-model-age-days", n = m / 1440)
    }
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
    fn sign_in_errors_are_worded_per_service() {
        let e = FetchError::new(FetchErrorKind::Auth, "401");
        assert!(sign_in_message("icloud", &e).contains("contraseña de app"));
        assert!(sign_in_message("caldav", &e).contains("usuario"));
    }
}
