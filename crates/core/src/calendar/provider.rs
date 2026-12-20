//! External calendar sources behind one interface.
//!
//! A [`CalendarProvider`] turns a [`Source`] (a subscription the user added) into
//! [`ExternalItem`]s: each has the source's own id, an `editable` flag and a sync status.
//! Neither the store nor the screen knows what a provider is made of; ICS subscriptions
//! ([`IcsProvider`]) are the first implementation. A later Outlook or Jira provider only has to
//! implement this trait (and, for editable items, [`CalendarProvider::push`]) and be added to a
//! [`Registry`].
//!
//! Providers do blocking work (network): the app runs them off the UI thread.
//!
//! ## Accounts (CalDAV, iCloud; later Microsoft, Google)
//!
//! A provider that signs in ([`CalendarProvider::sign_in`] is not [`SignIn::None`]) works on an
//! [`Account`]: one sign-in, many calendars ([`RemoteCalendar`]), each stored as one [`Source`] linked
//! to the account (`cal_sources.account_id` / `remote_id`). Such providers implement
//! [`discover`](CalendarProvider::discover), [`list_calendars`](CalendarProvider::list_calendars),
//! [`sync`](CalendarProvider::sync) (incremental, with an opaque [`SyncState`]) and
//! [`write`](CalendarProvider::write). The secret (password, app-specific password, later a token)
//! is never stored by a provider nor kept in `config`: the app reads it from its secrets API and
//! passes it as [`Credentials`] to each call.
//!
//! ICS subscriptions keep using [`CalendarProvider::fetch`]; every new method has a default, so
//! existing providers and callers behave exactly as before.

use folio_i18n::tr;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::ics;
use super::model::{ExternalItem, ItemData, Source, SyncStatus};
use super::series::Scope;

/// Why a fetch failed, in terms the screen can word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchErrorKind {
    /// No network, DNS failure, timeout.
    Offline,
    /// The address no longer exists (HTTP 404/410).
    NotFound,
    /// The source refused us (HTTP 401/403, bad token).
    Auth,
    /// The answer is not what the provider expects (not an iCalendar file, too large).
    BadData,
    /// The source's address or settings are invalid.
    Config,
    /// Anything else.
    Other,
    /// The account's sign-in is no longer valid (password changed, app-specific password revoked,
    /// token expired): the user must sign in again. Do not retry automatically.
    AuthExpired,
    /// A write was refused because the item changed on the server since we read it (HTTP 412 on
    /// `If-Match` / `If-None-Match`). The server's version wins; see the store's outbox.
    Conflict,
    /// The server asks us to slow down (HTTP 429, or 503 with `Retry-After`). Retry no sooner than
    /// `retry_after_s` seconds (when the server said).
    Throttled { retry_after_s: Option<u64> },
    /// The stored incremental-sync token is no longer valid (CalDAV `DAV:valid-sync-token`,
    /// RFC 6578 §3.2; Google 410): sync again from scratch with `SyncState(None)`.
    SyncTokenInvalid,
}

/// A failed fetch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchError {
    pub kind: FetchErrorKind,
    pub message: String,
}

impl FetchError {
    pub fn new(kind: FetchErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

/// What a fetch returned.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fetched {
    /// The source's own name for the calendar, if it has one.
    pub name: Option<String>,
    pub items: Vec<ExternalItem>,
    /// Things approximated or skipped (shown to the user, not errors).
    pub warnings: Vec<String>,
}

// ------------------------------------------------------------------ accounts

/// A signed-in account of a provider (CalDAV server, iCloud...). `config` is provider specific and
/// never holds a secret (CalDAV: `{"url": "...", "user": "...", "principal": "...", "home": "..."}`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    /// The provider's [`CalendarProvider::id`] (`"caldav"`, `"icloud"`).
    pub provider: String,
    /// What the user recognises the account by (an e-mail address, `user@server`).
    pub display: String,
    pub config: serde_json::Value,
}

/// The secret of an account, passed to each call; providers never store it. The app reads it from
/// the system keyring (or the encrypted notebook) right before the call and drops it after.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    pub user: String,
    /// A password or app-specific password; for [`SignIn::OAuth`] providers, a valid access token
    /// (sent as `Authorization: Bearer`).
    pub password: String,
}

impl Credentials {
    pub fn new(user: impl Into<String>, password: impl Into<String>) -> Self {
        Self { user: user.into(), password: password.into() }
    }
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print the secret (logs, panics).
        f.debug_struct("Credentials").field("user", &self.user).field("password", &"<hidden>").finish()
    }
}

/// How the app signs in to a provider. The app runs the interactive part; providers never open a
/// browser or ask anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignIn {
    /// No sign-in (an ICS address).
    None,
    /// A user name and a password (an app-specific one where the service has them).
    Password {
        /// The fixed server, when the provider has one (iCloud); `None`: the user types its address.
        server: Option<&'static str>,
        /// A short hint for the sign-in sheet (Spanish, shown as is).
        help: &'static str,
    },
    /// The service's own sign-in page in the system browser (OAuth 2.0 authorization code with
    /// PKCE, RFC 7636 / RFC 8252 loopback). The app runs the browser part and keeps the refresh
    /// token; each call gets a fresh access token as [`Credentials::password`].
    OAuth {
        /// A short hint for the sign-in sheet (Spanish, shown as is).
        help: &'static str,
    },
}

/// Where an account stands (stored in `cal_accounts.status`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccountStatus {
    Ok,
    /// Sign in again ([`FetchErrorKind::AuthExpired`]); the account is not synced until then.
    Reauth,
    /// The last sync failed for another reason (see the account's last error).
    Error,
}

impl AccountStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            AccountStatus::Ok => "ok",
            AccountStatus::Reauth => "reauth",
            AccountStatus::Error => "error",
        }
    }
    pub fn parse(s: &str) -> Self {
        match s {
            "reauth" => AccountStatus::Reauth,
            "error" => AccountStatus::Error,
            _ => AccountStatus::Ok,
        }
    }
}

/// One calendar of an account, as the server lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteCalendar {
    /// The provider's id of the calendar (CalDAV: the collection's absolute URL). Stored as the
    /// source's `remote_id`.
    pub id: String,
    pub name: String,
    /// The server's colour (`#RRGGBB` or `#RRGGBBAA`), if it has one. The app maps it to a palette key.
    pub color: Option<String>,
    /// Whether the signed-in user may create, change and delete events in it.
    pub writable: bool,
    /// The account's main calendar, when the server says (CalDAV does not: always false).
    pub is_primary: bool,
    /// A cheap change marker of the whole calendar (CalDAV `DAV:sync-token` or `CS:getctag`): if it
    /// equals the one seen at the last sync, nothing changed. Informative only.
    pub change_tag: Option<String>,
}

/// Opaque incremental-sync state of one calendar (CalDAV sync-token, Graph deltaLink...). `None`:
/// never synced, or start again from scratch. Stored in `cal_sources.sync_state` in the same
/// transaction as the changes it describes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncState(pub Option<String>);

/// One change reported by a sync.
///
/// Item ids of one server object: an object may become several items (a recurring series and its
/// overridden occurrences). Their ids are `<object id>` and `<object id>#<suffix>`; a
/// [`Change::Remove`] of `<object id>` removes them all. A provider that reports a changed object
/// sends a `Remove` of its id first and then an `Upsert` of each of its items, so items that no
/// longer exist in the object go away.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // short-lived, in a Vec of one sync
pub enum Change {
    /// New or changed item, with the server's version tag of its object (CalDAV ETag).
    Upsert { item: ExternalItem, etag: Option<String> },
    /// The object and every item of it were removed on the server.
    Remove { external_id: String },
}

/// What a sync returned.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Delta {
    pub changes: Vec<Change>,
    /// Store it with the changes, in the same transaction.
    pub next: SyncState,
    /// `true`: `changes` are the whole calendar (first sync, or the token was invalid): everything
    /// cached that is not in it goes (except items still waiting in the outbox to be created).
    pub full: bool,
    /// Things approximated or skipped (shown to the user, not errors).
    pub warnings: Vec<String>,
}

/// What a provider can do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caps {
    /// Create, change and delete items ([`CalendarProvider::write`]).
    pub write: bool,
    /// Items carry attendees.
    pub attendees: bool,
    /// Can answer invitations.
    pub respond: bool,
    /// [`CalendarProvider::sync`] returns only what changed.
    pub incremental: bool,
    /// Has tasks as well as events.
    pub tasks: bool,
    /// Several calendars per account ([`CalendarProvider::list_calendars`]).
    pub accounts: bool,
}

/// A change made in Folio to send to the server. Stored as JSON in the outbox (`cal_outbox.op`).
///
/// `id` is the item's external id. For `Create` it is a fresh id chosen by the app (a UUID: CalDAV
/// uses it as the file name and `UID`); the server may answer with another one
/// ([`Written::external_id`]) and the store renames the cached item.
///
/// `scope`: what part of a recurring series the change covers. Providers that only know whole
/// objects (CalDAV) accept [`Scope::All`] only: the app turns «only this» / «this and following»
/// into whole-series operations with `series.rs` (an `Update` of the series with an exclusion, plus
/// a `Create` of the detached occurrence or of the new series).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WriteOp {
    Create { id: String, data: ItemData },
    /// `etag`: the version the user edited (`None`: unknown, overwrite without checking).
    Update { id: String, etag: Option<String>, data: ItemData, scope: Scope },
    Delete { id: String, etag: Option<String>, scope: Scope },
}

impl WriteOp {
    pub fn id(&self) -> &str {
        match self {
            WriteOp::Create { id, .. } | WriteOp::Update { id, .. } | WriteOp::Delete { id, .. } => id,
        }
    }
    /// The data the change leaves (none for a delete).
    pub fn data(&self) -> Option<&ItemData> {
        match self {
            WriteOp::Create { data, .. } | WriteOp::Update { data, .. } => Some(data),
            WriteOp::Delete { .. } => None,
        }
    }
}

/// What a successful write left on the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// The item's id on the server (may differ from the one of a `Create`).
    pub external_id: String,
    /// The object's new version tag; `None` when the server changed what we sent (RFC 4791 §5.3.4)
    /// or did not say: the next sync brings the server's copy.
    pub etag: Option<String>,
    pub sync: SyncStatus,
}

// ------------------------------------------------------------------ HTTP

/// An HTTP request, any method (`GET`, `PUT`, `DELETE`, `PROPFIND`, `REPORT`...).
#[derive(Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    /// Absolute `http(s)://` URL.
    pub url: String,
    /// Header names as written (compare without case).
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl std::fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Authorization is never printed.
        let headers: Vec<_> = self
            .headers
            .iter()
            .map(|(k, v)| (k.as_str(), if k.eq_ignore_ascii_case("authorization") { "<hidden>" } else { v.as_str() }))
            .collect();
        f.debug_struct("HttpRequest").field("method", &self.method).field("url", &self.url).field("headers", &headers).field("body_len", &self.body.len()).finish()
    }
}

/// An HTTP response of any status (a 4xx/5xx is a response, not an error).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// The first header named `name` (any case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// How account providers talk HTTP. The app implements it (ureq); tests use a fake.
///
/// Contract for implementations:
/// - Send the request as given (any method, the headers and body as they are) and return **every**
///   status as an `Ok(HttpResponse)`; `Err` only when no answer arrived: [`FetchErrorKind::Offline`]
///   for DNS, connection, TLS or time-out failures.
/// - **Do not follow redirects.** Return 3xx responses as they are: the CalDAV code follows them
///   itself (iCloud sends discovery to a `pNN-caldav.icloud.com` partition; `/.well-known/caldav`
///   is a redirect by design, RFC 6764 §5), keeping the method and body, and sends the
///   `Authorization` header again only when the redirect stays on the same scheme, host and port.
///   An implementation that followed redirects on its own would have to apply that same rule.
/// - Enforce a time-out and a response size cap (a calendar can be several MB; 50 MB is plenty).
/// - Never log bodies or the `Authorization` header (they hold the user's data and secret).
/// - Verify TLS certificates; do not downgrade `https` to `http`.
pub trait HttpClient: Send + Sync {
    fn send(&self, req: HttpRequest) -> Result<HttpResponse, FetchError>;
}

fn unsupported(what: &str) -> FetchError {
    FetchError::new(FetchErrorKind::Config, { let _ = what; tr!("cal-provider-no-accounts") })
}

/// An external source of events and tasks.
pub trait CalendarProvider: Send + Sync {
    /// Stable machine name stored with each [`Source`] (`"ics"`).
    fn id(&self) -> &'static str;
    /// Name shown to the user.
    fn label(&self) -> &'static str;
    /// Check that `config` is usable before anything is stored (shape only, no network).
    fn validate(&self, config: &serde_json::Value) -> Result<(), FetchError>;
    /// Read every item of the source. Blocking.
    fn fetch(&self, source: &Source) -> Result<Fetched, FetchError>;
    /// Whether items of this provider can ever be edited from Folio.
    fn writable(&self) -> bool {
        false
    }
    /// Send a locally changed item to the source and return its new sync status. Only
    /// providers with `writable() == true` implement this.
    fn push(&self, _source: &Source, _item: &ExternalItem) -> Result<super::model::SyncStatus, FetchError> {
        Err(FetchError::new(FetchErrorKind::Other, tr!("cal-provider-read-only")))
    }

    // ---------------------------------------------------------------- accounts (all optional)

    /// How the app signs in. [`SignIn::None`]: no account (ICS).
    fn sign_in(&self) -> SignIn {
        SignIn::None
    }
    /// What this provider can do.
    fn capabilities(&self) -> Caps {
        Caps { write: self.writable(), ..Caps::default() }
    }
    /// Check the sign-in and find where the account's calendars live. Returns the account with
    /// its `config` completed (CalDAV: principal and calendar-home URLs) for the app to store.
    /// Blocking.
    fn discover(&self, _account: &Account, _cred: &Credentials) -> Result<Account, FetchError> {
        Err(unsupported("accounts"))
    }
    /// Every calendar of the account (the app shows them all; the user may hide some). Blocking.
    fn list_calendars(&self, _account: &Account, _cred: &Credentials) -> Result<Vec<RemoteCalendar>, FetchError> {
        Err(unsupported("accounts"))
    }
    /// Changes of one calendar (`calendar_id` = [`RemoteCalendar::id`]) since `state`;
    /// `SyncState(None)` gives the whole calendar (`full: true`). On
    /// [`FetchErrorKind::SyncTokenInvalid`] call again with `SyncState(None)`. Blocking.
    fn sync(&self, _account: &Account, _calendar_id: &str, _state: &SyncState, _cred: &Credentials) -> Result<Delta, FetchError> {
        Err(unsupported("accounts"))
    }
    /// Send one change. [`FetchErrorKind::Conflict`]: the item changed on the server meanwhile
    /// (the server's version wins). Blocking.
    fn write(&self, _account: &Account, _calendar_id: &str, _op: &WriteOp, _cred: &Credentials) -> Result<Written, FetchError> {
        Err(FetchError::new(FetchErrorKind::Other, tr!("cal-provider-read-only")))
    }
}

impl Delta {
    /// A whole-calendar delta from a plain fetch (sources without incremental sync).
    pub fn full_from(f: Fetched) -> Self {
        Delta {
            changes: f.items.into_iter().map(|item| Change::Upsert { item, etag: None }).collect(),
            next: SyncState(None),
            full: true,
            warnings: f.warnings,
        }
    }
}

/// The providers the app knows.
#[derive(Clone, Default)]
pub struct Registry {
    providers: Vec<Arc<dyn CalendarProvider>>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with(mut self, p: Arc<dyn CalendarProvider>) -> Self {
        self.providers.push(p);
        self
    }
    pub fn get(&self, id: &str) -> Option<Arc<dyn CalendarProvider>> {
        self.providers.iter().find(|p| p.id() == id).cloned()
    }
    pub fn all(&self) -> &[Arc<dyn CalendarProvider>] {
        &self.providers
    }
}

// ------------------------------------------------------------------ ICS

/// How an ICS subscription downloads its file. The app implements it with its HTTP client; tests
/// use a fixture.
pub trait HttpGet: Send + Sync {
    /// GET `url` and return the body as text. Must enforce its own time-out and size cap.
    fn get_text(&self, url: &str) -> Result<String, FetchError>;
}

/// Read-only subscriptions to `.ics` files by address (`{"url": "https://..."}`).
pub struct IcsProvider {
    http: Arc<dyn HttpGet>,
}

impl IcsProvider {
    pub fn new(http: Arc<dyn HttpGet>) -> Self {
        Self { http }
    }
}

/// Normalise the address a user typed: `webcal://` means `https://`; surrounding space is dropped.
/// Only `http` and `https` addresses without spaces are accepted.
pub fn normalize_url(raw: &str) -> Result<String, FetchError> {
    let u = raw.trim();
    let lower = u.to_ascii_lowercase();
    let u = if let Some(rest) = lower.strip_prefix("webcal://") { format!("https://{}", &u[u.len() - rest.len()..]) } else { u.to_string() };
    let l = u.to_ascii_lowercase();
    let rest = l.strip_prefix("https://").or_else(|| l.strip_prefix("http://"));
    match rest {
        Some(r) if !r.is_empty() && !r.starts_with('/') && !u.chars().any(|c| c.is_whitespace() || c.is_control()) => Ok(u),
        _ => Err(FetchError::new(FetchErrorKind::Config, tr!("cal-provider-ics-url"))),
    }
}

impl CalendarProvider for IcsProvider {
    fn id(&self) -> &'static str {
        "ics"
    }
    fn label(&self) -> &'static str {
        folio_i18n::tr_static!("cal-provider-ics-label")
    }
    fn validate(&self, config: &serde_json::Value) -> Result<(), FetchError> {
        let url = config.get("url").and_then(|v| v.as_str()).unwrap_or("");
        normalize_url(url).map(|_| ())
    }
    fn fetch(&self, source: &Source) -> Result<Fetched, FetchError> {
        let url = normalize_url(source.config.get("url").and_then(|v| v.as_str()).unwrap_or(""))?;
        let body = self.http.get_text(&url)?;
        let doc = ics::parse(&body).map_err(|e| FetchError::new(FetchErrorKind::BadData, e.to_string()))?;
        Ok(Fetched { name: doc.name, items: doc.items, warnings: doc.warnings })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(Result<String, FetchError>);
    impl HttpGet for Fixture {
        fn get_text(&self, _url: &str) -> Result<String, FetchError> {
            self.0.clone()
        }
    }

    fn source(url: &str) -> Source {
        Source {
            id: "s1".into(),
            provider: "ics".into(),
            name: "Prueba".into(),
            config: serde_json::json!({ "url": url }),
            color: "info".into(),
            visible: true,
            interval_min: 60,
            last_attempt_ms: None,
            last_ok_ms: None,
            last_error: None,
            sort: 0,
        }
    }

    const FEED: &str = "BEGIN:VCALENDAR\r\nX-WR-CALNAME:Clases\r\nBEGIN:VEVENT\r\nUID:e1\r\nDTSTART:20261210T100000Z\r\nSUMMARY:Clase\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn ics_provider_yields_read_only_synced_items_with_external_ids() {
        let p = IcsProvider::new(Arc::new(Fixture(Ok(FEED.into()))));
        let f = p.fetch(&source("https://example.org/a.ics")).unwrap();
        assert_eq!(f.name.as_deref(), Some("Clases"));
        assert_eq!(f.items.len(), 1);
        let it = &f.items[0];
        assert_eq!(it.external_id, "e1");
        assert!(!it.editable);
        assert_eq!(it.sync, super::super::model::SyncStatus::Synced);
        assert!(!p.writable());
        assert_eq!(p.push(&source("https://x.org/a.ics"), it).unwrap_err().kind, FetchErrorKind::Other);
    }

    #[test]
    fn ics_provider_reports_bad_data_and_transport_errors() {
        let p = IcsProvider::new(Arc::new(Fixture(Ok("<html>nope</html>".into()))));
        assert_eq!(p.fetch(&source("https://example.org/a.ics")).unwrap_err().kind, FetchErrorKind::BadData);
        let p = IcsProvider::new(Arc::new(Fixture(Err(FetchError::new(FetchErrorKind::NotFound, "404")))));
        assert_eq!(p.fetch(&source("https://example.org/a.ics")).unwrap_err().kind, FetchErrorKind::NotFound);
        assert_eq!(p.fetch(&source("ftp://example.org/a.ics")).unwrap_err().kind, FetchErrorKind::Config);
    }

    #[test]
    fn address_normalisation() {
        assert_eq!(normalize_url("  webcal://cal.example.org/x.ics ").unwrap(), "https://cal.example.org/x.ics");
        assert_eq!(normalize_url("HTTPS://Cal.example.org/x.ics").unwrap(), "HTTPS://Cal.example.org/x.ics");
        assert!(normalize_url("http://a.org/x").is_ok());
        for bad in ["", "example.org/x.ics", "file:///c:/a.ics", "javascript:alert(1)", "https://", "https:///x", "https://a b.org/x.ics", "ftp://a.org/x"] {
            assert!(normalize_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn registry_finds_providers_by_id() {
        let r = Registry::new().with(Arc::new(IcsProvider::new(Arc::new(Fixture(Ok(FEED.into()))))));
        assert!(r.get("ics").is_some());
        assert!(r.get("outlook").is_none());
        assert_eq!(r.all().len(), 1);
        assert!(r.get("ics").unwrap().validate(&serde_json::json!({"url": "https://a.org/x.ics"})).is_ok());
        assert!(r.get("ics").unwrap().validate(&serde_json::json!({})).is_err());
    }
}
