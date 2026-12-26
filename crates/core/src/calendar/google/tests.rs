//! Google's provider against an in-memory HTTP client and answers modelled on the official reference.

use std::sync::{Arc, Mutex};

use super::*;
use crate::calendar::model::utc_ms;
use crate::calendar::series::Scope;

type Handler = Box<dyn Fn(&HttpRequest) -> HttpResponse + Send + Sync>;

struct Fake {
    handler: Handler,
    log: Mutex<Vec<HttpRequest>>,
}

impl Fake {
    fn new(h: impl Fn(&HttpRequest) -> HttpResponse + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self { handler: Box::new(h), log: Mutex::new(Vec::new()) })
    }
    fn last(&self) -> HttpRequest {
        self.log.lock().unwrap().last().unwrap().clone()
    }
}

impl HttpClient for Fake {
    fn send(&self, req: HttpRequest) -> Result<HttpResponse, FetchError> {
        self.log.lock().unwrap().push(req.clone());
        Ok((self.handler)(&req))
    }
}

fn resp(status: u16, body: Value) -> HttpResponse {
    HttpResponse { status, headers: vec![], body: body.to_string().into_bytes() }
}
fn refused(status: u16, reason: &str) -> HttpResponse {
    resp(status, json!({ "error": { "errors": [{ "domain": "x", "reason": reason }], "code": status } }))
}
fn body(r: &HttpRequest) -> Value {
    serde_json::from_slice(&r.body).unwrap()
}
fn header<'a>(r: &'a HttpRequest, k: &str) -> Option<&'a str> {
    r.headers.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}
fn cred() -> Credentials {
    Credentials::new("ana@example.com", "tok")
}
fn account(config: Value) -> Account {
    Account { id: "a1".into(), provider: "google".into(), display: String::new(), config }
}
fn provider(f: &Arc<Fake>) -> GoogleProvider {
    let now = utc_ms(2026, 6, 15, 12, 0);
    GoogleProvider::new(f.clone()).with_base("https://g.test/v3").with_clock(Arc::new(move || now)).with_local_zone(Some("Europe/Madrid".into()))
}

fn timed(id: &str) -> Value {
    json!({
        "id": id, "etag": format!("\"{id}-1\""), "status": "confirmed", "summary": "Reunión", "description": "Uno<br>dos &amp; <b>tres</b>",
        "location": "Sala 1", "htmlLink": "https://calendar.google.com/x", "hangoutLink": "https://meet.google.com/aaa-bbbb-ccc",
        "start": { "dateTime": "2026-06-16T10:00:00+02:00" }, "end": { "dateTime": "2026-06-16T08:30:00Z" },
        "organizer": { "email": "ana@example.com", "self": true }, "reminders": { "useDefault": true },
        "attendees": [{ "email": "marta@example.com", "displayName": "Marta Ruiz" }, { "email": "luis@example.com" }, { "email": "sala", "resource": true }]
    })
}
fn page(items: Vec<Value>, token: &str) -> Value {
    json!({ "accessRole": "owner", "defaultReminders": [{ "method": "popup", "minutes": 10 }, { "method": "email", "minutes": 60 }], "items": items, "nextSyncToken": token })
}
fn item(d: &Delta, i: usize) -> &ExternalItem {
    match &d.changes[i] {
        Change::Upsert { item, .. } => item,
        c => panic!("{c:?}"),
    }
}

#[test]
fn the_account_is_its_main_calendar() {
    let f = Fake::new(|r| {
        assert_eq!(header(r, "Authorization"), Some("Bearer tok"));
        if r.url.contains("pageToken=p2") {
            return resp(200, json!({ "items": [{ "id": "ana@example.com", "summary": "Ana", "primary": true, "accessRole": "owner", "backgroundColor": "#0088aa" }] }));
        }
        resp(200, json!({ "nextPageToken": "p2", "items": [{ "id": "es#holiday", "summary": "Festivos", "summaryOverride": "Fiestas", "accessRole": "reader" }, { "id": "z", "deleted": true }] }))
    });
    let p = provider(&f);
    let a = p.discover(&account(json!({ "keep": 1 })), &cred()).unwrap();
    assert_eq!((a.display.as_str(), &a.config), ("ana@example.com", &json!({ "keep": 1, "user": "ana@example.com" })));
    let c = p.list_calendars(&a, &cred()).unwrap();
    assert_eq!(c.len(), 2);
    assert_eq!((c[0].name.as_str(), c[0].writable, c[1].writable, c[1].is_primary), ("Fiestas", false, true, true));
}

#[test]
fn a_first_round_brings_the_window_and_the_next_only_what_changed() {
    let f = Fake::new(|r| {
        if r.url.contains("syncToken=T1") {
            assert!(!r.url.contains("timeMin"), "not allowed with a token");
            return resp(200, page(vec![timed("b")], "T2"));
        }
        assert!(r.url.contains("singleEvents=true") && r.url.contains("timeMin=2025-12-17T00%3A00%3A00Z"), "{}", r.url);
        assert!(r.url.contains("/calendars/es%23holiday/events?"));
        let mut guest = timed("g");
        guest["organizer"] = json!({ "email": "otro@example.com" });
        let day = json!({ "id": "d", "summary": "Viaje", "start": { "date": "2026-06-20" }, "end": { "date": "2026-06-23" }, "reminders": { "useDefault": true } });
        let place = json!({ "id": "w", "eventType": "workingLocation", "start": { "date": "2026-06-20" }, "end": { "date": "2026-06-21" } });
        resp(200, page(vec![timed("a"), day, place, guest], "T1"))
    });
    let p = provider(&f);
    let d = p.sync(&account(json!({})), "es#holiday", &SyncState(None), &cred()).unwrap();
    assert!(d.full && d.changes.len() == 3);
    let a = item(&d, 0);
    assert_eq!((a.data.start, a.data.end), (When::Instant(utc_ms(2026, 6, 16, 8, 0)), Some(When::Instant(utc_ms(2026, 6, 16, 8, 30)))));
    assert_eq!((a.data.notes.as_str(), a.data.alarms.as_slice(), a.editable), ("Uno\ndos & tres", &[10][..], true));
    assert_eq!(a.data.url.as_deref(), Some("https://meet.google.com/aaa-bbbb-ccc"));
    assert_eq!(a.data.attendees, ["Marta Ruiz", "luis@example.com"]);
    let day = item(&d, 1);
    assert_eq!((day.data.start, day.data.end), (When::Date(parse_iso("2026-06-20").unwrap()), Some(When::Date(parse_iso("2026-06-23").unwrap()))));
    assert!(day.data.alarms.is_empty() && !item(&d, 2).editable, "an invitation is only seen");

    let d2 = p.sync(&account(json!({})), "es#holiday", &d.next, &cred()).unwrap();
    assert!(!d2.full && d2.changes.len() == 1 && d2.next.0.unwrap().contains("T2"));
}

#[test]
fn a_deletion_or_a_series_is_read_whole_and_a_lost_token_starts_again() {
    let f = Fake::new(|r| {
        if r.url.contains("syncToken=viejo") {
            return refused(410, "fullSyncRequired");
        }
        if r.url.contains("syncToken=") {
            return resp(200, page(vec![json!({ "id": "x", "status": "cancelled" })], "T3"));
        }
        resp(200, page(vec![timed("a")], "T4"))
    });
    let from = utc_ms(2025, 12, 17, 0, 0);
    let st = |t: &str, from: i64| SyncState(Some(json!({ "token": t, "from": from }).to_string()));
    let d = provider(&f).sync(&account(json!({})), "c", &st("T1", from), &cred()).unwrap();
    assert!(d.full && d.changes.len() == 1 && d.next.0.unwrap().contains("T4"));
    let e = provider(&f).sync(&account(json!({})), "c", &st("viejo", from), &cred()).unwrap_err();
    assert_eq!(e.kind, FetchErrorKind::SyncTokenInvalid);
    let far = provider(&f).sync(&account(json!({})), "c", &st("viejo", from - 40 * DAY_MS), &cred()).unwrap();
    assert!(far.full, "the window moved");
}

#[test]
fn creating_keeps_the_hour_of_a_series_and_asks_for_meet() {
    let f = Fake::new(|r| match r.method.as_str() {
        "GET" => resp(200, json!({ "conferenceProperties": { "allowedConferenceSolutionTypes": ["hangoutsMeet"] } })),
        _ => resp(200, json!({ "id": "n1", "etag": "\"1\"" })),
    });
    let mut data = ItemData::new("Semanal", When::Instant(utc_ms(2026, 6, 16, 8, 0)), Some(When::Instant(utc_ms(2026, 6, 16, 9, 0))));
    data.rrule = Some("FREQ=WEEKLY;UNTIL=20261231".into());
    data.alarms = vec![0, 15];
    let id = "0F0e1d2c-3b4a-4968-8776-a5b4c3d2e1f0";
    let w = provider(&f).write(&account(json!({ "teams": true })), "c", &WriteOp::Create { id: id.into(), data }, &cred()).unwrap();
    assert_eq!((w.external_id.as_str(), w.etag.as_deref()), ("n1", Some("\"1\"")));
    let r = f.last();
    assert!(r.url.ends_with("/calendars/c/events?conferenceDataVersion=1"));
    let b = body(&r);
    assert_eq!(b["id"], "0f0e1d2c3b4a49688776a5b4c3d2e1f0");
    assert_eq!(b["start"], json!({ "date": null, "dateTime": "2026-06-16T10:00:00", "timeZone": "Europe/Madrid" }));
    assert_eq!(b["recurrence"], json!(["RRULE:FREQ=WEEKLY;UNTIL=20261231T225900Z"]));
    assert_eq!(b["reminders"]["overrides"].as_array().unwrap().len(), 2);
    assert_eq!(b["conferenceData"]["createRequest"]["conferenceSolutionKey"]["type"], "hangoutsMeet");
}

#[test]
fn a_creation_sent_twice_finds_the_first() {
    let f = Fake::new(|r| if r.method == "POST" { refused(409, "duplicate") } else { resp(200, json!({ "id": "abc", "etag": "\"7\"" })) });
    let data = ItemData::new("x", When::Date(20_000), None);
    let w = provider(&f).write(&account(json!({})), "c", &WriteOp::Create { id: "00000000-0000-4000-8000-000000000000".into(), data }, &cred()).unwrap();
    assert_eq!(w.etag.as_deref(), Some("\"7\""));
}

#[test]
fn an_edit_sends_only_what_changed_and_minds_the_version() {
    let f = Fake::new(|r| match (r.method.as_str(), r.url.contains("viejo")) {
        ("PATCH", true) => refused(412, "conditionNotMet"),
        ("PATCH", _) => resp(200, json!({ "id": "a_20260616T080000Z", "etag": "\"2\"" })),
        ("DELETE", _) => refused(410, "deleted"),
        _ => resp(200, page(vec![timed("a")], "T")),
    });
    let p = provider(&f);
    let d = p.sync(&account(json!({})), "c", &SyncState(None), &cred()).unwrap();
    let mut data = item(&d, 0).data.clone();
    data.title = "Otra".into();
    let up = |id: &str, data: &ItemData| WriteOp::Update { id: id.into(), etag: Some("\"1\"".into()), data: data.clone(), scope: Scope::One };
    p.write(&account(json!({})), "c", &up("a_20260616T080000Z", &data), &cred()).unwrap();
    let r = f.last();
    assert_eq!(header(&r, "If-Match"), Some("\"1\""));
    let b = body(&r);
    assert!(b.get("description").is_none() && b.get("reminders").is_none() && b.get("location").is_none(), "what Google wrote stays: {b}");
    data.alarms = vec![5];
    data.notes = "nuevo".into();
    p.write(&account(json!({})), "c", &up("a", &data), &cred()).unwrap();
    let b = body(&f.last());
    assert_eq!((&b["description"], &b["reminders"]["useDefault"]), (&json!("nuevo"), &json!(false)));
    assert_eq!(p.write(&account(json!({})), "c", &up("viejo", &data), &cred()).unwrap_err().kind, FetchErrorKind::Conflict);
    p.write(&account(json!({})), "c", &WriteOp::Delete { id: "a".into(), etag: None, scope: Scope::One }, &cred()).unwrap();
}

#[test]
fn refusals_are_told_apart() {
    let kind = |status, why: &'static str| {
        let f = Fake::new(move |_| refused(status, why));
        provider(&f).list_calendars(&account(json!({})), &cred()).unwrap_err().kind
    };
    assert_eq!(kind(401, "authError"), FetchErrorKind::AuthExpired);
    assert_eq!(kind(403, "insufficientPermissions"), FetchErrorKind::Auth);
    assert!(matches!(kind(403, "rateLimitExceeded"), FetchErrorKind::Throttled { .. }));
    assert!(matches!(kind(429, "rateLimitExceeded"), FetchErrorKind::Throttled { .. }));
    assert_eq!(kind(404, "notFound"), FetchErrorKind::NotFound);
}

#[test]
fn moments_are_read_with_their_zone() {
    assert_eq!(parse_dt("2026-06-16T10:00:00+02:00"), Some(utc_ms(2026, 6, 16, 8, 0)));
    assert_eq!(parse_dt("2026-06-16T10:00:00-03:30"), Some(utc_ms(2026, 6, 16, 13, 30)));
    assert_eq!(parse_dt("2026-06-16T10:00:00.000Z"), Some(utc_ms(2026, 6, 16, 10, 0)));
    assert_eq!(plain("a < b y nada más"), "a < b y nada más");
}
