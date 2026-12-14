//! CalDAV accounts (RFC 4791) and iCloud on top of them.
//!
//! - [`CalDavProvider::caldav`] (`"caldav"`): any server, by address + user + (app) password,
//!   HTTP Basic over TLS. Nextcloud, Fastmail, Radicale, Baïkal, SOGo... Tested against Radicale
//!   (see `tests/caldav_server.rs`).
//! - [`CalDavProvider::icloud`] (`"icloud"`): the same code with the fixed server
//!   `https://caldav.icloud.com`, the Apple ID e-mail as user and an app-specific password
//!   (https://support.apple.com/en-us/102654). **Sin probar con una cuenta real.** Apple does not
//!   document its CalDAV endpoint; the server name and the redirect / absolute hrefs to a
//!   `pNN-caldav.icloud.com` partition come from third-party docs (see
//!   `docs/INVESTIGACION_CALENDARIOS_CUENTAS.md` §3.1). Nothing else is iCloud specific here.
//!
//! ## Account config (`Account::config`, never secrets)
//!
//! `{"url": what the user typed, "principal": URL, "home": URL, "calendar": URL?}`; `principal`,
//! `home` and `calendar` are filled by [`CalendarProvider::discover`]. `calendar` is set when the
//! user gave the address of one calendar collection and the server shows no home set: then the
//! account has only that calendar.
//!
//! ## Discovery (RFC 6764 §6, RFC 5397 §3, RFC 4791 §6.2.1)
//!
//! 1. Start URL: the typed address; if it has no path, `/.well-known/caldav` on that host
//!    (RFC 6764 §5; a redirect by design, followed by hand: see [`HttpClient`]), falling back to `/`.
//!    DNS SRV/TXT lookups (RFC 6764 §6 step 2-3) are not done: core has no resolver; the user types
//!    the server address.
//! 2. `PROPFIND` (Depth 0) for `current-user-principal`, `calendar-home-set`, `resourcetype`.
//! 3. `PROPFIND` on the principal for `calendar-home-set`.
//! 4. Accepted inputs: a server root, a context path (`/remote.php/dav`), a principal, a home set or
//!    one calendar collection.
//!
//! ## Item ids, raw copy, series
//!
//! An item's `external_id` is the **decoded path of its resource** (`/dav/cal/abc.ics`), not the
//! `UID`: PUT and DELETE need the path, and the path is what sync reports. Overridden occurrences
//! are `<path>#<recurrence id>` (see `ical.rs`). The whole resource is kept in `ItemData::raw` of
//! the master item so updates preserve what Folio does not understand. The ETag is reported with
//! each change and stored by the store in `cal_source_items.etag`.
//!
//! ## Sync (RFC 6578, fallback RFC 4791 §7.8/§7.9)
//!
//! If the collection lists `DAV:sync-collection` in `supported-report-set`, sync uses the
//! `sync-collection` REPORT (sync-level 1) asking only for ETags, pages through truncated answers
//! (507 on the request URI, §3.6) and downloads changed resources with `calendar-multiget` (50 per
//! request). An invalid token (`DAV:valid-sync-token`, §3.2) gives
//! [`FetchErrorKind::SyncTokenInvalid`]. Otherwise: `calendar-query` for every VEVENT's ETag,
//! compared with the ETags kept in the sync state, and `calendar-multiget` of what changed; the
//! CalendarServer `getctag` (when offered) skips everything when unchanged. There is **no time
//! window**: the first sync downloads every event of the calendar (sync-collection has no time
//! filter, and the screen needs past events too); for calendars of several thousand events that is a
//! few MB, once.
//!
//! The sync state is JSON: `{"token": "..."}` or `{"ctag": "...", "etags": {path: etag}}`.
//!
//! ## Writes (RFC 4791 §5.3.2, §5.3.4)
//!
//! Create: `PUT <calendar>/<id>.ics` with `If-None-Match: *`. Update: `PUT` with `If-Match: <etag>`
//! of the edited copy, editing the stored resource (`ical.rs`). Delete: `DELETE` with `If-Match`.
//! 412 → [`FetchErrorKind::Conflict`]. Only whole resources (series): [`Scope::All`].

mod ical;
mod url;
mod xml;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde_json::json;

use super::model::{Source, SyncStatus};
use super::provider::{
    Account, CalendarProvider, Caps, Change, Credentials, Delta, FetchError, FetchErrorKind, Fetched, HttpClient, HttpRequest, HttpResponse, RemoteCalendar, SignIn,
    SyncState, WriteOp, Written,
};
use super::series::Scope;
use url::{Url, basic_auth, canonical_path, encode_path, may_send_auth};
use xml::{APPLE, CALDAV, CS, DAV, Multistatus, Resp};

/// The fixed iCloud server (unofficial; see the module docs).
pub const ICLOUD_URL: &str = "https://caldav.icloud.com";
const PRODID: &str = "-//Folio//Folio Calendar//ES";
const MAX_REDIRECTS: usize = 5;
const MULTIGET_BATCH: usize = 50;
const MAX_SYNC_PAGES: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Generic,
    ICloud,
}

/// CalDAV and iCloud accounts.
pub struct CalDavProvider {
    http: Arc<dyn HttpClient>,
    kind: Kind,
    /// The user's time zone name (IANA), used to write timed events; `None`: UTC.
    local_zone: Option<String>,
    now_ms: Arc<dyn Fn() -> i64 + Send + Sync>,
}

fn system_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl CalDavProvider {
    /// A generic CalDAV provider (`"caldav"`).
    pub fn caldav(http: Arc<dyn HttpClient>) -> Self {
        Self { http, kind: Kind::Generic, local_zone: None, now_ms: Arc::new(system_now) }
    }

    /// iCloud (`"icloud"`): Apple ID + app-specific password on `caldav.icloud.com`.
    pub fn icloud(http: Arc<dyn HttpClient>) -> Self {
        Self { http, kind: Kind::ICloud, local_zone: None, now_ms: Arc::new(system_now) }
    }

    /// The user's IANA time zone (`Europe/Madrid`): new and moved timed events are written in it
    /// (with a `VTIMEZONE`), so other apps repeat them at the same local hour across daylight
    /// saving. Unknown to the built-in table (`tz.rs`) or `None`: written in UTC.
    pub fn with_local_zone(mut self, zone: Option<String>) -> Self {
        self.local_zone = zone;
        self
    }

    /// A fixed clock (tests).
    pub fn with_clock(mut self, now: Arc<dyn Fn() -> i64 + Send + Sync>) -> Self {
        self.now_ms = now;
        self
    }

    fn icloud_kind(&self) -> bool {
        self.kind == Kind::ICloud
    }

    // ---------------------------------------------------------------- HTTP

    fn base_url(&self, account: &Account) -> Result<Url, FetchError> {
        let raw = if self.icloud_kind() { ICLOUD_URL.to_string() } else { cfg(account, "url").unwrap_or_default() };
        parse_user_url(&raw)
    }

    /// Send a request, following up to five redirects by hand. The `Authorization` header goes only
    /// where [`may_send_auth`] allows; `https` never turns into `http`. Returns the final URL too.
    fn request(&self, base: &Url, cred: &Credentials, method: &str, url: &Url, headers: &[(&str, &str)], body: &[u8]) -> Result<(Url, HttpResponse), FetchError> {
        let mut url = url.clone();
        for _ in 0..=MAX_REDIRECTS {
            let mut h: Vec<(String, String)> = headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            if !body.is_empty() {
                let ct = if method == "PUT" { "text/calendar; charset=utf-8" } else { "application/xml; charset=utf-8" };
                h.push(("Content-Type".into(), ct.into()));
            }
            if may_send_auth(base, &url, self.icloud_kind()) {
                h.push(("Authorization".into(), basic_auth(&cred.user, &cred.password)));
            }
            let req = HttpRequest { method: method.to_string(), url: url.as_string(), headers: h, body: body.to_vec() };
            let resp = self.http.send(req)?;
            if matches!(resp.status, 301 | 302 | 303 | 307 | 308)
                && let Some(loc) = resp.header("Location")
            {
                let next = url.join(loc).ok_or_else(|| FetchError::new(FetchErrorKind::BadData, "el servidor redirigió a una dirección no válida"))?;
                if url.scheme == "https" && next.scheme != "https" {
                    return Err(FetchError::new(FetchErrorKind::Config, "el servidor redirigió a una dirección sin cifrar (http); no se sigue"));
                }
                url = next;
                continue;
            }
            return Ok((url, resp));
        }
        Err(FetchError::new(FetchErrorKind::BadData, "demasiadas redirecciones"))
    }

    fn dav(&self, base: &Url, cred: &Credentials, method: &str, url: &Url, depth: Option<&str>, body: &str) -> Result<(Url, HttpResponse), FetchError> {
        let mut headers = vec![];
        if let Some(d) = depth {
            headers.push(("Depth", d));
        }
        self.request(base, cred, method, url, &headers, body.as_bytes())
    }

    /// A PROPFIND/REPORT that must answer 207.
    #[allow(clippy::too_many_arguments)]
    fn multistatus(&self, base: &Url, cred: &Credentials, method: &str, url: &Url, depth: Option<&str>, body: &str, during: During) -> Result<(Url, Multistatus), FetchError> {
        let (final_url, resp) = self.dav(base, cred, method, url, depth, body)?;
        if resp.status != 207 {
            return Err(self.status_error(&resp, during));
        }
        let ms = xml::multistatus(&resp.text(), &final_url)?;
        Ok((final_url, ms))
    }

    fn status_error(&self, resp: &HttpResponse, during: During) -> FetchError {
        status_error(resp, during, self.icloud_kind())
    }

    // ---------------------------------------------------------------- discovery

    /// `(principal, calendar home, single calendar)`.
    fn discover_urls(&self, account: &Account, cred: &Credentials) -> Result<Found, FetchError> {
        let base = self.base_url(account)?;
        let typed_root = base.path == "/" || base.path.is_empty();
        let body = xml::propfind_discovery();
        let mut starts = Vec::new();
        if typed_root {
            starts.push(base.join("/.well-known/caldav").unwrap_or_else(|| base.clone()));
        }
        starts.push(base.clone());
        let mut first: Option<(Url, Multistatus)> = None;
        let mut last_err: Option<FetchError> = None;
        for s in &starts {
            match self.multistatus(&base, cred, "PROPFIND", s, Some("0"), &body, During::SignIn) {
                Ok(r) => {
                    first = Some(r);
                    break;
                }
                // Wrong password is final; anything else: try the next start URL.
                Err(e) if e.kind == FetchErrorKind::Auth || e.kind == FetchErrorKind::Offline => return Err(e),
                Err(e) => last_err = Some(e),
            }
        }
        let Some((at, ms)) = first else {
            // A web page, a 404, a 405 to PROPFIND: not a CalDAV address.
            return Err(last_err.map(|e| if matches!(e.kind, FetchErrorKind::NotFound | FetchErrorKind::BadData | FetchErrorKind::Other) { not_caldav() } else { e }).unwrap_or_else(not_caldav));
        };
        let r = ms.responses.iter().find(|r| r.url.as_ref().is_some_and(|u| u.path.trim_end_matches('/') == at.path.trim_end_matches('/'))).or(ms.responses.first());
        let Some(r) = r else { return Err(not_caldav()) };
        let principal = r.prop_href(DAV, "current-user-principal").and_then(|h| at.join(&h));
        let mut home = r.prop_href(CALDAV, "calendar-home-set").and_then(|h| at.join(&h));
        let is_calendar = r.prop(DAV, "resourcetype").is_some_and(|t| t.child(CALDAV, "calendar").is_some());
        if home.is_none()
            && let Some(p) = &principal
        {
            let (pat, pms) = self.multistatus(&base, cred, "PROPFIND", p, Some("0"), &body, During::SignIn)?;
            home = pms.responses.iter().find_map(|r| r.prop_href(CALDAV, "calendar-home-set")).and_then(|h| pat.join(&h));
        }
        let calendar = is_calendar.then(|| at.as_dir());
        if home.is_none() && calendar.is_none() {
            if principal.is_none() {
                return Err(not_caldav());
            }
            return Err(FetchError::new(FetchErrorKind::Config, "la cuenta no tiene calendarios (el servidor no indica dónde están)"));
        }
        Ok((principal, home.map(|h| h.as_dir()), calendar))
    }

    // ---------------------------------------------------------------- listing

    fn list(&self, account: &Account, cred: &Credentials) -> Result<Vec<RemoteCalendar>, FetchError> {
        let base = self.base_url(account)?;
        let during = During::Sync;
        let mut out = Vec::new();
        if let Some(home) = cfg(account, "home").and_then(|h| Url::parse(&h)) {
            let (_, ms) = self.multistatus(&base, cred, "PROPFIND", &home, Some("1"), &xml::propfind_calendars(), during)?;
            for r in &ms.responses {
                if let Some(c) = calendar_of(r) {
                    out.push(c);
                }
            }
        } else if let Some(cal) = cfg(account, "calendar").and_then(|h| Url::parse(&h)) {
            let (_, ms) = self.multistatus(&base, cred, "PROPFIND", &cal, Some("0"), &xml::propfind_calendars(), during)?;
            out.extend(ms.responses.iter().filter_map(calendar_of));
        } else {
            return Err(FetchError::new(FetchErrorKind::Config, "la cuenta no está configurada: vuelve a añadirla"));
        }
        out.sort_by_key(|c| c.name.to_lowercase());
        Ok(out)
    }

    // ---------------------------------------------------------------- sync

    fn calendar_url(&self, calendar_id: &str) -> Result<Url, FetchError> {
        Url::parse(calendar_id).map(|u| u.as_dir()).ok_or_else(|| FetchError::new(FetchErrorKind::Config, "calendario sin dirección válida"))
    }

    fn do_sync(&self, account: &Account, calendar_id: &str, state: &SyncState, cred: &Credentials) -> Result<Delta, FetchError> {
        let base = self.base_url(account)?;
        let cal = self.calendar_url(calendar_id)?;
        let st = State::parse(state);
        // The collection's own properties: what it supports, its token and ctag, whether we may write.
        let (_, ms) = self.multistatus(&base, cred, "PROPFIND", &cal, Some("0"), &xml::propfind_calendars(), During::Sync)?;
        let me = ms.responses.iter().find(|r| r.path.trim_end_matches('/') == canonical_path(&cal).trim_end_matches('/')).or(ms.responses.first());
        let Some(me) = me else { return Err(FetchError::new(FetchErrorKind::BadData, "el servidor no describió el calendario")) };
        let writable = writable_of(me);
        let has_sync = me.prop(DAV, "supported-report-set").is_some_and(|s| s.contains(DAV, "sync-collection"));
        let ctag = me.prop_text(CS, "getctag");
        match st {
            State::Token(t) if has_sync => self.sync_by_token(&base, &cal, cred, Some(&t), writable),
            State::Etags { ctag: old, etags } if !has_sync => {
                if old.is_some() && old == ctag {
                    return Ok(Delta { next: state.clone(), ..Delta::default() });
                }
                self.sync_by_etags(&base, &cal, cred, Some(&etags), ctag, writable)
            }
            // First sync, or the server changed what it supports: start over.
            _ if has_sync => self.sync_by_token(&base, &cal, cred, None, writable),
            _ => self.sync_by_etags(&base, &cal, cred, None, ctag, writable),
        }
    }

    fn sync_by_token(&self, base: &Url, cal: &Url, cred: &Credentials, token: Option<&str>, writable: bool) -> Result<Delta, FetchError> {
        let full = token.is_none();
        let mut token = token.map(str::to_string);
        let mut changed: BTreeMap<String, Option<String>> = BTreeMap::new();
        let mut removed: BTreeSet<String> = BTreeSet::new();
        let cal_path = canonical_path(cal);
        for _ in 0..MAX_SYNC_PAGES {
            let (at, resp) = self.dav(base, cred, "REPORT", cal, Some("0"), &xml::sync_collection(token.as_deref()))?;
            if resp.status != 207 {
                let body = resp.text();
                if token.is_some() && (400..500).contains(&resp.status) && body.contains("valid-sync-token") {
                    return Err(FetchError::new(FetchErrorKind::SyncTokenInvalid, "el servidor pide sincronizar de nuevo desde cero"));
                }
                return Err(self.status_error(&resp, During::Sync));
            }
            let ms = xml::multistatus(&resp.text(), &at)?;
            let mut truncated = false;
            for r in &ms.responses {
                if r.path.trim_end_matches('/') == cal_path.trim_end_matches('/') {
                    // RFC 6578 §3.6: 507 on the request URI = more to come with the new token.
                    truncated |= r.status == Some(507);
                    continue;
                }
                if r.path.ends_with('/') {
                    continue; // a sub-collection
                }
                if r.status == Some(404) {
                    changed.remove(&r.path);
                    removed.insert(r.path.clone());
                } else if !r.props.is_empty() || r.status.is_none_or(|s| (200..300).contains(&s)) {
                    removed.remove(&r.path);
                    changed.insert(r.path.clone(), r.prop_text(DAV, "getetag"));
                }
            }
            let new = ms.sync_token.clone().ok_or_else(|| FetchError::new(FetchErrorKind::BadData, "el servidor no devolvió un sync-token"))?;
            let same = token.as_deref() == Some(new.as_str());
            token = Some(new);
            if !truncated || same {
                break;
            }
        }
        let mut warnings = Vec::new();
        let mut changes: Vec<Change> = removed.into_iter().filter(|_| !full).map(|p| Change::Remove { external_id: p }).collect();
        let hrefs: Vec<String> = changed.keys().cloned().collect();
        changes.extend(self.fetch_resources(base, cal, cred, &hrefs, writable, &mut warnings)?);
        let next = State::Token(token.unwrap_or_default()).to_state();
        Ok(Delta { changes, next, full, warnings })
    }

    fn sync_by_etags(&self, base: &Url, cal: &Url, cred: &Credentials, known: Option<&BTreeMap<String, String>>, ctag: Option<String>, writable: bool) -> Result<Delta, FetchError> {
        let (_, ms) = self.multistatus(base, cred, "REPORT", cal, Some("1"), &xml::query_etags(), During::Sync)?;
        let cal_path = canonical_path(cal);
        let mut now: BTreeMap<String, String> = BTreeMap::new();
        for r in &ms.responses {
            if r.path.trim_end_matches('/') == cal_path.trim_end_matches('/') || r.path.ends_with('/') || r.status.is_some_and(|s| s == 404) {
                continue;
            }
            now.insert(r.path.clone(), r.prop_text(DAV, "getetag").unwrap_or_default());
        }
        let full = known.is_none();
        let empty = BTreeMap::new();
        let known = known.unwrap_or(&empty);
        let mut changes: Vec<Change> = if full { Vec::new() } else { known.keys().filter(|p| !now.contains_key(*p)).map(|p| Change::Remove { external_id: p.clone() }).collect() };
        let hrefs: Vec<String> = now.iter().filter(|(p, e)| full || known.get(*p) != Some(*e) || e.is_empty()).map(|(p, _)| p.clone()).collect();
        let mut warnings = Vec::new();
        changes.extend(self.fetch_resources(base, cal, cred, &hrefs, writable, &mut warnings)?);
        Ok(Delta { changes, next: State::Etags { ctag, etags: now }.to_state(), full, warnings })
    }

    /// Download resources by path with calendar-multiget and turn them into changes.
    fn fetch_resources(&self, base: &Url, cal: &Url, cred: &Credentials, paths: &[String], writable: bool, warnings: &mut Vec<String>) -> Result<Vec<Change>, FetchError> {
        let mut out = Vec::new();
        for chunk in paths.chunks(MULTIGET_BATCH) {
            let hrefs: Vec<String> = chunk.iter().map(|p| encode_path(p)).collect();
            let (_, ms) = self.multistatus(base, cred, "REPORT", cal, None, &xml::multiget(&hrefs), During::Sync)?;
            for r in &ms.responses {
                if r.status == Some(404) {
                    out.push(Change::Remove { external_id: r.path.clone() });
                    continue;
                }
                let Some(data) = r.prop(CALDAV, "calendar-data").map(|d| d.text.clone()).filter(|d| !d.trim().is_empty()) else { continue };
                out.extend(ical::resource_changes(&r.path, r.prop_text(DAV, "getetag").as_deref(), &data, writable, warnings));
            }
        }
        Ok(out)
    }

    // ---------------------------------------------------------------- writes

    fn do_write(&self, account: &Account, calendar_id: &str, op: &WriteOp, cred: &Credentials) -> Result<Written, FetchError> {
        let base = self.base_url(account)?;
        let cal = self.calendar_url(calendar_id)?;
        let now = (self.now_ms)();
        let zone = self.local_zone.as_deref();
        match op {
            WriteOp::Create { id, data } => {
                let name: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '-' }).collect();
                if name.is_empty() {
                    return Err(FetchError::new(FetchErrorKind::Config, "evento sin identificador"));
                }
                let url = cal.join(&format!("{name}.ics")).ok_or_else(|| FetchError::new(FetchErrorKind::Config, "dirección no válida"))?;
                let body = ical::new_resource(&name, data, zone, PRODID, now);
                let (at, resp) = self.request(&base, cred, "PUT", &url, &[("If-None-Match", "*")], body.as_bytes())?;
                match resp.status {
                    200..=299 => Ok(written(canonical_path(&at), &resp)),
                    _ => Err(self.status_error(&resp, During::Write)),
                }
            }
            WriteOp::Update { id, etag, data, scope } => {
                whole_series(*scope)?;
                let path = resource_path(id)?;
                let url = cal.join(&encode_path(path)).ok_or_else(|| FetchError::new(FetchErrorKind::Config, "dirección no válida"))?;
                // The stored copy to edit; without one, today's copy from the server (and its ETag
                // must still be the one the user edited).
                let raw = match &data.raw {
                    Some(r) => r.clone(),
                    None => {
                        let (_, resp) = self.request(&base, cred, "GET", &url, &[], &[])?;
                        if resp.status == 404 {
                            return Err(FetchError::new(FetchErrorKind::Conflict, "el evento se borró en el servidor"));
                        }
                        if !(200..300).contains(&resp.status) {
                            return Err(self.status_error(&resp, During::Write));
                        }
                        if let (Some(want), Some(got)) = (etag, resp.header("ETag"))
                            && want != got
                        {
                            return Err(FetchError::new(FetchErrorKind::Conflict, "el evento cambió en el servidor"));
                        }
                        resp.text()
                    }
                };
                let body = ical::update_resource(&raw, data, zone, now)
                    .ok_or_else(|| FetchError::new(FetchErrorKind::Config, "este evento no se puede editar desde Folio (solo tiene ocurrencias sueltas)"))?;
                let headers: Vec<(&str, &str)> = etag.as_deref().map(|e| vec![("If-Match", e)]).unwrap_or_default();
                let (at, resp) = self.request(&base, cred, "PUT", &url, &headers, body.as_bytes())?;
                match resp.status {
                    200..=299 => Ok(written(canonical_path(&at), &resp)),
                    404 => Err(FetchError::new(FetchErrorKind::Conflict, "el evento se borró en el servidor")),
                    _ => Err(self.status_error(&resp, During::Write)),
                }
            }
            WriteOp::Delete { id, etag, scope } => {
                whole_series(*scope)?;
                let path = resource_path(id)?;
                let url = cal.join(&encode_path(path)).ok_or_else(|| FetchError::new(FetchErrorKind::Config, "dirección no válida"))?;
                let headers: Vec<(&str, &str)> = etag.as_deref().map(|e| vec![("If-Match", e)]).unwrap_or_default();
                let (_, resp) = self.request(&base, cred, "DELETE", &url, &headers, &[])?;
                match resp.status {
                    // Already gone: what we wanted.
                    200..=299 | 404 | 410 => Ok(Written { external_id: path.to_string(), etag: None, sync: SyncStatus::Synced }),
                    _ => Err(self.status_error(&resp, During::Write)),
                }
            }
        }
    }
}

fn written(path: String, resp: &HttpResponse) -> Written {
    // Only a strong ETag means the server kept exactly what we sent (RFC 4791 §5.3.4).
    let etag = resp.header("ETag").filter(|e| !e.starts_with("W/")).map(str::to_string);
    Written { external_id: path, etag, sync: SyncStatus::Synced }
}

fn whole_series(scope: Scope) -> Result<(), FetchError> {
    if scope == Scope::All {
        Ok(())
    } else {
        Err(FetchError::new(FetchErrorKind::Config, "CalDAV cambia series enteras: «solo esta» y «esta y las siguientes» se envían como cambios de la serie"))
    }
}

/// The resource path of an item id (`<path>` or `<path>#<rid>` for an override, which Folio does not edit).
fn resource_path(id: &str) -> Result<&str, FetchError> {
    if id.contains('#') {
        return Err(FetchError::new(FetchErrorKind::Config, "las ocurrencias cambiadas de una serie no se editan desde Folio"));
    }
    if !id.starts_with('/') {
        return Err(FetchError::new(FetchErrorKind::Config, "identificador de evento no válido"));
    }
    Ok(id)
}

fn cfg(a: &Account, k: &str) -> Option<String> {
    a.config.get(k).and_then(|v| v.as_str()).map(str::to_string).filter(|s| !s.trim().is_empty())
}

fn not_caldav() -> FetchError {
    FetchError::new(FetchErrorKind::NotFound, "no se encontró un servidor CalDAV en esa dirección")
}

/// The address the user typed: `https://` assumed when no scheme is given.
fn parse_user_url(raw: &str) -> Result<Url, FetchError> {
    let t = raw.trim();
    let with_scheme = if t.contains("://") { t.to_string() } else { format!("https://{t}") };
    Url::parse(&with_scheme).ok_or_else(|| FetchError::new(FetchErrorKind::Config, "la dirección del servidor no es válida (https://...)"))
}

type Found = (Option<Url>, Option<Url>, Option<Url>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum During {
    SignIn,
    Sync,
    Write,
}

fn retry_after(resp: &HttpResponse) -> Option<u64> {
    resp.header("Retry-After").and_then(|v| v.trim().parse::<u64>().ok())
}

fn status_error(resp: &HttpResponse, during: During, icloud: bool) -> FetchError {
    let s = resp.status;
    let (kind, msg): (FetchErrorKind, String) = match s {
        401 | 403 if during == During::SignIn => (
            FetchErrorKind::Auth,
            if icloud {
                "Apple ID o contraseña incorrectos. iCloud necesita una contraseña específica de app (se crea en account.apple.com)".into()
            } else {
                "usuario o contraseña incorrectos (si el servidor usa contraseñas de app, usa una)".into()
            },
        ),
        401 => (
            FetchErrorKind::AuthExpired,
            if icloud { "iCloud ya no acepta la contraseña de app: vuelve a iniciar sesión con una nueva".into() } else { "el servidor ya no acepta la contraseña: vuelve a iniciar sesión".into() },
        ),
        403 if during == During::Write => (FetchErrorKind::Auth, "el servidor no permite cambiar este calendario".into()),
        403 => (FetchErrorKind::Auth, "el servidor no permite leer este calendario".into()),
        404 | 410 => (FetchErrorKind::NotFound, "el calendario o el evento ya no existe en el servidor".into()),
        412 => (FetchErrorKind::Conflict, "el evento cambió en el servidor mientras lo editabas".into()),
        429 => (FetchErrorKind::Throttled { retry_after_s: retry_after(resp) }, "el servidor pide esperar antes de volver a intentarlo".into()),
        503 if retry_after(resp).is_some() => (FetchErrorKind::Throttled { retry_after_s: retry_after(resp) }, "el servidor pide esperar antes de volver a intentarlo".into()),
        507 => (FetchErrorKind::Other, "el servidor no tiene espacio para guardar el evento".into()),
        400 | 415 | 422 if during == During::Write => (FetchErrorKind::BadData, format!("el servidor rechazó el evento (error {s})")),
        _ => (FetchErrorKind::Other, format!("error {s} del servidor")),
    };
    FetchError::new(kind, msg)
}

fn writable_of(r: &Resp) -> bool {
    match r.prop(DAV, "current-user-privilege-set") {
        // RFC 3744 §5.4; `write` contains `write-content` and `bind` (§3.2), `all` everything.
        Some(set) => ["all", "write", "write-content", "bind"].iter().any(|p| set.contains(DAV, p)),
        // Not reported: assume yes; the server refuses with 403 if not.
        None => true,
    }
}

fn calendar_of(r: &Resp) -> Option<RemoteCalendar> {
    r.prop(DAV, "resourcetype")?.child(CALDAV, "calendar")?;
    // RFC 4791 §5.2.3: absent = any component type.
    if let Some(set) = r.prop(CALDAV, "supported-calendar-component-set") {
        let mut comps = set.children(CALDAV, "comp").peekable();
        let any = comps.peek().is_some();
        let has_event = comps.any(|c| c.attr("name").is_some_and(|n| n.eq_ignore_ascii_case("VEVENT")));
        if any && !has_event {
            return None;
        }
    }
    let url = r.url.as_ref()?.as_dir();
    let name = r.prop_text(DAV, "displayname").unwrap_or_else(|| {
        let p = canonical_path(&url);
        p.trim_end_matches('/').rsplit('/').next().unwrap_or("Calendario").to_string()
    });
    let color = r.prop_text(APPLE, "calendar-color").filter(|c| c.starts_with('#') && (c.len() == 7 || c.len() == 9));
    Some(RemoteCalendar {
        id: url.as_string(),
        name,
        color,
        writable: writable_of(r),
        is_primary: false,
        change_tag: r.prop_text(DAV, "sync-token").or_else(|| r.prop_text(CS, "getctag")),
    })
}

/// The sync state's JSON.
enum State {
    None,
    Token(String),
    Etags { ctag: Option<String>, etags: BTreeMap<String, String> },
}

impl State {
    fn parse(s: &SyncState) -> State {
        let Some(v) = s.0.as_deref().and_then(|t| serde_json::from_str::<serde_json::Value>(t).ok()) else { return State::None };
        if let Some(t) = v.get("token").and_then(|t| t.as_str()) {
            return State::Token(t.to_string());
        }
        if let Some(e) = v.get("etags").and_then(|e| e.as_object()) {
            return State::Etags {
                ctag: v.get("ctag").and_then(|c| c.as_str()).map(str::to_string),
                etags: e.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect(),
            };
        }
        State::None
    }
    fn to_state(&self) -> SyncState {
        SyncState(match self {
            State::None => None,
            State::Token(t) => Some(json!({ "token": t }).to_string()),
            State::Etags { ctag, etags } => Some(json!({ "ctag": ctag, "etags": etags }).to_string()),
        })
    }
}

impl CalendarProvider for CalDavProvider {
    fn id(&self) -> &'static str {
        match self.kind {
            Kind::Generic => "caldav",
            Kind::ICloud => "icloud",
        }
    }
    fn label(&self) -> &'static str {
        match self.kind {
            Kind::Generic => "CalDAV",
            Kind::ICloud => "iCloud",
        }
    }
    fn validate(&self, config: &serde_json::Value) -> Result<(), FetchError> {
        if self.icloud_kind() {
            return Ok(());
        }
        parse_user_url(config.get("url").and_then(|v| v.as_str()).unwrap_or("")).map(|_| ())
    }
    /// Account providers are synced through [`CalendarProvider::sync`]; a plain fetch of a source
    /// is not possible without credentials.
    fn fetch(&self, _source: &Source) -> Result<Fetched, FetchError> {
        Err(FetchError::new(FetchErrorKind::Config, "los calendarios de una cuenta se sincronizan con la cuenta"))
    }
    fn writable(&self) -> bool {
        true
    }
    fn sign_in(&self) -> SignIn {
        match self.kind {
            Kind::Generic => SignIn::Password {
                server: None,
                help: "La dirección del servidor CalDAV, tu usuario y tu contraseña. Si el servicio usa contraseñas de app (Fastmail, Nextcloud con dos pasos), crea una y úsala aquí.",
            },
            Kind::ICloud => SignIn::Password {
                server: Some(ICLOUD_URL),
                help: "Tu Apple ID (correo) y una contraseña específica de app, no la de tu cuenta: créala en account.apple.com › Inicio de sesión y seguridad › Contraseñas específicas de app.",
            },
        }
    }
    fn capabilities(&self) -> Caps {
        Caps { write: true, attendees: false, respond: false, incremental: true, tasks: false, accounts: true }
    }
    fn discover(&self, account: &Account, cred: &Credentials) -> Result<Account, FetchError> {
        let (principal, home, calendar) = self.discover_urls(account, cred)?;
        let mut a = account.clone();
        let mut cfg = a.config.as_object().cloned().unwrap_or_default();
        if self.icloud_kind() {
            cfg.insert("url".into(), json!(ICLOUD_URL));
        }
        for (k, v) in [("principal", principal), ("home", home), ("calendar", calendar)] {
            match v {
                Some(u) => cfg.insert(k.into(), json!(u.as_string())),
                None => cfg.remove(k),
            };
        }
        a.config = serde_json::Value::Object(cfg);
        a.provider = self.id().to_string();
        if a.display.trim().is_empty() {
            a.display = cred.user.clone();
        }
        Ok(a)
    }
    fn list_calendars(&self, account: &Account, cred: &Credentials) -> Result<Vec<RemoteCalendar>, FetchError> {
        self.list(account, cred)
    }
    fn sync(&self, account: &Account, calendar_id: &str, state: &SyncState, cred: &Credentials) -> Result<Delta, FetchError> {
        self.do_sync(account, calendar_id, state, cred)
    }
    fn write(&self, account: &Account, calendar_id: &str, op: &WriteOp, cred: &Credentials) -> Result<Written, FetchError> {
        self.do_write(account, calendar_id, op, cred)
    }
}
