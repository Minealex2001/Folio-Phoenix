//! Graph provider against an in-memory HTTP client and answers modelled on the official examples.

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
    fn log(&self) -> Vec<HttpRequest> {
        self.log.lock().unwrap().clone()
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

fn header<'a>(r: &'a HttpRequest, k: &str) -> Option<&'a str> {
    r.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str())
}

fn body(r: &HttpRequest) -> Value {
    serde_json::from_slice(&r.body).unwrap()
}

fn cred() -> Credentials {
    Credentials::new("ana@contoso.com", "tok-secreto")
}

fn account() -> Account {
    Account { id: "a1".into(), provider: "microsoft".into(), display: String::new(), config: json!({ "keep": 1 }) }
}

fn provider(f: &Arc<Fake>) -> GraphProvider {
    let now = utc_ms(2026, 6, 15, 12, 0);
    GraphProvider::new(f.clone()).with_base("https://g.test/v1.0").with_clock(Arc::new(move || now))
}

const B: &str = "https://g.test/v1.0";

fn timed(id: &str) -> Value {
    json!({
        "@odata.etag": format!("W/\"{id}-e\""), "id": id, "subject": "Reunión", "type": "singleInstance",
        "isAllDay": false, "isOrganizer": true, "isReminderOn": true, "reminderMinutesBeforeStart": 15,
        "body": { "contentType": "text", "content": "  Agenda  \r\n" },
        "location": { "displayName": "Sala 1" },
        "start": { "dateTime": "2026-06-16T10:00:00.0000000", "timeZone": "UTC" },
        "end": { "dateTime": "2026-06-16T10:30:00.0000000", "timeZone": "UTC" },
        "webLink": "https://outlook.office.com/owa/?itemid=x", "onlineMeeting": null,
        "attendees": [
            { "type": "required", "emailAddress": { "name": "Marta Ruiz", "address": "marta@example.com" } },
            { "type": "optional", "emailAddress": { "name": "", "address": "luis@example.com" } },
            { "type": "resource", "emailAddress": { "name": "Sala 1", "address": "sala1@example.com" } }
        ]
    })
}

fn upserts(d: &Delta) -> Vec<(&ExternalItem, &Option<String>)> {
    d.changes.iter().filter_map(|c| if let Change::Upsert { item, etag } = c { Some((item, etag)) } else { None }).collect()
}

#[test]
fn discover_fills_display_and_config() {
    let f = Fake::new(|r| {
        assert!(r.url.starts_with("https://g.test/v1.0/me?$select=displayName,mail,userPrincipalName"));
        resp(200, json!({ "displayName": "Ana", "mail": null, "userPrincipalName": "ana@contoso.com" }))
    });
    let a = provider(&f).discover(&account(), &cred()).unwrap();
    assert_eq!(a.display, "ana@contoso.com");
    assert_eq!(a.config, json!({ "keep": 1, "user": "ana@contoso.com", "name": "Ana" }));
    let caps = provider(&f).capabilities();
    assert!(caps.write && caps.incremental && caps.accounts && !caps.attendees && !caps.tasks);
}

#[test]
fn lists_calendars_with_paging_and_colours() {
    let f = Fake::new(|r| {
        if r.url.ends_with("/me/calendars") {
            resp(200, json!({ "@odata.nextLink": format!("{B}/me/calendars?$skip=2"), "value": [
                { "id": "c1", "name": "Calendar", "color": "auto", "hexColor": "#0078d4", "canEdit": true, "isDefaultCalendar": true, "changeKey": "k1" },
                { "id": "c2", "name": "Cumples", "color": "lightPink", "hexColor": "", "canEdit": false, "isDefaultCalendar": false }
            ]}))
        } else {
            resp(200, json!({ "value": [ { "id": "c3", "name": "Otro", "color": "auto", "hexColor": "" } ] }))
        }
    });
    let l = provider(&f).list_calendars(&account(), &cred()).unwrap();
    assert_eq!(l.len(), 3);
    assert_eq!((l[0].color.as_deref(), l[0].writable, l[0].is_primary, l[0].change_tag.as_deref()), (Some("#0078d4"), true, true, Some("k1")));
    assert_eq!((l[1].color.as_deref(), l[1].writable), (Some("#E98BB5"), false));
    assert_eq!((l[2].color.clone(), l[2].writable), (None, false));
}

fn delta_handler(r: &HttpRequest) -> HttpResponse {
    if r.url.contains("$select=canEdit") {
        return resp(200, json!({ "canEdit": true }));
    }
    if r.url.contains("calendarView/delta") && r.url.contains("startDateTime") {
        let mut allday = json!({ "id": "ev2", "subject": "Festivo", "type": "singleInstance", "isAllDay": true, "isOrganizer": true, "isReminderOn": false,
            "body": { "contentType": "text", "content": "" }, "location": { "displayName": "" },
            "start": { "dateTime": "2026-06-20T00:00:00.0000000", "timeZone": "UTC" }, "end": { "dateTime": "2026-06-22T00:00:00.0000000", "timeZone": "UTC" } });
        allday["@odata.etag"] = json!("W/\"e2\"");
        return resp(200, json!({ "@odata.nextLink": format!("{B}/me/calendars/c1/calendarView/delta?$skiptoken=abc"), "value": [timed("ev1"), allday] }));
    }
    if r.url.contains("$skiptoken=abc") {
        let mut teams = timed("ev3");
        teams["onlineMeeting"] = json!({ "joinUrl": "https://teams.microsoft.com/l/meetup-join/x" });
        let mut guest = timed("ev4");
        guest["isOrganizer"] = json!(false);
        guest["isReminderOn"] = json!(false);
        let master = json!({ "id": "m1", "type": "seriesMaster", "subject": "Serie" });
        return resp(200, json!({ "@odata.deltaLink": format!("{B}/me/calendars/c1/calendarView/delta?$deltatoken=t1"), "value": [teams, guest, master] }));
    }
    if r.url.contains("$deltatoken=t1") {
        return resp(200, json!({ "@odata.deltaLink": format!("{B}/me/calendars/c1/calendarView/delta?$deltatoken=t2"),
            "value": [ { "id": "ev1", "@removed": { "reason": "deleted" } }, timed("ev5") ] }));
    }
    resp(500, json!({}))
}

#[test]
fn full_delta_round_then_incremental_round() {
    let f = Fake::new(delta_handler);
    let p = provider(&f);
    let d = p.sync(&account(), "c1", &SyncState(None), &cred()).unwrap();
    assert!(d.full);
    let log = f.log();
    let first = &log[1];
    assert!(first.url.starts_with(&format!("{B}/me/calendars/c1/calendarView/delta?startDateTime=2025-12-17T00:00:00Z&endDateTime=2027-06-15T12:00:00Z")), "{}", first.url);
    let prefers: Vec<_> = first.headers.iter().filter(|(k, _)| k == "Prefer").map(|(_, v)| v.as_str()).collect();
    assert_eq!(prefers, ["outlook.timezone=\"UTC\"", "outlook.body-content-type=\"text\"", "odata.maxpagesize=100"]);
    assert_eq!(header(first, "Authorization"), Some("Bearer tok-secreto"));
    assert_eq!(header(first, "Accept"), Some("application/json"));

    let u = upserts(&d);
    assert_eq!(u.len(), 4, "series master skipped");
    let (t, etag) = u[0];
    assert_eq!(etag.as_deref(), Some("W/\"ev1-e\""));
    assert_eq!(t.external_id, "ev1");
    assert!(t.editable && t.sync == SyncStatus::Synced);
    assert_eq!(t.data.title, "Reunión");
    assert_eq!(t.data.notes, "Agenda");
    assert_eq!(t.data.location, "Sala 1");
    assert_eq!(t.data.attendees, vec!["Marta Ruiz".to_string(), "luis@example.com".to_string()], "rooms left out");
    assert_eq!(t.data.start, When::Instant(utc_ms(2026, 6, 16, 10, 0)));
    assert_eq!(t.data.end, Some(When::Instant(utc_ms(2026, 6, 16, 10, 30))));
    assert_eq!(t.data.alarms, vec![15]);
    assert_eq!(t.data.url.as_deref(), Some("https://outlook.office.com/owa/?itemid=x"));
    let raw: Value = serde_json::from_str(t.data.raw.as_ref().unwrap()).unwrap();
    assert_eq!(raw["notes"], "  Agenda  \r\n");
    assert_eq!(raw["type"], "singleInstance");
    let a = u[1].0;
    let day = |y, m, dd| crate::calendar::date::days_from_civil(y, m, dd);
    assert_eq!((a.data.start, a.data.end), (When::Date(day(2026, 6, 20)), Some(When::Date(day(2026, 6, 22)))));
    assert!(a.data.alarms.is_empty());
    assert_eq!(u[2].0.data.url.as_deref(), Some("https://teams.microsoft.com/l/meetup-join/x"));
    assert!(!u[3].0.editable, "attendee, not organizer");

    let st: Value = serde_json::from_str(d.next.0.as_ref().unwrap()).unwrap();
    assert_eq!(st["mode"], "delta");
    assert!(st["link"].as_str().unwrap().contains("$deltatoken=t1"));

    let d2 = p.sync(&account(), "c1", &d.next, &cred()).unwrap();
    assert!(!d2.full);
    assert!(f.log().last().unwrap().url.contains("$deltatoken=t1"));
    assert_eq!(d2.changes[0], Change::Remove { external_id: "ev1".into() });
    assert_eq!(upserts(&d2).len(), 1);
    let st2: Value = serde_json::from_str(d2.next.0.as_ref().unwrap()).unwrap();
    assert!(st2["link"].as_str().unwrap().contains("t2"));
    assert_eq!(st2["from"], st["from"], "incremental keeps the stored window");
}

#[test]
fn read_only_calendar_is_not_editable() {
    let f = Fake::new(|r| {
        if r.url.contains("$select=canEdit") {
            return resp(200, json!({ "canEdit": false }));
        }
        resp(200, json!({ "@odata.deltaLink": format!("{B}/d?t=1"), "value": [timed("e")] }))
    });
    let d = provider(&f).sync(&account(), "c1", &SyncState(None), &cred()).unwrap();
    assert!(!upserts(&d)[0].0.editable);
}

#[test]
fn delta_not_supported_falls_back_to_listing_and_remembers() {
    let f = Fake::new(|r| {
        if r.url.contains("$select=canEdit") {
            resp(200, json!({ "canEdit": true }))
        } else if r.url.contains("/delta") {
            resp(400, json!({ "error": { "code": "BadRequest" } }))
        } else if r.url.contains("$skip=1") {
            resp(200, json!({ "value": [timed("b")] }))
        } else {
            resp(200, json!({ "@odata.nextLink": format!("{B}/me/calendars/c1/calendarView?$skip=1"), "value": [timed("a")] }))
        }
    });
    let p = provider(&f);
    let d = p.sync(&account(), "c1", &SyncState(None), &cred()).unwrap();
    assert!(d.full);
    assert_eq!(upserts(&d).len(), 2);
    let st: Value = serde_json::from_str(d.next.0.as_ref().unwrap()).unwrap();
    assert_eq!(st["mode"], "list");
    let n = f.log().len();
    let d2 = p.sync(&account(), "c1", &d.next, &cred()).unwrap();
    assert!(d2.full);
    assert!(f.log()[n..].iter().all(|r| !r.url.contains("/delta")));
}

#[test]
fn moved_window_starts_a_full_round() {
    let f = Fake::new(delta_handler);
    let old_from = utc_ms(2026, 6, 15, 0, 0) - 200 * DAY_MS; // new from is ~20 days later: kept
    let st = |from: i64| SyncState(Some(json!({ "mode": "delta", "link": format!("{B}/me/calendars/c1/calendarView/delta?$deltatoken=t1"), "from": from, "to": 0 }).to_string()));
    let d = provider(&f).sync(&account(), "c1", &st(old_from), &cred()).unwrap();
    assert!(!d.full);
    let old_from = utc_ms(2026, 6, 15, 0, 0) - 250 * DAY_MS; // more than 30 days older
    let d = provider(&f).sync(&account(), "c1", &st(old_from), &cred()).unwrap();
    assert!(d.full);
    assert!(f.log().last().unwrap().url.contains("$skiptoken=abc"));
}

#[test]
fn gone_is_sync_token_invalid() {
    let f = Fake::new(|r| {
        if r.url.contains("$select=canEdit") { resp(200, json!({ "canEdit": true })) } else { resp(410, json!({ "error": { "code": "syncStateNotFound" } })) }
    });
    let st = SyncState(Some(json!({ "mode": "delta", "link": format!("{B}/x?t=1"), "from": utc_ms(2026, 6, 1, 0, 0), "to": 0 }).to_string()));
    assert_eq!(provider(&f).sync(&account(), "c1", &st, &cred()).unwrap_err().kind, FetchErrorKind::SyncTokenInvalid);
}

#[test]
fn foreign_next_link_is_not_followed() {
    let f = Fake::new(|r| {
        if r.url.contains("$select=canEdit") { resp(200, json!({ "canEdit": true })) } else { resp(200, json!({ "@odata.nextLink": "https://evil.test/x", "value": [] })) }
    });
    assert_eq!(provider(&f).sync(&account(), "c1", &SyncState(None), &cred()).unwrap_err().kind, FetchErrorKind::BadData);
    assert!(f.log().iter().all(|r| !r.url.contains("evil")));
}

fn weekly() -> ItemData {
    let mut d = ItemData::new("Semanal", When::Instant(utc_ms(2026, 6, 16, 9, 0)), Some(When::Instant(utc_ms(2026, 6, 16, 10, 0))));
    d.notes = "N".into();
    d.location = "Sala".into();
    d.alarms = vec![10];
    d.rrule = Some("FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,TH;COUNT=6;WKST=SU".into());
    d
}

fn create_op(d: ItemData) -> WriteOp {
    WriteOp::Create { id: "local-uuid".into(), data: d }
}

#[test]
fn create_with_weekly_rule() {
    let f = Fake::new(|_| resp(201, json!({ "id": "AAMk=", "@odata.etag": "W/\"n\"" })));
    let w = provider(&f).write(&account(), "c1", &create_op(weekly()), &cred()).unwrap();
    assert_eq!((w.external_id.as_str(), w.etag.as_deref(), w.sync.clone()), ("AAMk=", Some("W/\"n\""), SyncStatus::Synced));
    let r = &f.log()[0];
    assert_eq!((r.method.as_str(), r.url.as_str()), ("POST", "https://g.test/v1.0/me/calendars/c1/events"));
    assert_eq!(header(r, "Content-Type"), Some("application/json"));
    assert_eq!(
        body(r),
        json!({
            "subject": "Semanal", "isAllDay": false,
            "start": { "dateTime": "2026-06-16T09:00:00", "timeZone": "UTC" },
            "end": { "dateTime": "2026-06-16T10:00:00", "timeZone": "UTC" },
            "isReminderOn": true, "reminderMinutesBeforeStart": 10,
            "body": { "contentType": "text", "content": "N" },
            "location": { "displayName": "Sala" },
            "recurrence": {
                "pattern": { "type": "weekly", "interval": 2, "daysOfWeek": ["tuesday", "thursday"], "firstDayOfWeek": "sunday" },
                "range": { "type": "numbered", "startDate": "2026-06-16", "numberOfOccurrences": 6 }
            }
        })
    );
}

#[test]
fn create_all_day_and_other_recurrences() {
    let f = Fake::new(|_| resp(201, json!({ "id": "x" })));
    let mut d = ItemData::new("Día", When::Date(crate::calendar::date::days_from_civil(2026, 6, 16)), None);
    d.rrule = Some("FREQ=MONTHLY;BYDAY=2TU;UNTIL=20271231".into());
    provider(&f).write(&account(), "c1", &create_op(d), &cred()).unwrap();
    let b = body(&f.log()[0]);
    assert_eq!(b["isAllDay"], true);
    assert_eq!(b["start"]["dateTime"], "2026-06-16T00:00:00");
    assert_eq!(b["end"]["dateTime"], "2026-06-17T00:00:00");
    assert_eq!(b["isReminderOn"], false);
    assert_eq!(b["recurrence"]["pattern"], json!({ "type": "relativeMonthly", "interval": 1, "daysOfWeek": ["tuesday"], "index": "second" }));
    assert_eq!(b["recurrence"]["range"], json!({ "type": "endDate", "startDate": "2026-06-16", "endDate": "2027-12-31" }));
    let p = |r: &str| recurrence::pattern_from_rrule(r, crate::calendar::date::days_from_civil(2026, 6, 16)).unwrap();
    assert_eq!(p("FREQ=DAILY;INTERVAL=3")["pattern"], json!({ "type": "daily", "interval": 3 }));
    assert_eq!(p("FREQ=MONTHLY")["pattern"]["dayOfMonth"], 16);
    assert_eq!(p("FREQ=YEARLY")["pattern"], json!({ "type": "absoluteYearly", "interval": 1, "dayOfMonth": 16, "month": 6 }));
    assert_eq!(p("FREQ=YEARLY;BYMONTH=11;BYDAY=-1TH")["pattern"], json!({ "type": "relativeYearly", "interval": 1, "daysOfWeek": ["thursday"], "index": "last", "month": 11 }));
    assert_eq!(p("FREQ=WEEKLY")["pattern"]["daysOfWeek"], json!(["tuesday"]));
}

#[test]
fn unsupported_rules_are_config_errors() {
    let f = Fake::new(|_| resp(201, json!({ "id": "x" })));
    for r in ["FREQ=DAILY;BYHOUR=9", "FREQ=MONTHLY;BYMONTHDAY=1,15", "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1", "FREQ=MONTHLY;BYMONTHDAY=-1", "FREQ=MONTHLY;BYDAY=MO", "FREQ=HOURLY"] {
        let mut d = weekly();
        d.rrule = Some(r.into());
        let e = provider(&f).write(&account(), "c1", &create_op(d), &cred()).unwrap_err();
        assert_eq!(e.kind, FetchErrorKind::Config, "{r}");
        assert_eq!(e.message, "Outlook no admite esta forma de repetir el evento");
    }
    assert!(f.log().is_empty());
}

#[test]
fn teams_meeting_only_when_enabled_and_allowed() {
    let allowed = Fake::new(|r| {
        if r.method == "GET" { resp(200, json!({ "allowedOnlineMeetingProviders": ["skypeForBusiness", "teamsForBusiness"] })) } else { resp(201, json!({ "id": "x" })) }
    });
    let mut on = account();
    on.config = json!({ "teams": true });
    provider(&allowed).write(&on, "c1", &create_op(weekly()), &cred()).unwrap();
    let b = body(allowed.log().last().unwrap());
    assert_eq!((b["isOnlineMeeting"].clone(), b["onlineMeetingProvider"].clone()), (json!(true), json!("teamsForBusiness")));

    // Off by default: no extra request, no fields.
    provider(&allowed).write(&account(), "c1", &create_op(weekly()), &cred()).unwrap();
    let log = allowed.log();
    assert_eq!(log.last().unwrap().method, "POST");
    assert!(body(log.last().unwrap()).get("isOnlineMeeting").is_none());

    // Calendar without Teams (personal Outlook.com): created anyway, no meeting.
    let none = Fake::new(|r| {
        if r.method == "GET" { resp(200, json!({ "allowedOnlineMeetingProviders": ["skypeForConsumer"] })) } else { resp(201, json!({ "id": "x" })) }
    });
    provider(&none).write(&on, "c1", &create_op(weekly()), &cred()).unwrap();
    assert!(body(none.log().last().unwrap()).get("isOnlineMeeting").is_none());
}

fn update_op(mut d: ItemData, etag: Option<&str>) -> WriteOp {
    d.rrule = None;
    WriteOp::Update { id: "ev/1=".into(), etag: etag.map(str::to_string), data: d, scope: Scope::All }
}

#[test]
fn update_sends_if_match_and_skips_untouched_body_and_location() {
    let f = Fake::new(|_| resp(200, json!({ "id": "ev/1=", "@odata.etag": "W/\"new\"" })));
    let mut d = ItemData::new("Nuevo título", When::Instant(utc_ms(2026, 6, 16, 11, 0)), Some(When::Instant(utc_ms(2026, 6, 16, 12, 0))));
    d.notes = "Agenda".into();
    d.location = "Sala 1".into();
    d.raw = Some(json!({ "notes": "  Agenda  \r\n", "location": "Sala 1", "type": "singleInstance", "seriesMasterId": null }).to_string());
    let w = provider(&f).write(&account(), "c1", &update_op(d.clone(), Some("W/\"old\"")), &cred()).unwrap();
    assert_eq!(w.etag.as_deref(), Some("W/\"new\""));
    let r = &f.log()[0];
    assert_eq!((r.method.as_str(), r.url.as_str()), ("PATCH", "https://g.test/v1.0/me/events/ev%2F1%3D"));
    assert_eq!(header(r, "If-Match"), Some("W/\"old\""));
    let b = body(r);
    assert_eq!(b["subject"], "Nuevo título");
    assert!(b.get("body").is_none() && b.get("location").is_none());

    d.notes = "Otra".into();
    d.location = String::new();
    provider(&f).write(&account(), "c1", &update_op(d.clone(), None), &cred()).unwrap();
    let r = &f.log()[1];
    assert!(header(r, "If-Match").is_none());
    let b = body(r);
    assert_eq!(b["body"], json!({ "contentType": "text", "content": "Otra" }));
    assert_eq!(b["location"], json!({ "displayName": "" }));

    d.raw = None;
    d.notes = "Agenda".into();
    provider(&f).write(&account(), "c1", &update_op(d, None), &cred()).unwrap();
    let b = body(&f.log()[2]);
    assert!(b.get("body").is_some() && b.get("location").is_some());
}

#[test]
fn delete_and_error_mapping() {
    let del = |status: u16, extra: Vec<(String, String)>| {
        let f = Fake::new(move |_| HttpResponse { status, headers: extra.clone(), body: br#"{"error":{"code":"ErrorX","message":"secreto privado"}}"#.to_vec() });
        let op = WriteOp::Delete { id: "e1".into(), etag: Some("W/\"1\"".into()), scope: Scope::All };
        let r = provider(&f).write(&account(), "c1", &op, &cred());
        (r, f)
    };
    let (r, f) = del(204, vec![]);
    assert!(r.is_ok());
    assert_eq!(header(&f.log()[0], "If-Match"), Some("W/\"1\""));
    assert!(del(404, vec![]).0.is_ok());
    assert!(del(410, vec![]).0.is_ok());
    assert_eq!(del(412, vec![]).0.unwrap_err().kind, FetchErrorKind::Conflict);
    assert_eq!(del(401, vec![]).0.unwrap_err().kind, FetchErrorKind::AuthExpired);
    assert_eq!(del(403, vec![]).0.unwrap_err().kind, FetchErrorKind::Auth);
    assert_eq!(del(429, vec![("Retry-After".into(), "17".into())]).0.unwrap_err().kind, FetchErrorKind::Throttled { retry_after_s: Some(17) });
    assert_eq!(del(503, vec![]).0.unwrap_err().kind, FetchErrorKind::Throttled { retry_after_s: None });
    let e = del(500, vec![]).0.unwrap_err();
    assert_eq!(e.kind, FetchErrorKind::Other);
    assert!(e.message.contains("500") && e.message.contains("ErrorX") && !e.message.contains("secreto"));
}

#[test]
fn get_404_is_not_found_and_secret_never_printed() {
    let f = Fake::new(|_| resp(404, json!({})));
    assert_eq!(provider(&f).list_calendars(&account(), &cred()).unwrap_err().kind, FetchErrorKind::NotFound);
    let r = &f.log()[0];
    assert!(header(r, "authorization").unwrap().starts_with("Bearer "));
    assert!(!format!("{r:?}").contains("tok-secreto"));
    assert!(!format!("{:?}", cred()).contains("tok-secreto"));
}

#[test]
fn create_in_the_local_zone_keeps_the_local_hour() {
    let f = Fake::new(|_| resp(201, json!({ "id": "AAMk=" })));
    let p = provider(&f).with_local_zone(Some("Europe/Madrid".into()));
    // 23:30 UTC on Monday is 01:30 on Tuesday in Madrid (summer, +2): the series starts on Tuesday.
    let mut d = weekly();
    d.start = When::Instant(utc_ms(2026, 6, 15, 23, 30));
    d.end = Some(When::Instant(utc_ms(2026, 6, 16, 0, 30)));
    p.write(&account(), "c1", &create_op(d), &cred()).unwrap();
    let b = body(&f.log()[0]);
    assert_eq!(b["start"], json!({ "dateTime": "2026-06-16T01:30:00", "timeZone": "Romance Standard Time" }));
    assert_eq!(b["end"], json!({ "dateTime": "2026-06-16T02:30:00", "timeZone": "Romance Standard Time" }));
    assert_eq!(b["recurrence"]["range"]["startDate"], json!("2026-06-16"));
    assert_eq!(b["recurrence"]["range"]["recurrenceTimeZone"], json!("Romance Standard Time"));
    // Winter: +1.
    let f = Fake::new(|_| resp(200, json!({ "id": "AAMk=" })));
    let p = provider(&f).with_local_zone(Some("Europe/Madrid".into()));
    let d = ItemData::new("Invierno", When::Instant(utc_ms(2026, 12, 1, 9, 0)), Some(When::Instant(utc_ms(2026, 12, 1, 10, 0))));
    p.write(&account(), "c1", &create_op(d), &cred()).unwrap();
    assert_eq!(body(&f.log()[0])["start"], json!({ "dateTime": "2026-12-01T10:00:00", "timeZone": "Romance Standard Time" }));
    // A zone the table does not know: UTC, as before.
    let f = Fake::new(|_| resp(201, json!({ "id": "AAMk=" })));
    let p = provider(&f).with_local_zone(Some("Pacific/Fiji".into()));
    p.write(&account(), "c1", &create_op(weekly()), &cred()).unwrap();
    assert_eq!(body(&f.log()[0])["start"]["timeZone"], json!("UTC"));
}
