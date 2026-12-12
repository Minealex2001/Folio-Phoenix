//! CalDAV against a real server. Ignored by default; runs when `FOLIO_TEST_CALDAV_URL`,
//! `FOLIO_TEST_CALDAV_USER` and `FOLIO_TEST_CALDAV_PASS` are set. It creates a throw-away calendar
//! (MKCALENDAR) in the user's home, works only inside it and deletes it at the end. Never point it
//! at a real account.
//!
//! Also the reference `HttpClient` for the app: ureq 3 with redirects off and every status
//! returned as a response (see `UreqClient`).
//!
//! Running it with Radicale (Linux/macOS; Python 3.9+):
//!
//! ```sh
//! D=$(mktemp -d)
//! python3 -m venv "$D/venv" && "$D/venv/bin/pip" install -q radicale
//! printf 'folio:folio-test-pass\n' > "$D/users"
//! cat > "$D/config" <<EOF
//! [server]
//! hosts = 127.0.0.1:5232
//! [auth]
//! type = htpasswd
//! htpasswd_filename = $D/users
//! htpasswd_encryption = plain
//! [storage]
//! filesystem_folder = $D/collections
//! [rights]
//! type = owner_only
//! EOF
//! "$D/venv/bin/radicale" --config "$D/config" &
//! FOLIO_TEST_CALDAV_URL=http://127.0.0.1:5232 FOLIO_TEST_CALDAV_USER=folio FOLIO_TEST_CALDAV_PASS=folio-test-pass \
//!   cargo test -p folio-core --test caldav_server -- --ignored --nocapture
//! kill %1; rm -rf "$D"
//! ```
//!
//! It could run in CI on the Linux runner the same way (pip from PyPI, a local port, no secrets).

use std::sync::Arc;

use folio_core::calendar::{
    Account, CalDavProvider, CalendarProvider, Change, Credentials, FetchError, FetchErrorKind, HttpClient, HttpRequest, HttpResponse, ItemData, SeriesScope, SyncState,
    When, WriteOp,
};

/// ureq without automatic redirects; 4xx/5xx are responses, not errors.
struct UreqClient {
    agent: ureq::Agent,
}

impl UreqClient {
    fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .timeout_global(Some(std::time::Duration::from_secs(30)))
            .build()
            .into();
        Self { agent }
    }
}

impl HttpClient for UreqClient {
    fn send(&self, req: HttpRequest) -> Result<HttpResponse, FetchError> {
        let mut b = ureq::http::Request::builder().method(req.method.as_str()).uri(req.url.as_str());
        for (k, v) in &req.headers {
            b = b.header(k.as_str(), v.as_str());
        }
        let r = b.body(req.body).map_err(|e| FetchError::new(FetchErrorKind::Config, e.to_string()))?;
        let mut resp = self.agent.run(r).map_err(|e| FetchError::new(FetchErrorKind::Offline, e.to_string()))?;
        let status = resp.status().as_u16();
        let headers = resp.headers().iter().map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string())).collect();
        let body = resp.body_mut().with_config().limit(50 * 1024 * 1024).read_to_vec().map_err(|e| FetchError::new(FetchErrorKind::Offline, e.to_string()))?;
        Ok(HttpResponse { status, headers, body })
    }
}

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

fn basic(user: &str, pass: &str) -> String {
    // Test-only helper for the "second client" requests.
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let input = format!("{user}:{pass}");
    let mut out = String::new();
    for c in input.as_bytes().chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() { T[((n >> (18 - 6 * i)) & 63) as usize] as char } else { '=' });
        }
    }
    format!("Basic {out}")
}

fn raw(http: &UreqClient, auth: &str, method: &str, url: &str, headers: &[(&str, &str)], body: &str) -> HttpResponse {
    let mut h: Vec<(String, String)> = headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    h.push(("Authorization".into(), auth.into()));
    http.send(HttpRequest { method: method.into(), url: url.into(), headers: h, body: body.as_bytes().to_vec() }).unwrap()
}

fn upserts(changes: &[Change]) -> Vec<(String, String, Option<String>)> {
    changes
        .iter()
        .filter_map(|c| match c {
            Change::Upsert { item, etag } => Some((item.external_id.clone(), item.data.title.clone(), etag.clone())),
            _ => None,
        })
        .collect()
}

#[test]
#[ignore = "needs a CalDAV server: FOLIO_TEST_CALDAV_URL/_USER/_PASS"]
fn full_flow_against_a_real_server() {
    let (Some(url), Some(user), Some(pass)) = (env("FOLIO_TEST_CALDAV_URL"), env("FOLIO_TEST_CALDAV_USER"), env("FOLIO_TEST_CALDAV_PASS")) else {
        eprintln!("FOLIO_TEST_CALDAV_URL/_USER/_PASS not set: skipped");
        return;
    };
    let http = Arc::new(UreqClient::new());
    let cred = Credentials::new(user.clone(), pass.clone());
    let auth = basic(&user, &pass);
    let p = CalDavProvider::caldav(http.clone()).with_local_zone(Some("Europe/Madrid".into()));
    let step = |s: &str| eprintln!("ok: {s}");

    // 1. discovery from the server root
    let acc = Account { id: "t".into(), provider: "caldav".into(), display: String::new(), config: serde_json::json!({ "url": url }) };
    let acc = p.discover(&acc, &cred).expect("discovery");
    let home = acc.config["home"].as_str().expect("home set").to_string();
    step(&format!("discovery from the root -> home {home}"));

    // wrong password at sign-in
    let e = p.discover(&acc, &Credentials::new(user.clone(), "wrong")).unwrap_err();
    assert_eq!(e.kind, FetchErrorKind::Auth);
    step("wrong password -> Auth");

    // a throw-away calendar
    let cal_url = format!("{home}folio-test-{}/", uuid::Uuid::new_v4());
    let mk = r#"<?xml version="1.0" encoding="utf-8"?><C:mkcalendar xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav" xmlns:I="http://apple.com/ns/ical/"><D:set><D:prop><D:displayname>Folio prueba</D:displayname><I:calendar-color>#4A7A4CFF</I:calendar-color><C:supported-calendar-component-set><C:comp name="VEVENT"/></C:supported-calendar-component-set></D:prop></D:set></C:mkcalendar>"#;
    let r = raw(&http, &auth, "MKCALENDAR", &cal_url, &[("Content-Type", "application/xml")], mk);
    assert!(r.status == 201, "MKCALENDAR: {} {}", r.status, r.text());

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // 2. list calendars
        let cals = p.list_calendars(&acc, &cred).expect("list");
        let cal = cals.iter().find(|c| c.id == cal_url).unwrap_or_else(|| panic!("{cal_url} not listed in {cals:?}"));
        assert_eq!(cal.name, "Folio prueba");
        assert_eq!(cal.color.as_deref(), Some("#4A7A4CFF"));
        assert!(cal.writable);
        step(&format!("list calendars ({} found, ours with name, colour, writable)", cals.len()));

        // 3. first sync: empty
        let d0 = p.sync(&acc, &cal_url, &SyncState(None), &cred).expect("first sync");
        assert!(d0.full && d0.changes.is_empty(), "{d0:?}");
        assert!(d0.next.0.as_deref().unwrap_or("").contains("token"), "server should offer sync-collection: {:?}", d0.next);
        step("first sync (sync-collection): empty, token stored");

        // 4. create
        let start = When::Instant(folio_core::calendar::model::utc_ms(2026, 12, 21, 9, 0));
        let end = When::Instant(folio_core::calendar::model::utc_ms(2026, 12, 21, 10, 0));
        let mut data = ItemData::new("Prueba de Folio", start, Some(end));
        data.alarms = vec![15];
        data.rrule = Some("FREQ=WEEKLY;COUNT=4".into());
        let id = uuid::Uuid::new_v4().to_string();
        let w = p.write(&acc, &cal_url, &WriteOp::Create { id: id.clone(), data: data.clone() }, &cred).expect("create");
        assert!(w.external_id.ends_with(&format!("{id}.ics")), "{w:?}");
        step(&format!("create -> {} etag {:?}", w.external_id, w.etag));

        // 5. incremental sync sees it
        let d1 = p.sync(&acc, &cal_url, &d0.next, &cred).expect("sync 1");
        assert!(!d1.full);
        let ups = upserts(&d1.changes);
        assert_eq!(ups.len(), 1, "{:?}", d1.changes);
        assert_eq!((ups[0].0.as_str(), ups[0].1.as_str()), (w.external_id.as_str(), "Prueba de Folio"));
        let item = d1.changes.iter().find_map(|c| if let Change::Upsert { item, .. } = c { Some(item.clone()) } else { None }).unwrap();
        assert_eq!((item.data.start, item.data.end, item.data.alarms.clone(), item.data.rrule.clone()), (start, Some(end), vec![15], data.rrule.clone()));
        assert!(item.editable && item.data.raw.is_some());
        let etag1 = ups[0].2.clone();
        step("incremental sync sees the new event (times, alarm, rule read back)");

        // 6. update with the etag
        let mut changed = item.data.clone();
        changed.title = "Prueba de Folio (editada)".into();
        changed.location = "Sala 2".into();
        let w2 = p.write(&acc, &cal_url, &WriteOp::Update { id: item.external_id.clone(), etag: etag1.clone(), data: changed.clone(), scope: SeriesScope::All }, &cred).expect("update");
        step(&format!("update with If-Match -> etag {:?}", w2.etag));
        let d2 = p.sync(&acc, &cal_url, &d1.next, &cred).expect("sync 2");
        let ups = upserts(&d2.changes);
        assert_eq!(ups.len(), 1);
        assert_eq!(ups[0].1, "Prueba de Folio (editada)");
        let etag2 = ups[0].2.clone();
        let item2 = d2.changes.iter().find_map(|c| if let Change::Upsert { item, .. } = c { Some(item.clone()) } else { None }).unwrap();
        assert_eq!(item2.data.location, "Sala 2");

        // 7. a second client changes it first
        let get = raw(&http, &auth, "GET", &format!("{}{}", url.trim_end_matches('/'), item.external_id), &[], "");
        let other = get.text().replace("SUMMARY:Prueba de Folio (editada)", "SUMMARY:Cambiado por otro");
        let r = raw(&http, &auth, "PUT", &format!("{}{}", url.trim_end_matches('/'), item.external_id), &[("Content-Type", "text/calendar"), ("If-Match", etag2.as_deref().unwrap())], &other);
        assert!((200..300).contains(&r.status), "second client PUT: {}", r.status);
        step("a second client updated the event");

        // 8. our update with the old etag: conflict
        let mut mine = item2.data.clone();
        mine.title = "Mi cambio".into();
        let e = p.write(&acc, &cal_url, &WriteOp::Update { id: item.external_id.clone(), etag: etag2.clone(), data: mine, scope: SeriesScope::All }, &cred).unwrap_err();
        assert_eq!(e.kind, FetchErrorKind::Conflict, "{e:?}");
        step("our stale update -> Conflict");
        let d3 = p.sync(&acc, &cal_url, &d2.next, &cred).expect("sync 3");
        let ups = upserts(&d3.changes);
        assert_eq!(ups[0].1, "Cambiado por otro");
        let etag3 = ups[0].2.clone();
        step("sync brings the server's version");

        // 9. delete with a stale etag: conflict; with the current one: gone
        let e = p.write(&acc, &cal_url, &WriteOp::Delete { id: item.external_id.clone(), etag: etag2.clone(), scope: SeriesScope::All }, &cred).unwrap_err();
        assert_eq!(e.kind, FetchErrorKind::Conflict);
        p.write(&acc, &cal_url, &WriteOp::Delete { id: item.external_id.clone(), etag: etag3, scope: SeriesScope::All }, &cred).expect("delete");
        step("delete with a stale etag -> Conflict; with the current one -> deleted");

        // 10. incremental sync sees the removal
        let d4 = p.sync(&acc, &cal_url, &d3.next, &cred).expect("sync 4");
        assert_eq!(d4.changes, vec![Change::Remove { external_id: item.external_id.clone() }], "{:?}", d4.changes);
        step("incremental sync sees the removal");

        // 11. an invalid token: SyncTokenInvalid, then a full resync
        let bogus = SyncState(Some(r#"{"token":"http://radicale.org/ns/sync/0000000000000000000000000000000000000000000000000000000000000000"}"#.into()));
        let e = p.sync(&acc, &cal_url, &bogus, &cred).unwrap_err();
        assert_eq!(e.kind, FetchErrorKind::SyncTokenInvalid, "{e:?}");
        let full = p.sync(&acc, &cal_url, &SyncState(None), &cred).expect("full resync");
        assert!(full.full && full.changes.is_empty());
        step("invalid token -> SyncTokenInvalid; full resync works");
    }));

    let r = raw(&http, &auth, "DELETE", &cal_url, &[], "");
    eprintln!("cleanup: DELETE test calendar -> {}", r.status);
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}
