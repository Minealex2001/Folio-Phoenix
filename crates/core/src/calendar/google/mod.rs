//! Google Calendar through its API v3 (`"google"`).
//! **Sin probar con una cuenta real**: written from the official docs (read 2026-12-26) and tested against an in-memory
//! HTTP client only.
//!
//! The app signs in (OAuth) and passes a fresh access token as [`Credentials::password`]; every request sends it as
//! `Authorization: Bearer`. Reference: <https://developers.google.com/workspace/calendar/api/v3/reference>.
//!
//! ## Occurrences, not series
//!
//! As with Microsoft (`graph`): `singleEvents=true` makes Google hand out each occurrence as an event of its own
//! (`recurringEventId` names its series), so an [`WriteOp::Update`] changes that one. **Creating** an item with an
//! `rrule` makes a series.
//!
//! ## Sync
//!
//! <https://developers.google.com/workspace/calendar/api/guides/sync>. The first round lists from 180 days before now to
//! 365 days after and keeps `nextSyncToken`; the next ones send only the token (with it, `timeMin` and `timeMax` are not
//! allowed). When something of a series changed, or something was deleted, the round is done again whole: a deleted event
//! is «only guaranteed to have the `id` field», which does not say which occurrences go with it. HTTP 410 gives
//! [`FetchErrorKind::SyncTokenInvalid`]. State: `{"token":"…","from":ms}`; when the window has moved 30 days, a whole
//! round starts.
//!
//! ## Editable
//!
//! With `accessRole` `writer` or `owner` on the calendar, the events of its own (`organizer.self`, or
//! `guestsCanModify`), not `locked`, and only the kinds a person writes. Where someone works that day
//! (`workingLocation`) is not shown: it is not an event.
//!
//! ## Item `raw` (JSON text)
//!
//! `{"notes":…,"location":…,"alarms":[…]}` as they were read. An update sends each one only when it changed, so the
//! formatting of a description written in Google, or its default reminders, survive.
//!
//! ## Meet
//!
//! When `account.config["teams"] == true` (the same box as Microsoft's), a `Create` asks for a Meet link if the calendar
//! allows it.

#[cfg(test)]
mod tests;

use folio_i18n::tr;
use std::sync::Arc;

use serde_json::{Value, json};

use super::date::{iso, parse_iso};
use super::model::{ExternalItem, ItemData, ItemKind, Source, SyncStatus, Wall, When, utc_day};
use super::provider::{
    Account, CalendarProvider, Caps, Change, Credentials, Delta, FetchError, FetchErrorKind, Fetched, HttpClient, HttpRequest, HttpResponse, RemoteCalendar, SignIn, SyncState,
    WriteOp, Written,
};
use super::tz;

const BASE: &str = "https://www.googleapis.com/calendar/v3";
const DAY_MS: i64 = 86_400_000;
const MAX_PAGES: usize = 1000;
/// «The maximum number of override reminders is 5», of up to four weeks before.
const MAX_ALARMS: usize = 5;
const MAX_ALARM_MIN: u32 = 40_320;

pub struct GoogleProvider {
    http: Arc<dyn HttpClient>,
    base: String,
    now_ms: Arc<dyn Fn() -> i64 + Send + Sync>,
    /// The zone events are written in, so that a series keeps its hour when the clocks change. `None`: UTC.
    zone: Option<String>,
}

/// A whole round of `events.list`.
struct Pulled {
    events: Vec<Value>,
    token: Option<String>,
    writable: bool,
    /// The calendar's own reminders (`defaultReminders`), in minutes.
    alarms: Vec<u32>,
}

fn system_now() -> i64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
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
    FetchError::new(FetchErrorKind::BadData, tr!("cal-provider-google-bad-data"))
}

/// Google's `reason` (`rateLimitExceeded`…), if any; never the message.
fn reason(resp: &HttpResponse) -> Option<String> {
    let v: Value = serde_json::from_slice(&resp.body).ok()?;
    v.pointer("/error/errors/0/reason").or_else(|| v.pointer("/error/status")).and_then(Value::as_str).map(str::to_string)
}

/// <https://developers.google.com/workspace/calendar/api/guides/errors>
fn map_status(resp: &HttpResponse) -> FetchError {
    use FetchErrorKind as K;
    let why = reason(resp);
    let slow = matches!(why.as_deref(), Some("rateLimitExceeded" | "userRateLimitExceeded" | "quotaExceeded"));
    match resp.status {
        401 => FetchError::new(K::AuthExpired, tr!("cal-provider-google-expired")),
        s if slow || matches!(s, 429 | 503) => {
            FetchError::new(K::Throttled { retry_after_s: resp.header("Retry-After").and_then(|v| v.trim().parse::<u64>().ok()) }, tr!("cal-provider-google-throttled"))
        }
        403 => FetchError::new(K::Auth, tr!("cal-provider-google-denied")),
        404 | 410 => FetchError::new(K::NotFound, tr!("cal-provider-google-not-found")),
        412 => FetchError::new(K::Conflict, tr!("cal-provider-google-changed")),
        s => FetchError::new(K::Other, tr!("cal-provider-google-status", status = s.to_string(), code = why.unwrap_or_else(|| tr!("cal-provider-graph-no-code")))),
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

fn yes(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
}

/// RFC 3339 (`2026-06-15T10:00:00+02:00`, `…Z`) to Unix ms.
fn parse_dt(t: &str) -> Option<i64> {
    let t = t.trim();
    let day = parse_iso(t.get(..10)?)?;
    let hm = t.get(11..)?;
    let n = |a: usize, b: usize| hm.get(a..b)?.parse::<i64>().ok();
    let (h, m, sec) = (n(0, 2)?, n(3, 5)?, n(6, 8).unwrap_or(0));
    let zone = hm.find(['Z', 'z', '+', '-']).map(|i| &hm[i..]).unwrap_or("Z");
    let off = match zone.as_bytes().first()? {
        b'Z' | b'z' => 0,
        sign => {
            let v = zone.get(1..3)?.parse::<i64>().ok()? * 60 + zone.get(4..6).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
            if *sign == b'-' { -v } else { v }
        }
    };
    Some(day * DAY_MS + ((h * 60 + m - off) * 60 + sec) * 1000)
}

fn fmt_wall(w: Wall) -> String {
    format!("{}T{:02}:{:02}:00", iso(w.day), w.min / 60, w.min % 60)
}

fn fmt_z(ms: i64) -> String {
    format!("{}Z", fmt_wall(Wall::from_ms(ms)))
}

/// A description as text: Google keeps the ones written in its web as HTML.
fn plain(text: &str) -> String {
    let low = text.to_ascii_lowercase();
    if !["<br", "</", "<p>", "&nbsp;"].iter().any(|k| low.contains(k)) {
        return text.trim().to_string();
    }
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let Some(end) = rest[i..].find('>') else {
            out.push_str(&rest[i..]);
            rest = "";
            break;
        };
        let tag = rest[i + 1..i + end].to_ascii_lowercase();
        let name = tag.trim_start_matches('/').split([' ', '/']).next().unwrap_or("");
        match (name, tag.starts_with('/')) {
            ("br", _) | ("p" | "div" | "li" | "ul" | "ol", true) => out.push('\n'),
            ("li", false) => out.push_str("- "),
            _ => {}
        }
        rest = &rest[i + end + 1..];
    }
    out.push_str(rest);
    let out = out.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&");
    out.trim().to_string()
}

/// Minutes of the reminders that Folio can give (Google may also send an e-mail: that one stays Google's).
fn minutes(list: Option<&Value>) -> Vec<u32> {
    let mut v: Vec<u32> =
        list.and_then(Value::as_array).into_iter().flatten().filter(|r| s(r, "method") != Some("email")).filter_map(|r| r.get("minutes")?.as_u64()).map(|m| m as u32).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// One event of Google; `None` for what is not one.
fn map_event(ev: &Value, p: &Pulled) -> Option<Change> {
    let id = s(ev, "id")?.to_string();
    if s(ev, "status") == Some("cancelled") {
        return Some(Change::Remove { external_id: id });
    }
    let kind = s(ev, "eventType").unwrap_or("default");
    if kind == "workingLocation" {
        return None;
    }
    let point = |k: &str| -> Option<When> {
        let o = ev.get(k)?;
        s(o, "date").and_then(parse_iso).map(When::Date).or_else(|| s(o, "dateTime").and_then(parse_dt).map(When::Instant))
    };
    let start = point("start")?;
    let end = point("end").filter(|e| e.is_date() == start.is_date());
    let notes_raw = s(ev, "description").unwrap_or("");
    let location = s(ev, "location").unwrap_or("");
    let video = ev.pointer("/conferenceData/entryPoints").and_then(Value::as_array).into_iter().flatten().find(|e| s(e, "entryPointType") == Some("video")).and_then(|e| s(e, "uri"));
    let url = [s(ev, "hangoutLink"), video, s(ev, "htmlLink")].into_iter().flatten().find(|u| !u.is_empty()).map(str::to_string);
    let reminders = ev.get("reminders");
    let alarms = if reminders.is_some_and(|r| yes(r, "useDefault")) {
        // Google gives no reminder of its own to a whole day («defaultReminders» are for events with an hour).
        if start.is_date() { Vec::new() } else { p.alarms.clone() }
    } else {
        minutes(reminders.and_then(|r| r.get("overrides")))
    };
    let mut attendees: Vec<String> = Vec::new();
    for a in ev.get("attendees").and_then(Value::as_array).into_iter().flatten().filter(|a| !yes(a, "resource")) {
        let name = s(a, "displayName").map(str::trim).filter(|n| !n.is_empty()).or_else(|| s(a, "email")).unwrap_or("").to_string();
        if !name.is_empty() && !attendees.contains(&name) {
            attendees.push(name);
        }
    }
    let ours = ev.get("organizer").is_none_or(|o| yes(o, "self")) || yes(ev, "guestsCanModify");
    let editable = p.writable && ours && !yes(ev, "locked") && matches!(kind, "default" | "focusTime" | "outOfOffice");
    let raw = json!({ "notes": notes_raw, "location": location, "alarms": alarms });
    let item = ExternalItem {
        external_id: id,
        kind: ItemKind::Event,
        data: ItemData {
            title: s(ev, "summary").unwrap_or("").to_string(),
            notes: plain(notes_raw),
            location: location.to_string(),
            start,
            end,
            rrule: None,
            exdates: Vec::new(),
            url,
            alarms,
            attendees,
            raw: Some(raw.to_string()),
        },
        editable,
        sync: SyncStatus::Synced,
    };
    Some(Change::Upsert { item, etag: s(ev, "etag").map(str::to_string) })
}

fn ms_of(w: When) -> i64 {
    match w {
        When::Date(d) => d * DAY_MS,
        When::Floating(w) => w.to_ms(),
        When::Instant(ms) => ms,
    }
}

/// A moment for Google. The other form goes as `null`: an event may stop being of the whole day.
fn moment(w: When, zone: Option<&str>) -> Value {
    match (w, zone) {
        (When::Date(d), _) => json!({ "date": iso(d), "dateTime": null, "timeZone": null }),
        (When::Instant(ms), Some(z)) => json!({ "date": null, "dateTime": fmt_wall(tz::wall_in(z, ms)), "timeZone": z }),
        (When::Floating(w), Some(z)) => json!({ "date": null, "dateTime": fmt_wall(w), "timeZone": z }),
        _ => json!({ "date": null, "dateTime": fmt_z(ms_of(w)), "timeZone": "UTC" }),
    }
}

/// The rule as Google wants it: in an event with an hour, `UNTIL` is a moment in UTC (RFC 5545 §3.3.10) and Folio writes the day.
fn rule_line(rule: &str, all_day: bool, zone: Option<&str>) -> String {
    let parts = rule.split(';').map(|p| match p.trim().strip_prefix("UNTIL=") {
        Some(d) if !all_day && d.len() == 8 => {
            let last = parse_iso(&format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..])).map(|day| Wall::new(day, 1439));
            match last {
                Some(w) => {
                    let off = zone.and_then(|z| tz::builtin_offset(z, w)).unwrap_or(0);
                    format!("UNTIL={}", super::ics::stamp(w.to_ms() - i64::from(off) * 1000))
                }
                None => p.trim().to_string(),
            }
        }
        _ => p.trim().to_string(),
    });
    format!("RRULE:{}", parts.collect::<Vec<_>>().join(";"))
}

fn reminders(alarms: &[u32]) -> Value {
    let list: Vec<Value> = alarms.iter().filter(|m| **m <= MAX_ALARM_MIN).take(MAX_ALARMS).map(|m| json!({ "method": "popup", "minutes": m })).collect();
    json!({ "useDefault": false, "overrides": list })
}

impl GoogleProvider {
    pub fn new(http: Arc<dyn HttpClient>) -> Self {
        Self { http, base: BASE.to_string(), now_ms: Arc::new(system_now), zone: None }
    }

    /// Another base URL (tests).
    pub fn with_base(mut self, url: impl Into<String>) -> Self {
        self.base = url.into().trim_end_matches('/').to_string();
        self
    }

    /// The zone to write events in (one the built-in table knows; others: UTC).
    pub fn with_local_zone(mut self, zone: Option<String>) -> Self {
        self.zone = zone.filter(|z| tz::known_builtin(z));
        self
    }

    /// A fixed clock, Unix ms (tests).
    pub fn with_clock(mut self, now: Arc<dyn Fn() -> i64 + Send + Sync>) -> Self {
        self.now_ms = now;
        self
    }

    fn send(&self, method: &str, url: &str, cred: &Credentials, extra: &[(&str, &str)], body: Option<&Value>) -> Result<HttpResponse, FetchError> {
        let mut headers = vec![("Authorization".to_string(), format!("Bearer {}", cred.password)), ("Accept".to_string(), "application/json".to_string())];
        headers.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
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

    fn events_url(&self, calendar: &str) -> String {
        format!("{}/calendars/{}/events", self.base, enc(calendar))
    }

    /// Every page of a round: with `token`, only what changed since.
    fn pull(&self, calendar: &str, token: Option<&str>, from: i64, cred: &Credentials) -> Result<Pulled, FetchError> {
        let mut first = format!("{}?singleEvents=true&maxResults=1000&timeZone=UTC", self.events_url(calendar));
        match token {
            Some(t) => first.push_str(&format!("&syncToken={}", enc(t))),
            None => first.push_str(&format!("&timeMin={}&timeMax={}", enc(&fmt_z(from)), enc(&fmt_z(from + (180 + 365) * DAY_MS)))),
        }
        let mut out = Pulled { events: Vec::new(), token: None, writable: false, alarms: Vec::new() };
        let mut url = first.clone();
        for _ in 0..MAX_PAGES {
            let resp = self.send("GET", &url, cred, &[], None)?;
            // «Disallowed restrictions»: a token kept by another version of Folio is as good as a lost one.
            if token.is_some() && matches!(resp.status, 400 | 410) {
                return Err(FetchError::new(FetchErrorKind::SyncTokenInvalid, tr!("cal-provider-google-resync")));
            }
            let v = json_of(&ok(resp)?)?;
            out.writable = matches!(s(&v, "accessRole"), Some("writer" | "owner" | "writerWithoutPrivateAccess"));
            out.alarms = minutes(v.get("defaultReminders"));
            out.events.extend(v.get("items").and_then(Value::as_array).into_iter().flatten().cloned());
            match s(&v, "nextPageToken") {
                Some(p) => url = format!("{first}&pageToken={}", enc(p)),
                None => {
                    out.token = s(&v, "nextSyncToken").map(str::to_string);
                    return Ok(out);
                }
            }
        }
        Err(bad_data())
    }

    /// Whether new events of this calendar can carry a Meet link. Any failure but a session that ended means «no».
    fn meet_allowed(&self, calendar: &str, cred: &Credentials) -> Result<bool, FetchError> {
        match self.get_json(&format!("{}/users/me/calendarList/{}", self.base, enc(calendar)), cred) {
            Ok(v) => Ok(v.pointer("/conferenceProperties/allowedConferenceSolutionTypes").and_then(Value::as_array).is_some_and(|a| a.iter().any(|t| t.as_str() == Some("hangoutsMeet")))),
            Err(e) if e.kind == FetchErrorKind::AuthExpired => Err(e),
            Err(_) => Ok(false),
        }
    }

    fn written(v: &Value) -> Result<Written, FetchError> {
        Ok(Written { external_id: s(v, "id").ok_or_else(bad_data)?.to_string(), etag: s(v, "etag").map(str::to_string), sync: SyncStatus::Synced })
    }
}

/// Google wants an end; without one, half an hour (a whole day, for dates).
fn end_of(d: &ItemData) -> When {
    match (d.start, d.end) {
        (When::Date(a), e) => When::Date(e.map(|e| e.rough_day()).filter(|b| *b > a).unwrap_or(a + 1)),
        (a, Some(e)) if !e.is_date() && ms_of(e) >= ms_of(a) => e,
        (When::Floating(w), _) => When::Floating(w.plus_minutes(30)),
        (a, _) => When::Instant(ms_of(a) + 30 * 60_000),
    }
}

impl CalendarProvider for GoogleProvider {
    fn id(&self) -> &'static str {
        "google"
    }
    fn label(&self) -> &'static str {
        "Google Calendar"
    }
    fn validate(&self, _config: &serde_json::Value) -> Result<(), FetchError> {
        Ok(())
    }
    fn fetch(&self, _source: &Source) -> Result<Fetched, FetchError> {
        Err(FetchError::new(FetchErrorKind::Config, tr!("cal-provider-google-fetch")))
    }
    fn sign_in(&self) -> SignIn {
        SignIn::OAuth { help: folio_i18n::tr_static!("cal-provider-google-help") }
    }
    fn writable(&self) -> bool {
        true
    }
    fn capabilities(&self) -> Caps {
        Caps { write: true, incremental: true, accounts: true, ..Caps::default() }
    }

    /// The account is known by its main calendar, whose id is the address: no other permission is asked for.
    fn discover(&self, account: &Account, cred: &Credentials) -> Result<Account, FetchError> {
        let main = self.list_calendars(account, cred)?.into_iter().find(|c| c.is_primary).ok_or_else(bad_data)?;
        let mut out = account.clone();
        out.display = main.id.clone();
        let mut cfg = account.config.as_object().cloned().unwrap_or_default();
        cfg.insert("user".into(), json!(main.id));
        out.config = Value::Object(cfg);
        Ok(out)
    }

    fn list_calendars(&self, _account: &Account, cred: &Credentials) -> Result<Vec<RemoteCalendar>, FetchError> {
        let first = format!("{}/users/me/calendarList?maxResults=250", self.base);
        let mut url = first.clone();
        let mut out = Vec::new();
        for _ in 0..MAX_PAGES {
            let v = self.get_json(&url, cred)?;
            for c in v.get("items").and_then(Value::as_array).into_iter().flatten().filter(|c| !yes(c, "deleted")) {
                let Some(id) = s(c, "id") else { continue };
                out.push(RemoteCalendar {
                    id: id.to_string(),
                    name: s(c, "summaryOverride").or_else(|| s(c, "summary")).unwrap_or(id).to_string(),
                    color: s(c, "backgroundColor").map(str::to_string),
                    writable: matches!(s(c, "accessRole"), Some("writer" | "owner" | "writerWithoutPrivateAccess")),
                    is_primary: yes(c, "primary"),
                    change_tag: s(c, "etag").map(str::to_string),
                });
            }
            match s(&v, "nextPageToken") {
                Some(p) => url = format!("{first}&pageToken={}", enc(p)),
                None => return Ok(out),
            }
        }
        Err(bad_data())
    }

    fn sync(&self, _account: &Account, calendar_id: &str, state: &SyncState, cred: &Credentials) -> Result<Delta, FetchError> {
        let st: Option<Value> = state.0.as_deref().and_then(|t| serde_json::from_str(t).ok());
        let from = utc_day((self.now_ms)() - 180 * DAY_MS) * DAY_MS;
        let kept = st.as_ref().and_then(|v| v.get("from")?.as_i64());
        let token = st.as_ref().and_then(|v| s(v, "token")).filter(|_| kept.is_some_and(|f| from - f <= 30 * DAY_MS));
        if let Some(t) = token {
            let p = self.pull(calendar_id, Some(t), from, cred)?;
            if !p.events.iter().any(|e| s(e, "status") == Some("cancelled") || e.get("recurringEventId").is_some()) {
                let next = json!({ "token": p.token.as_deref().unwrap_or(t), "from": kept });
                return Ok(Delta { changes: p.events.iter().filter_map(|e| map_event(e, &p)).collect(), next: SyncState(Some(next.to_string())), full: false, warnings: Vec::new() });
            }
        }
        let p = self.pull(calendar_id, None, from, cred)?;
        let next = p.token.as_ref().map(|t| json!({ "token": t, "from": from }).to_string());
        Ok(Delta { changes: p.events.iter().filter_map(|e| map_event(e, &p)).collect(), next: SyncState(next), full: true, warnings: Vec::new() })
    }

    fn write(&self, account: &Account, calendar_id: &str, op: &WriteOp, cred: &Credentials) -> Result<Written, FetchError> {
        let zone = self.zone.as_deref();
        let events = self.events_url(calendar_id);
        match op {
            WriteOp::Create { id, data } => {
                let mut m = json!({
                    "summary": data.title, "description": data.notes, "location": data.location,
                    "start": moment(data.start, zone), "end": moment(end_of(data), zone), "reminders": reminders(&data.alarms),
                });
                // «You can specify their IDs» (0-9, a-v): a second try of the same creation finds it made.
                let own: String = id.chars().filter(|c| c.is_ascii_hexdigit()).map(|c| c.to_ascii_lowercase()).collect();
                if own.len() >= 32 {
                    m["id"] = json!(own);
                }
                if let Some(r) = &data.rrule {
                    m["recurrence"] = json!([rule_line(r, data.all_day(), zone)]);
                }
                let mut url = events.clone();
                if account.config.get("teams").and_then(Value::as_bool) == Some(true) && !data.all_day() && self.meet_allowed(calendar_id, cred)? {
                    m["conferenceData"] = json!({ "createRequest": { "requestId": id, "conferenceSolutionKey": { "type": "hangoutsMeet" } } });
                    url.push_str("?conferenceDataVersion=1");
                }
                let resp = self.send("POST", &url, cred, &[], Some(&m))?;
                if resp.status == 409 && own.len() >= 32 {
                    return Self::written(&self.get_json(&format!("{events}/{own}"), cred)?);
                }
                Self::written(&json_of(&ok(resp)?)?)
            }
            WriteOp::Update { id, etag, data, .. } => {
                let raw: Value = data.raw.as_deref().and_then(|r| serde_json::from_str(r).ok()).unwrap_or(Value::Null);
                let mut m = json!({ "summary": data.title, "start": moment(data.start, zone), "end": moment(end_of(data), zone) });
                if s(&raw, "notes").is_none_or(|n| plain(n) != data.notes) {
                    m["description"] = json!(data.notes);
                }
                if s(&raw, "location") != Some(data.location.as_str()) {
                    m["location"] = json!(data.location);
                }
                if raw.get("alarms") != Some(&json!(data.alarms)) {
                    m["reminders"] = reminders(&data.alarms);
                }
                let guard: Vec<(&str, &str)> = etag.iter().map(|e| ("If-Match", e.as_str())).collect();
                Self::written(&json_of(&ok(self.send("PATCH", &format!("{events}/{}", enc(id)), cred, &guard, Some(&m))?)?)?)
            }
            WriteOp::Delete { id, etag, .. } => {
                let guard: Vec<(&str, &str)> = etag.iter().map(|e| ("If-Match", e.as_str())).collect();
                let r = self.send("DELETE", &format!("{events}/{}", enc(id)), cred, &guard, None)?;
                if !matches!(r.status, 404 | 410) {
                    ok(r)?;
                }
                Ok(Written { external_id: id.clone(), etag: None, sync: SyncStatus::Synced })
            }
        }
    }
}
