//! Outlook.com and Microsoft 365 calendars through Microsoft Graph v1.0 (`"microsoft"`).
//! **Sin probar con una cuenta real**: written from the official docs (cited inline) and tested
//! against an in-memory HTTP client only.
//!
//! The app signs in (OAuth) and passes a fresh access token as [`Credentials::password`]; every
//! request sends it as `Authorization: Bearer`. Base URL `https://graph.microsoft.com/v1.0`.
//! Absolute links the server returns (`@odata.nextLink`, `@odata.deltaLink`) are followed only when
//! they start with the base URL, so the token never goes to another host.
//!
//! ## Occurrences, not series
//!
//! Graph expands recurring series into occurrences inside a date window (`calendarView`). Folio
//! therefore sees every occurrence as its own item (`rrule` is `None`); `raw` keeps `type`
//! (`occurrence`, `exception`, `singleInstance`) and `seriesMasterId`. Editing such an item with
//! [`WriteOp::Update`] changes only that occurrence (Graph ids already name one occurrence). Series
//! masters are skipped. **Creating** an item with an `rrule` makes a series
//! ([`recurrence::pattern_from_rrule`]).
//!
//! ## Sync window and delta
//!
//! The window is the start of the UTC day 180 days before now to 365 days after now. Incremental
//! sync is `calendarView/delta` (event-delta.md, delta-query-events.md): follow `@odata.nextLink`
//! until `@odata.deltaLink`, which is stored. The v1.0 docs only document `/me/calendarView/delta`
//! (the default calendar); the per-calendar path `/me/calendars/{id}/calendarView/delta` is not
//! documented. If the first request of a full round answers 400, 404, 405 or 501, the calendar is
//! synced by plain listing (`calendarView`, always `full: true`) and `"mode":"list"` is remembered.
//! `@removed` entries become [`Change::Remove`]. HTTP 410 (or an error code `syncStateNotFound` /
//! `resyncRequired`, or a 400 on a stored link) gives [`FetchErrorKind::SyncTokenInvalid`].
//!
//! The delta link encodes the window it was made for, so an incremental round keeps the stored
//! window; when the new `from` is more than 30 days later than the stored one, a full round starts.
//! Pages ask for UTC times, text bodies and 100 events per page via `Prefer` headers.
//!
//! State JSON (`SyncState`): `{"mode":"delta","link":"<deltaLink>","from":ms,"to":ms}` or
//! `{"mode":"list","from":ms,"to":ms}`.
//!
//! ## Editable
//!
//! An item is editable when the calendar's `canEdit` is true (read once per sync with
//! `GET /me/calendars/{id}?$select=canEdit`) and the user is the organizer (`isOrganizer`).
//!
//! ## Item `raw` (JSON text)
//!
//! `{"notes": body.content as received, "location": location.displayName as received,
//! "type": ..., "seriesMasterId": ...}`. Updates send `body`/`location` only when they differ from
//! `raw`, so HTML bodies and rich locations made in Outlook survive.
//!
//! ## Teams
//!
//! When `account.config["teams"] == true`, a `Create` asks for an online meeting if the calendar's
//! `allowedOnlineMeetingProviders` lists `teamsForBusiness`; otherwise the event is created without.

mod recurrence;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use serde_json::{Value, json};

use super::date::{iso, parse_iso};
use super::model::{ExternalItem, ItemData, ItemKind, Source, SyncStatus, When, utc_day};
use super::provider::{
    Account, CalendarProvider, Caps, Change, Credentials, Delta, FetchError, FetchErrorKind, Fetched, HttpClient, HttpRequest, HttpResponse, RemoteCalendar, SignIn,
    SyncState, WriteOp, Written,
};

const BASE: &str = "https://graph.microsoft.com/v1.0";
const DAY_MS: i64 = 86_400_000;
const MAX_PAGES: usize = 1000;

/// Events of a round and its deltaLink; `None` when the first request was refused (delta unsupported).
type Pulled = Option<(Vec<Value>, Option<String>)>;

/// Microsoft accounts (Graph v1.0).
pub struct GraphProvider {
    http: Arc<dyn HttpClient>,
    base: String,
    now_ms: Arc<dyn Fn() -> i64 + Send + Sync>,
    /// The user's zone (a built-in one): new and changed events are written in it, so a series keeps
    /// its local time across daylight saving changes. `None`: UTC.
    zone: Option<String>,
}

fn system_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Percent-encode every byte outside `A-Za-z0-9-._~`.
fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn bad_data() -> FetchError {
    FetchError::new(FetchErrorKind::BadData, "Respuesta no válida de Microsoft")
}

/// The Graph `error.code` of an answer, if any (never the message text).
fn error_code(resp: &HttpResponse) -> Option<String> {
    let v: Value = serde_json::from_slice(&resp.body).ok()?;
    v.get("error")?.get("code")?.as_str().map(str::to_string)
}

/// Status to error (event-delete.md, throttling.md: 429 and 503/504 carry `Retry-After`).
fn map_status(resp: &HttpResponse) -> FetchError {
    use FetchErrorKind as K;
    match resp.status {
        401 => FetchError::new(K::AuthExpired, "La sesión con Microsoft ha caducado: inicia sesión de nuevo"),
        403 => FetchError::new(K::Auth, "Microsoft ha denegado el acceso al calendario"),
        404 => FetchError::new(K::NotFound, "Microsoft no encuentra el calendario o el evento"),
        412 => FetchError::new(K::Conflict, "El evento ha cambiado en Outlook desde que lo leíste"),
        429 | 503 | 504 => FetchError::new(
            K::Throttled { retry_after_s: resp.header("Retry-After").and_then(|v| v.trim().parse::<u64>().ok()) },
            "Microsoft pide esperar antes de volver a intentarlo",
        ),
        s => FetchError::new(K::Other, format!("Microsoft respondió con error {s} ({})", error_code(resp).unwrap_or_else(|| "sin código".into()))),
    }
}

fn ok(resp: HttpResponse) -> Result<HttpResponse, FetchError> {
    if (200..300).contains(&resp.status) { Ok(resp) } else { Err(map_status(&resp)) }
}

fn json_of(resp: &HttpResponse) -> Result<Value, FetchError> {
    serde_json::from_slice(&resp.body).map_err(|_| bad_data())
}

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

fn is_resync(resp: &HttpResponse, stored: bool) -> bool {
    if resp.status == 410 || (stored && resp.status == 400) {
        return true;
    }
    error_code(resp).map(|c| c.to_ascii_lowercase()).is_some_and(|c| c.contains("syncstatenotfound") || c.contains("resyncrequired"))
}

/// Graph `dateTime` (`2026-06-15T10:00:00.0000000`, up to 7 fraction digits) to Unix ms.
fn parse_dt(t: &str) -> Option<i64> {
    let day = parse_iso(t)?;
    let rest = t.trim().get(11..).unwrap_or("");
    let rest = rest.trim_end_matches('Z');
    let (hms, frac) = rest.split_once('.').unwrap_or((rest, ""));
    let mut it = hms.split(':');
    let h: i64 = it.next().filter(|x| !x.is_empty()).map_or(Some(0), |x| x.parse().ok())?;
    let m: i64 = it.next().map_or(Some(0), |x| x.parse().ok())?;
    let sec: i64 = it.next().map_or(Some(0), |x| x.parse().ok())?;
    let digits: String = frac.chars().take(3).collect();
    let ms: i64 = if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) { 0 } else { format!("{digits:0<3}").parse().ok()? };
    Some(day * DAY_MS + ((h * 60 + m) * 60 + sec) * 1000 + ms)
}

fn fmt_ms(ms: i64) -> String {
    let day = ms.div_euclid(DAY_MS);
    let r = ms.rem_euclid(DAY_MS) / 1000;
    format!("{}T{:02}:{:02}:{:02}", iso(day), r / 3600, r / 60 % 60, r % 60)
}

fn fmt_z(ms: i64) -> String {
    format!("{}Z", fmt_ms(ms))
}

fn color_of_enum(c: &str) -> Option<&'static str> {
    Some(match c {
        "lightBlue" => "#6FB1E8",
        "lightGreen" => "#7CC576",
        "lightOrange" => "#F5A25D",
        "lightGray" => "#A8A8A8",
        "lightYellow" => "#F2D45C",
        "lightTeal" => "#5FC6C0",
        "lightPink" => "#E98BB5",
        "lightBrown" => "#B58A6A",
        "lightRed" => "#E8716F",
        _ => return None, // auto, maxColor
    })
}

impl GraphProvider {
    pub fn new(http: Arc<dyn HttpClient>) -> Self {
        Self { http, base: BASE.to_string(), now_ms: Arc::new(system_now), zone: None }
    }

    /// Another base URL (tests).
    pub fn with_base(mut self, url: impl Into<String>) -> Self {
        self.base = url.into().trim_end_matches('/').to_string();
        self
    }

    /// The zone to write events in (an IANA or Windows name the built-in table knows; others: UTC).
    pub fn with_local_zone(mut self, zone: Option<String>) -> Self {
        self.zone = zone.filter(|z| super::tz::windows_name(z).is_some());
        self
    }

    /// A fixed clock, Unix ms (tests).
    pub fn with_clock(mut self, now: Arc<dyn Fn() -> i64 + Send + Sync>) -> Self {
        self.now_ms = now;
        self
    }

    fn send(&self, method: &str, url: &str, cred: &Credentials, extra: &[(&str, &str)], body: Option<&Value>) -> Result<HttpResponse, FetchError> {
        let mut headers = vec![("Authorization".to_string(), format!("Bearer {}", cred.password)), ("Accept".to_string(), "application/json".to_string())];
        for (k, v) in extra {
            headers.push((k.to_string(), v.to_string()));
        }
        let body = match body {
            Some(b) => {
                headers.push(("Content-Type".into(), "application/json".into()));
                serde_json::to_vec(b).map_err(|_| bad_data())?
            }
            None => Vec::new(),
        };
        self.http.send(HttpRequest { method: method.into(), url: url.into(), headers, body })
    }

    fn get_json(&self, url: &str, cred: &Credentials) -> Result<Value, FetchError> {
        json_of(&ok(self.send("GET", url, cred, &[], None)?)?)
    }

    /// A link the server gave us, only if it stays on the Graph base URL.
    fn own_link<'a>(&self, link: &'a str) -> Result<&'a str, FetchError> {
        if link.starts_with(&self.base) { Ok(link) } else { Err(bad_data()) }
    }

    fn cal_url(&self, id: &str) -> String {
        format!("{}/me/calendars/{}", self.base, enc(id))
    }

    fn window(&self) -> (i64, i64) {
        let now = (self.now_ms)();
        (utc_day(now - 180 * DAY_MS) * DAY_MS, now + 365 * DAY_MS)
    }

    /// Pages of events (`value` entries) until a deltaLink (delta) or the last page (list).
    fn pull(&self, first: String, cred: &Credentials, delta: bool, stored: bool, may_fall_back: bool) -> Result<Pulled, FetchError> {
        const PREFER: [(&str, &str); 3] =
            [("Prefer", "outlook.timezone=\"UTC\""), ("Prefer", "outlook.body-content-type=\"text\""), ("Prefer", "odata.maxpagesize=100")];
        let mut url = first;
        let mut out = Vec::new();
        for page in 0..MAX_PAGES {
            let resp = self.send("GET", &url, cred, &PREFER, None)?;
            if page == 0 && may_fall_back && matches!(resp.status, 400 | 404 | 405 | 501) {
                return Ok(None);
            }
            if delta && resp.status >= 400 && is_resync(&resp, stored) {
                return Err(FetchError::new(FetchErrorKind::SyncTokenInvalid, "La sincronización de Outlook debe empezar de nuevo"));
            }
            let v = json_of(&ok(resp)?)?;
            if let Some(a) = v.get("value").and_then(Value::as_array) {
                out.extend(a.iter().cloned());
            }
            if let Some(n) = s(&v, "@odata.nextLink") {
                url = self.own_link(n)?.to_string();
            } else if delta {
                let d = s(&v, "@odata.deltaLink").ok_or_else(bad_data)?;
                return Ok(Some((out, Some(self.own_link(d)?.to_string()))));
            } else {
                return Ok(Some((out, None)));
            }
        }
        Err(bad_data())
    }
}

/// Map one Graph event; `None` for series masters.
fn map_event(ev: &Value, can_write: bool, warnings: &mut Vec<String>, tz_warned: &mut bool) -> Option<Change> {
    let id = s(ev, "id")?.to_string();
    if ev.get("@removed").is_some() {
        return Some(Change::Remove { external_id: id });
    }
    let kind = s(ev, "type").unwrap_or("singleInstance");
    if kind == "seriesMaster" {
        return None;
    }
    let all_day = ev.get("isAllDay").and_then(Value::as_bool).unwrap_or(false);
    let mut point = |k: &str| -> Option<i64> {
        let o = ev.get(k)?;
        if !*tz_warned && s(o, "timeZone").is_some_and(|z| !z.eq_ignore_ascii_case("UTC")) {
            *tz_warned = true;
            warnings.push("Algunos eventos de Outlook llegan en otra zona horaria y se han leído como UTC".into());
        }
        parse_dt(s(o, "dateTime")?)
    };
    let (st, en) = (point("start")?, point("end"));
    let (start, end) = if all_day {
        (When::Date(st.div_euclid(DAY_MS)), en.map(|e| When::Date(e.div_euclid(DAY_MS))))
    } else {
        (When::Instant(st), en.map(When::Instant))
    };
    let notes_raw = ev.get("body").and_then(|b| s(b, "content")).unwrap_or("");
    let location_raw = ev.get("location").and_then(|l| s(l, "displayName")).unwrap_or("");
    let url = ev
        .get("onlineMeeting")
        .and_then(|o| s(o, "joinUrl"))
        .filter(|u| !u.is_empty())
        .or_else(|| s(ev, "webLink"))
        .filter(|u| !u.is_empty())
        .map(str::to_string);
    let alarms = if ev.get("isReminderOn").and_then(Value::as_bool) == Some(true) {
        ev.get("reminderMinutesBeforeStart").and_then(Value::as_u64).map(|m| vec![m as u32]).unwrap_or_default()
    } else {
        Vec::new()
    };
    // attendees[].emailAddress {name, address} (resources excluded: type "resource").
    let mut attendees: Vec<String> = Vec::new();
    for a in ev.get("attendees").and_then(Value::as_array).into_iter().flatten() {
        if s(a, "type") == Some("resource") {
            continue;
        }
        let Some(e) = a.get("emailAddress") else { continue };
        let name = s(e, "name").map(str::trim).filter(|n| !n.is_empty()).or_else(|| s(e, "address").map(str::trim)).unwrap_or("");
        if !name.is_empty() && !attendees.iter().any(|x| x == name) {
            attendees.push(name.to_string());
        }
    }
    let raw = json!({ "notes": notes_raw, "location": location_raw, "type": kind, "seriesMasterId": s(ev, "seriesMasterId") });
    let item = ExternalItem {
        external_id: id,
        kind: ItemKind::Event,
        data: ItemData {
            title: s(ev, "subject").unwrap_or("").to_string(),
            notes: notes_raw.trim().to_string(),
            location: location_raw.to_string(),
            start,
            end,
            rrule: None,
            exdates: Vec::new(),
            url,
            alarms,
            attendees,
            raw: Some(raw.to_string()),
        },
        editable: can_write && ev.get("isOrganizer").and_then(Value::as_bool).unwrap_or(true),
        sync: SyncStatus::Synced,
    };
    Some(Change::Upsert { item, etag: s(ev, "@odata.etag").map(str::to_string) })
}

fn day_of(w: When) -> i64 {
    match w {
        When::Date(d) => d,
        When::Floating(w) => w.day,
        When::Instant(ms) => utc_day(ms),
    }
}

fn ms_of(w: When) -> i64 {
    match w {
        When::Date(d) => d * DAY_MS,
        When::Floating(w) => w.to_ms(),
        When::Instant(ms) => ms,
    }
}

fn dt(ms: i64) -> Value {
    json!({ "dateTime": fmt_ms(ms), "timeZone": "UTC" })
}

/// An instant in the user's zone (Windows name), or in UTC.
fn dt_in(zone: Option<&str>, ms: i64) -> Value {
    match zone.and_then(|z| super::tz::windows_name(z).map(|w| (z, w))) {
        Some((z, w)) => json!({ "dateTime": fmt_ms(super::tz::wall_in(z, ms).to_ms()), "timeZone": w }),
        None => dt(ms),
    }
}

/// The local day of a start (the first day of a series).
fn local_day(zone: Option<&str>, w: When) -> i64 {
    match (w, zone) {
        (When::Instant(ms), Some(z)) => super::tz::wall_in(z, ms).day,
        _ => day_of(w),
    }
}

/// Fields of an event body shared by create and update (not body/location/recurrence).
fn common_fields(d: &ItemData, zone: Option<&str>) -> serde_json::Map<String, Value> {
    let mut m = serde_json::Map::new();
    m.insert("subject".into(), json!(d.title));
    if d.all_day() {
        let a = day_of(d.start);
        let b = d.end.map(day_of).filter(|b| *b > a).unwrap_or(a + 1);
        m.insert("isAllDay".into(), json!(true));
        m.insert("start".into(), dt(a * DAY_MS));
        m.insert("end".into(), dt(b * DAY_MS));
    } else {
        let a = ms_of(d.start);
        let b = d.end.map(ms_of).filter(|b| *b > a).unwrap_or(a + 30 * 60_000);
        m.insert("isAllDay".into(), json!(false));
        m.insert("start".into(), dt_in(zone, a));
        m.insert("end".into(), dt_in(zone, b));
    }
    match d.alarms.first() {
        Some(a) => {
            m.insert("isReminderOn".into(), json!(true));
            m.insert("reminderMinutesBeforeStart".into(), json!(a));
        }
        None => {
            m.insert("isReminderOn".into(), json!(false));
        }
    }
    m
}

impl CalendarProvider for GraphProvider {
    fn id(&self) -> &'static str {
        "microsoft"
    }
    fn label(&self) -> &'static str {
        "Outlook y Microsoft 365"
    }
    fn validate(&self, _config: &serde_json::Value) -> Result<(), FetchError> {
        Ok(())
    }
    fn fetch(&self, _source: &Source) -> Result<Fetched, FetchError> {
        Err(FetchError::new(FetchErrorKind::Config, "Outlook calendars sync with their account"))
    }
    fn sign_in(&self) -> SignIn {
        SignIn::OAuth { help: "Se abrirá tu navegador para iniciar sesión con Microsoft." }
    }
    fn writable(&self) -> bool {
        true
    }
    fn capabilities(&self) -> Caps {
        Caps { write: true, incremental: true, accounts: true, ..Caps::default() }
    }

    fn discover(&self, account: &Account, cred: &Credentials) -> Result<Account, FetchError> {
        let v = self.get_json(&format!("{}/me?$select=displayName,mail,userPrincipalName", self.base), cred)?;
        let addr = [s(&v, "mail"), s(&v, "userPrincipalName")].into_iter().flatten().find(|a| !a.is_empty()).ok_or_else(bad_data)?.to_string();
        let mut out = account.clone();
        out.display = addr.clone();
        let mut cfg = match &account.config {
            Value::Object(m) => m.clone(),
            _ => serde_json::Map::new(),
        };
        cfg.insert("user".into(), json!(addr));
        cfg.insert("name".into(), json!(s(&v, "displayName").unwrap_or("")));
        out.config = Value::Object(cfg);
        Ok(out)
    }

    fn list_calendars(&self, _account: &Account, cred: &Credentials) -> Result<Vec<RemoteCalendar>, FetchError> {
        let mut url = format!("{}/me/calendars", self.base);
        let mut out = Vec::new();
        for _ in 0..MAX_PAGES {
            let v = self.get_json(&url, cred)?;
            for c in v.get("value").and_then(Value::as_array).into_iter().flatten() {
                let Some(id) = s(c, "id") else { continue };
                let color = s(c, "hexColor").filter(|h| !h.is_empty()).map(str::to_string).or_else(|| s(c, "color").and_then(color_of_enum).map(str::to_string));
                out.push(RemoteCalendar {
                    id: id.to_string(),
                    name: s(c, "name").unwrap_or("").to_string(),
                    color,
                    writable: c.get("canEdit").and_then(Value::as_bool).unwrap_or(false),
                    is_primary: c.get("isDefaultCalendar").and_then(Value::as_bool).unwrap_or(false),
                    change_tag: s(c, "changeKey").map(str::to_string),
                });
            }
            match s(&v, "@odata.nextLink") {
                Some(n) => url = self.own_link(n)?.to_string(),
                None => return Ok(out),
            }
        }
        Err(bad_data())
    }

    fn sync(&self, _account: &Account, calendar_id: &str, state: &SyncState, cred: &Credentials) -> Result<Delta, FetchError> {
        let st: Option<Value> = state.0.as_deref().and_then(|t| serde_json::from_str(t).ok());
        let (from, to) = self.window();
        let st_from = st.as_ref().and_then(|v| v.get("from")?.as_i64());
        let st_to = st.as_ref().and_then(|v| v.get("to")?.as_i64());
        let list_mode = st.as_ref().and_then(|v| s(v, "mode")) == Some("list");
        let mut link = st.as_ref().and_then(|v| s(v, "link")).map(str::to_string);
        if link.is_some() && st_from.is_none_or(|f| from - f > 30 * DAY_MS) {
            link = None; // window moved too far: start again
        }
        let can_write = self.get_json(&format!("{}?$select=canEdit", self.cal_url(calendar_id)), cred)?.get("canEdit").and_then(Value::as_bool).unwrap_or(false);

        let window_q = |f: i64, t: i64| format!("startDateTime={}&endDateTime={}", fmt_z(f), fmt_z(t));
        let mut full = true;
        let mut pulled = None;
        let mut next_state = json!({ "mode": "list", "from": from, "to": to });
        if !list_mode {
            let (stored, first, w) = match &link {
                Some(l) => (true, self.own_link(l)?.to_string(), (st_from.unwrap_or(from), st_to.unwrap_or(to))),
                None => (false, format!("{}/calendarView/delta?{}", self.cal_url(calendar_id), window_q(from, to)), (from, to)),
            };
            if let Some((events, dl)) = self.pull(first, cred, true, stored, !stored)? {
                full = !stored;
                next_state = json!({ "mode": "delta", "link": dl, "from": w.0, "to": w.1 });
                pulled = Some(events);
            }
        }
        let events = match pulled {
            Some(e) => e,
            None => {
                let url = format!("{}/calendarView?{}", self.cal_url(calendar_id), window_q(from, to));
                self.pull(url, cred, false, false, false)?.map(|p| p.0).unwrap_or_default()
            }
        };
        let (mut warnings, mut tz_warned) = (Vec::new(), false);
        let changes = events.iter().filter_map(|e| map_event(e, can_write, &mut warnings, &mut tz_warned)).collect();
        Ok(Delta { changes, next: SyncState(Some(next_state.to_string())), full, warnings })
    }

    fn write(&self, account: &Account, calendar_id: &str, op: &WriteOp, cred: &Credentials) -> Result<Written, FetchError> {
        match op {
            WriteOp::Create { data, .. } => {
                let zone = self.zone.as_deref();
                let mut m = common_fields(data, zone);
                m.insert("body".into(), json!({ "contentType": "text", "content": data.notes }));
                if !data.location.is_empty() {
                    m.insert("location".into(), json!({ "displayName": data.location }));
                }
                if let Some(r) = &data.rrule {
                    let mut rec = recurrence::pattern_from_rrule(r, local_day(zone, data.start))?;
                    if let Some(w) = zone.and_then(super::tz::windows_name) {
                        rec["range"]["recurrenceTimeZone"] = json!(w);
                    }
                    m.insert("recurrence".into(), rec);
                }
                if account.config.get("teams").and_then(Value::as_bool) == Some(true) && self.teams_allowed(calendar_id, cred)? {
                    m.insert("isOnlineMeeting".into(), json!(true));
                    m.insert("onlineMeetingProvider".into(), json!("teamsForBusiness"));
                }
                let url = format!("{}/events", self.cal_url(calendar_id));
                let v = json_of(&ok(self.send("POST", &url, cred, &[], Some(&Value::Object(m)))?)?)?;
                Ok(Written { external_id: s(&v, "id").ok_or_else(bad_data)?.to_string(), etag: s(&v, "@odata.etag").map(str::to_string), sync: SyncStatus::Synced })
            }
            WriteOp::Update { id, etag, data, .. } => {
                let mut m = common_fields(data, self.zone.as_deref());
                let raw: Option<Value> = data.raw.as_deref().and_then(|r| serde_json::from_str(r).ok());
                let raw_s = |k: &str| raw.as_ref().and_then(|r| s(r, k)).map(str::to_string);
                if raw_s("notes").map(|n| n.trim() != data.notes).unwrap_or(true) {
                    m.insert("body".into(), json!({ "contentType": "text", "content": data.notes }));
                }
                if raw_s("location").map(|l| l != data.location).unwrap_or(true) {
                    m.insert("location".into(), json!({ "displayName": data.location }));
                }
                let mut h = Vec::new();
                if let Some(e) = etag {
                    h.push(("If-Match", e.as_str()));
                }
                let url = format!("{}/me/events/{}", self.base, enc(id));
                let v = json_of(&ok(self.send("PATCH", &url, cred, &h, Some(&Value::Object(m)))?)?).unwrap_or(Value::Null);
                Ok(Written { external_id: id.clone(), etag: s(&v, "@odata.etag").map(str::to_string), sync: SyncStatus::Synced })
            }
            WriteOp::Delete { id, etag, .. } => {
                let mut h = Vec::new();
                if let Some(e) = etag {
                    h.push(("If-Match", e.as_str()));
                }
                let url = format!("{}/me/events/{}", self.base, enc(id));
                let r = self.send("DELETE", &url, cred, &h, None)?;
                if !matches!(r.status, 404 | 410) {
                    ok(r)?;
                }
                Ok(Written { external_id: id.clone(), etag: None, sync: SyncStatus::Synced })
            }
        }
    }
}

impl GraphProvider {
    /// Whether the calendar allows Teams meetings (calendar.md: `allowedOnlineMeetingProviders`).
    /// Any failure other than an expired sign-in just means "no": the event is created anyway.
    fn teams_allowed(&self, calendar_id: &str, cred: &Credentials) -> Result<bool, FetchError> {
        match self.get_json(&self.cal_url(calendar_id), cred) {
            Ok(v) => Ok(v.get("allowedOnlineMeetingProviders").and_then(Value::as_array).is_some_and(|a| a.iter().any(|p| p.as_str() == Some("teamsForBusiness")))),
            Err(e) if e.kind == FetchErrorKind::AuthExpired => Err(e),
            Err(_) => Ok(false),
        }
    }
}

