//! CalDAV with an in-memory HTTP client and recorded-style answers (Nextcloud/SabreDAV prefixes
//! `d:`/`cal:`/`cs:`/`oc:`, Apple's `D:`/`C:`/`ICAL:` with a partition host, a default namespace).
//! The same flow against a real server is in `tests/caldav_server.rs`.

use std::sync::{Arc, Mutex};

use super::*;
use crate::calendar::model::{ItemData, When, utc_ms};
use crate::calendar::provider::{HttpClient, HttpRequest, HttpResponse};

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

fn resp(status: u16, body: &str) -> HttpResponse {
    HttpResponse { status, headers: vec![], body: body.as_bytes().to_vec() }
}

fn with(mut r: HttpResponse, k: &str, v: &str) -> HttpResponse {
    r.headers.push((k.into(), v.into()));
    r
}

fn body(r: &HttpRequest) -> String {
    String::from_utf8_lossy(&r.body).into_owned()
}

fn has_auth(r: &HttpRequest) -> bool {
    r.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("authorization"))
}

fn header<'a>(r: &'a HttpRequest, k: &str) -> Option<&'a str> {
    r.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str())
}

fn cred() -> Credentials {
    Credentials::new("ana", "secreto")
}

fn account(provider: &str, url: &str) -> Account {
    Account { id: "acc1".into(), provider: provider.into(), display: String::new(), config: json!({ "url": url }) }
}

// ------------------------------------------------------------------ Nextcloud-like

const NC_ROOT: &str = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:s="http://sabredav.org/ns" xmlns:cal="urn:ietf:params:xml:ns:caldav" xmlns:cs="http://calendarserver.org/ns/" xmlns:oc="http://owncloud.org/ns" xmlns:nc="http://nextcloud.org/ns">
 <d:response><d:href>/remote.php/dav/</d:href>
  <d:propstat><d:prop><d:current-user-principal><d:href>/remote.php/dav/principals/users/ana/</d:href></d:current-user-principal><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
  <d:propstat><d:prop><cal:calendar-home-set/><d:displayname/></d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat>
 </d:response>
</d:multistatus>"#;

const NC_PRINCIPAL: &str = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:cal="urn:ietf:params:xml:ns:caldav">
 <d:response><d:href>/remote.php/dav/principals/users/ana/</d:href>
  <d:propstat><d:prop><cal:calendar-home-set><d:href>/remote.php/dav/calendars/ana/</d:href></cal:calendar-home-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
 </d:response>
</d:multistatus>"#;

const NC_LIST: &str = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:s="http://sabredav.org/ns" xmlns:cal="urn:ietf:params:xml:ns:caldav" xmlns:cs="http://calendarserver.org/ns/" xmlns:oc="http://owncloud.org/ns" xmlns:x1="http://apple.com/ns/ical/">
 <d:response><d:href>/remote.php/dav/calendars/ana/</d:href>
  <d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
 </d:response>
 <d:response><d:href>/remote.php/dav/calendars/ana/personal/</d:href>
  <d:propstat><d:prop>
   <d:resourcetype><d:collection/><cal:calendar/></d:resourcetype>
   <d:displayname>Personal</d:displayname>
   <cal:supported-calendar-component-set><cal:comp name="VEVENT"/></cal:supported-calendar-component-set>
   <d:current-user-privilege-set><d:privilege><d:read/></d:privilege><d:privilege><d:write/></d:privilege></d:current-user-privilege-set>
   <d:sync-token>http://sabre.io/ns/sync/7</d:sync-token>
   <cs:getctag>http://sabre.io/ns/sync/7</cs:getctag>
   <x1:calendar-color>#0082C9</x1:calendar-color>
  </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
 </d:response>
 <d:response><d:href>/remote.php/dav/calendars/ana/tareas/</d:href>
  <d:propstat><d:prop>
   <d:resourcetype><d:collection/><cal:calendar/></d:resourcetype>
   <d:displayname>Tareas</d:displayname>
   <cal:supported-calendar-component-set><cal:comp name="VTODO"/></cal:supported-calendar-component-set>
  </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
 </d:response>
 <d:response><d:href>/remote.php/dav/calendars/ana/compartido%20conmigo/</d:href>
  <d:propstat><d:prop>
   <d:resourcetype><d:collection/><cal:calendar/></d:resourcetype>
   <d:displayname>Equipo &amp; amigos</d:displayname>
   <d:current-user-privilege-set><d:privilege><d:read/></d:privilege></d:current-user-privilege-set>
  </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
 </d:response>
 <d:response><d:href>/remote.php/dav/calendars/ana/inbox/</d:href>
  <d:propstat><d:prop><d:resourcetype><d:collection/><cal:schedule-inbox/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
 </d:response>
</d:multistatus>"#;

fn nextcloud() -> Arc<Fake> {
    Fake::new(|r| match (r.method.as_str(), r.url.as_str()) {
        (_, u) if !has_auth(r) => resp(401, &format!("no auth for {u}")),
        ("PROPFIND", "https://cloud.example.org/.well-known/caldav") => with(resp(301, ""), "Location", "/remote.php/dav/"),
        ("PROPFIND", "https://cloud.example.org/remote.php/dav/") => resp(207, NC_ROOT),
        ("PROPFIND", "https://cloud.example.org/remote.php/dav/principals/users/ana/") => resp(207, NC_PRINCIPAL),
        ("PROPFIND", "https://cloud.example.org/remote.php/dav/calendars/ana/") if header(r, "Depth") == Some("1") => resp(207, NC_LIST),
        _ => resp(404, ""),
    })
}

#[test]
fn nextcloud_discovery_follows_the_well_known_redirect_and_lists_event_calendars() {
    let http = nextcloud();
    let p = CalDavProvider::caldav(http.clone());
    let acc = p.discover(&account("caldav", "cloud.example.org"), &cred()).unwrap();
    assert_eq!(acc.config["principal"], "https://cloud.example.org/remote.php/dav/principals/users/ana/");
    assert_eq!(acc.config["home"], "https://cloud.example.org/remote.php/dav/calendars/ana/");
    assert_eq!(acc.display, "ana");
    assert_eq!(acc.provider, "caldav");
    // Discovery sends Depth 0 and the credentials on the same host.
    let log = http.log();
    assert!(log.iter().all(|r| has_auth(r) && header(r, "Depth") == Some("0")));
    assert_eq!(log[0].url, "https://cloud.example.org/.well-known/caldav");
    let cals = p.list_calendars(&acc, &cred()).unwrap();
    let names: Vec<_> = cals.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["Equipo & amigos", "Personal"], "VTODO-only lists and the inbox are not event calendars");
    let personal = &cals[1];
    assert_eq!(personal.id, "https://cloud.example.org/remote.php/dav/calendars/ana/personal/");
    assert_eq!(personal.color.as_deref(), Some("#0082C9"));
    assert!(personal.writable);
    assert_eq!(personal.change_tag.as_deref(), Some("http://sabre.io/ns/sync/7"));
    assert!(!cals[0].writable);
    assert_eq!(cals[0].id, "https://cloud.example.org/remote.php/dav/calendars/ana/compartido%20conmigo/");
}

#[test]
fn wrong_password_at_sign_in_is_auth_and_later_is_auth_expired() {
    let http = Fake::new(|_| resp(401, ""));
    let p = CalDavProvider::caldav(http);
    let e = p.discover(&account("caldav", "https://cloud.example.org"), &cred()).unwrap_err();
    assert_eq!(e.kind, FetchErrorKind::Auth);
    let mut acc = account("caldav", "https://cloud.example.org");
    acc.config["home"] = json!("https://cloud.example.org/cal/");
    assert_eq!(p.list_calendars(&acc, &cred()).unwrap_err().kind, FetchErrorKind::AuthExpired);
    // iCloud says what kind of password it needs
    let p = CalDavProvider::icloud(Fake::new(|_| resp(401, "")));
    let e = p.discover(&account("icloud", ""), &cred()).unwrap_err();
    assert_eq!(e.kind, FetchErrorKind::Auth);
    assert!(e.message.contains("contraseña específica de app"), "{}", e.message);
}

#[test]
fn not_a_caldav_server_and_offline() {
    let p = CalDavProvider::caldav(Fake::new(|_| resp(200, "<html>hola</html>")));
    assert_eq!(p.discover(&account("caldav", "https://www.example.org"), &cred()).unwrap_err().kind, FetchErrorKind::NotFound);
    struct Down;
    impl HttpClient for Down {
        fn send(&self, _: HttpRequest) -> Result<HttpResponse, FetchError> {
            Err(FetchError::new(FetchErrorKind::Offline, "sin red"))
        }
    }
    let p = CalDavProvider::caldav(Arc::new(Down));
    assert_eq!(p.discover(&account("caldav", "https://www.example.org"), &cred()).unwrap_err().kind, FetchErrorKind::Offline);
    assert_eq!(p.validate(&json!({"url": "ftp://x"})).unwrap_err().kind, FetchErrorKind::Config);
    assert!(p.validate(&json!({"url": "dav.example.org/x"})).is_ok());
}

#[test]
fn a_calendar_address_without_home_set_is_a_one_calendar_account() {
    let one = r#"<multistatus xmlns="DAV:"><response><href>/cal/ana/work/</href><propstat><prop><resourcetype><collection/><calendar xmlns="urn:ietf:params:xml:ns:caldav"/></resourcetype><displayname>Work</displayname></prop><status>HTTP/1.1 200 OK</status></propstat></response></multistatus>"#;
    let http = Fake::new(move |r| match r.url.as_str() {
        "https://dav.example.org/cal/ana/work" | "https://dav.example.org/cal/ana/work/" => resp(207, one),
        _ => resp(404, ""),
    });
    let p = CalDavProvider::caldav(http);
    let acc = p.discover(&account("caldav", "https://dav.example.org/cal/ana/work"), &cred()).unwrap();
    assert_eq!(acc.config["calendar"], "https://dav.example.org/cal/ana/work/");
    assert!(acc.config.get("home").is_none());
    let cals = p.list_calendars(&acc, &cred()).unwrap();
    assert_eq!(cals.len(), 1);
    assert_eq!(cals[0].name, "Work");
}

// ------------------------------------------------------------------ iCloud-like

const IC_ROOT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<multistatus xmlns="DAV:"><response><href>/</href><propstat><prop><current-user-principal><href>/123456789/principal/</href></current-user-principal></prop><status>HTTP/1.1 200 OK</status></propstat></response></multistatus>"#;

const IC_PRINCIPAL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<multistatus xmlns="DAV:"><response><href>/123456789/principal/</href><propstat><prop><calendar-home-set xmlns="urn:ietf:params:xml:ns:caldav"><href xmlns="DAV:">https://p42-caldav.icloud.com:443/123456789/calendars/</href></calendar-home-set></prop><status>HTTP/1.1 200 OK</status></propstat></response></multistatus>"#;

const IC_LIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav" xmlns:CS="http://calendarserver.org/ns/" xmlns:ICAL="http://apple.com/ns/ical/">
<D:response><D:href>/123456789/calendars/home/</D:href><D:propstat><D:prop>
<D:resourcetype><D:collection/><C:calendar/></D:resourcetype><D:displayname>Casa</D:displayname>
<ICAL:calendar-color symbolic-color="custom">#FF2968FF</ICAL:calendar-color>
<C:supported-calendar-component-set><C:comp name="VEVENT"/></C:supported-calendar-component-set>
<D:current-user-privilege-set><D:privilege><D:all/></D:privilege></D:current-user-privilege-set>
<D:sync-token>HwoQEgwAAAA</D:sync-token>
</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
<D:response><D:href>/123456789/calendars/tasks/</D:href><D:propstat><D:prop>
<D:resourcetype><D:collection/><C:calendar/></D:resourcetype><D:displayname>Recordatorios</D:displayname>
<C:supported-calendar-component-set><C:comp name="VTODO"/></C:supported-calendar-component-set>
</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
<D:response><D:href>/123456789/calendars/notification/</D:href><D:propstat><D:prop><D:resourcetype><D:collection/><CS:notification/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
</D:multistatus>"#;

#[test]
fn icloud_discovery_goes_to_the_partition_host_with_credentials() {
    let http = Fake::new(|r| match (r.method.as_str(), r.url.as_str()) {
        (_, _) if !has_auth(r) => resp(401, ""),
        ("PROPFIND", "https://caldav.icloud.com/.well-known/caldav") => with(resp(301, ""), "Location", "https://caldav.icloud.com/"),
        ("PROPFIND", "https://caldav.icloud.com/") => resp(207, IC_ROOT),
        ("PROPFIND", "https://caldav.icloud.com/123456789/principal/") => resp(207, IC_PRINCIPAL),
        ("PROPFIND", "https://p42-caldav.icloud.com/123456789/calendars/") => resp(207, IC_LIST),
        _ => resp(404, ""),
    });
    let p = CalDavProvider::icloud(http.clone());
    assert_eq!(p.id(), "icloud");
    assert!(matches!(p.sign_in(), SignIn::Password { server: Some(ICLOUD_URL), .. }));
    let acc = p.discover(&account("icloud", "https://ignored.example.org"), &Credentials::new("ana@icloud.com", "abcd-efgh-ijkl-mnop")).unwrap();
    assert_eq!(acc.config["url"], ICLOUD_URL);
    assert_eq!(acc.config["home"], "https://p42-caldav.icloud.com/123456789/calendars/");
    assert_eq!(acc.display, "ana@icloud.com");
    let cals = p.list_calendars(&acc, &cred()).unwrap();
    assert_eq!(cals.len(), 1);
    assert_eq!((cals[0].name.as_str(), cals[0].color.as_deref(), cals[0].writable), ("Casa", Some("#FF2968FF"), true));
    assert_eq!(cals[0].id, "https://p42-caldav.icloud.com/123456789/calendars/home/");
}

#[test]
fn credentials_never_follow_a_redirect_to_another_host() {
    let http = Fake::new(|r| match r.url.as_str() {
        "https://dav.example.org/.well-known/caldav" => with(resp(302, ""), "Location", "https://other.example.net/dav/"),
        "https://dav.example.org/" => with(resp(302, ""), "Location", "http://dav.example.org/plain/"),
        _ => resp(401, ""),
    });
    let p = CalDavProvider::caldav(http.clone());
    let e = p.discover(&account("caldav", "https://dav.example.org"), &cred()).unwrap_err();
    let log = http.log();
    let other: Vec<_> = log.iter().filter(|r| r.url.starts_with("https://other.example.net")).collect();
    assert_eq!(other.len(), 1);
    assert!(!has_auth(other[0]), "Authorization went to another host");
    assert!(log.iter().all(|r| !r.url.starts_with("http://")), "followed a downgrade to http");
    assert_ne!(e.kind, FetchErrorKind::Other);
    // and the secret never shows in Debug output
    assert!(!format!("{:?} {:?}", cred(), log[0]).contains("secreto"));
    assert!(!format!("{:?}", log[0]).contains("YW5h"));
}

// ------------------------------------------------------------------ sync

const CAL: &str = "https://dav.example.org/cal/ana/personal/";

fn props(sync: bool) -> String {
    let report = if sync { "<d:supported-report><d:report><d:sync-collection/></d:report></d:supported-report>" } else { "" };
    format!(
        r#"<d:multistatus xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:href>/cal/ana/personal/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype><d:supported-report-set>{report}<d:supported-report><d:report><c:calendar-multiget/></d:report></d:supported-report></d:supported-report-set><cs:getctag>ctag-1</cs:getctag><d:current-user-privilege-set><d:privilege><d:write-content/></d:privilege></d:current-user-privilege-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#
    )
}

fn ev(uid: &str, title: &str) -> String {
    format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:{uid}\r\nDTSTART:20261215T090000Z\r\nDTEND:20261215T100000Z\r\nSUMMARY:{title}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n")
}

fn multiget_answer(req: &str, store: &[(&str, &str, String)]) -> String {
    let mut s = String::from(r#"<d:multistatus xmlns:d="DAV:" xmlns:cal="urn:ietf:params:xml:ns:caldav">"#);
    for (href, etag, data) in store {
        if req.contains(&format!("<d:href>{href}</d:href>")) {
            s.push_str(&format!(
                "<d:response><d:href>{href}</d:href><d:propstat><d:prop><d:getetag>{etag}</d:getetag><cal:calendar-data>{}</cal:calendar-data></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
                xml::esc(data)
            ));
        }
    }
    s.push_str("</d:multistatus>");
    s
}

fn sync_account() -> Account {
    let mut a = account("caldav", "https://dav.example.org");
    a.config["home"] = json!("https://dav.example.org/cal/ana/");
    a
}

#[test]
fn sync_collection_pages_through_truncation_then_goes_incremental() {
    let http = Fake::new(|r| {
        let b = body(r);
        let store = [("/cal/ana/personal/a.ics", "\"ea\"", ev("a", "Uno")), ("/cal/ana/personal/b%20c.ics", "\"eb\"", ev("b", "Dos"))];
        match r.method.as_str() {
            "PROPFIND" => resp(207, &props(true)),
            "REPORT" if b.contains("sync-collection") && b.contains("<d:sync-token></d:sync-token>") => resp(
                207,
                r#"<d:multistatus xmlns:d="DAV:"><d:response><d:href>/cal/ana/personal/a.ics</d:href><d:propstat><d:prop><d:getetag>"ea"</d:getetag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response><d:response><d:href>/cal/ana/personal/</d:href><d:status>HTTP/1.1 507 Insufficient Storage</d:status></d:response><d:sync-token>tok-1</d:sync-token></d:multistatus>"#,
            ),
            "REPORT" if b.contains("<d:sync-token>tok-1</d:sync-token>") => resp(
                207,
                r#"<d:multistatus xmlns:d="DAV:"><d:response><d:href>/cal/ana/personal/b%20c.ics</d:href><d:propstat><d:prop><d:getetag>"eb"</d:getetag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response><d:sync-token>tok-2</d:sync-token></d:multistatus>"#,
            ),
            "REPORT" if b.contains("<d:sync-token>tok-2</d:sync-token>") => resp(
                207,
                r#"<d:multistatus xmlns:d="DAV:"><d:response><d:href>/cal/ana/personal/a.ics</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response><d:sync-token>tok-3</d:sync-token></d:multistatus>"#,
            ),
            "REPORT" if b.contains("<d:sync-token>gone</d:sync-token>") => resp(403, r#"<d:error xmlns:d="DAV:"><d:valid-sync-token/></d:error>"#),
            "REPORT" if b.contains("calendar-multiget") => resp(207, &multiget_answer(&b, &store)),
            _ => resp(400, ""),
        }
    });
    let p = CalDavProvider::caldav(http.clone());
    let acc = sync_account();
    let d = p.sync(&acc, CAL, &SyncState(None), &cred()).unwrap();
    assert!(d.full);
    let ups: Vec<_> = d.changes.iter().filter_map(|c| if let Change::Upsert { item, etag } = c { Some((item.external_id.as_str(), item.data.title.as_str(), etag.as_deref(), item.editable)) } else { None }).collect();
    assert_eq!(ups, vec![("/cal/ana/personal/a.ics", "Uno", Some("\"ea\""), true), ("/cal/ana/personal/b c.ics", "Dos", Some("\"eb\""), true)]);
    assert_eq!(d.next, SyncState(Some(r#"{"token":"tok-2"}"#.into())));
    // The multiget asked for the encoded path, without a Depth header (RFC 4791 §7.9).
    let mg: Vec<_> = http.log().into_iter().filter(|r| body(r).contains("calendar-multiget")).collect();
    assert_eq!(mg.len(), 1);
    assert!(body(&mg[0]).contains("/cal/ana/personal/b%20c.ics"));
    assert!(header(&mg[0], "Depth").is_none());
    // the sync report itself is Depth 0 (RFC 6578 §3.2)
    assert!(http.log().iter().filter(|r| body(r).contains("sync-collection")).all(|r| header(r, "Depth") == Some("0")));

    let d = p.sync(&acc, CAL, &d.next, &cred()).unwrap();
    assert!(!d.full);
    assert_eq!(d.changes, vec![Change::Remove { external_id: "/cal/ana/personal/a.ics".into() }]);
    assert_eq!(d.next.0.as_deref(), Some(r#"{"token":"tok-3"}"#));

    let e = p.sync(&acc, CAL, &SyncState(Some(r#"{"token":"gone"}"#.into())), &cred()).unwrap_err();
    assert_eq!(e.kind, FetchErrorKind::SyncTokenInvalid);
}

#[test]
fn servers_without_sync_collection_use_etags_and_ctag() {
    let state = Arc::new(Mutex::new((String::from("ctag-1"), vec![("/cal/ana/personal/a.ics", "\"1\""), ("/cal/ana/personal/b.ics", "\"1\"")])));
    let st = state.clone();
    let http = Fake::new(move |r| {
        let b = body(r);
        let (ctag, items) = st.lock().unwrap().clone();
        match r.method.as_str() {
            "PROPFIND" => resp(207, &props(false).replace("ctag-1", &ctag)),
            "REPORT" if b.contains("calendar-query") => {
                let mut s = String::from(r#"<multistatus xmlns="DAV:">"#);
                for (h, e) in &items {
                    s.push_str(&format!("<response><href>{h}</href><propstat><prop><getetag>{e}</getetag></prop><status>HTTP/1.1 200 OK</status></propstat></response>"));
                }
                s.push_str("</multistatus>");
                resp(207, &s)
            }
            "REPORT" if b.contains("calendar-multiget") => {
                let data: Vec<(&str, &str, String)> = items.iter().map(|(h, e)| (*h, *e, ev(h, &format!("v{e}")))).collect();
                resp(207, &multiget_answer(&b, &data))
            }
            _ => resp(400, ""),
        }
    });
    let p = CalDavProvider::caldav(http.clone());
    let acc = sync_account();
    let d = p.sync(&acc, CAL, &SyncState(None), &cred()).unwrap();
    assert!(d.full);
    assert_eq!(d.changes.iter().filter(|c| matches!(c, Change::Upsert { .. })).count(), 2);
    // Nothing changed (same ctag): no further request than the PROPFIND.
    let n = http.log().len();
    let d2 = p.sync(&acc, CAL, &d.next, &cred()).unwrap();
    assert!(d2.changes.is_empty() && !d2.full);
    assert_eq!(http.log().len(), n + 1);
    // b changed, a removed, c added.
    *state.lock().unwrap() = ("ctag-2".into(), vec![("/cal/ana/personal/b.ics", "\"2\""), ("/cal/ana/personal/c.ics", "\"1\"")]);
    let d3 = p.sync(&acc, CAL, &d2.next, &cred()).unwrap();
    assert!(!d3.full);
    assert!(d3.changes.contains(&Change::Remove { external_id: "/cal/ana/personal/a.ics".into() }));
    let ups: Vec<_> = d3.changes.iter().filter_map(|c| if let Change::Upsert { item, .. } = c { Some(item.external_id.clone()) } else { None }).collect();
    assert_eq!(ups, vec!["/cal/ana/personal/b.ics", "/cal/ana/personal/c.ics"]);
}

// ------------------------------------------------------------------ writes

fn write_fake() -> Arc<Fake> {
    Fake::new(|r| match (r.method.as_str(), r.url.as_str()) {
        ("PUT", "https://dav.example.org/cal/ana/personal/new-1.ics") if header(r, "If-None-Match") == Some("*") => with(resp(201, ""), "ETag", "\"n1\""),
        ("PUT", "https://dav.example.org/cal/ana/personal/a.ics") if header(r, "If-Match") == Some("\"ea\"") => with(resp(204, ""), "ETag", "W/\"weak\""),
        ("PUT", "https://dav.example.org/cal/ana/personal/a.ics") => resp(412, ""),
        ("DELETE", "https://dav.example.org/cal/ana/personal/a.ics") if header(r, "If-Match") == Some("\"old\"") => resp(412, ""),
        ("DELETE", "https://dav.example.org/cal/ana/personal/gone.ics") => resp(404, ""),
        ("DELETE", _) => resp(204, ""),
        ("PUT", "https://dav.example.org/cal/ana/personal/slow.ics") => with(resp(429, ""), "Retry-After", "120"),
        ("PUT", "https://dav.example.org/cal/ana/personal/ro.ics") => resp(403, ""),
        _ => resp(500, ""),
    })
}

#[test]
fn create_update_delete_with_preconditions() {
    let http = write_fake();
    let p = CalDavProvider::caldav(http.clone()).with_local_zone(Some("Europe/Madrid".into())).with_clock(Arc::new(|| utc_ms(2026, 12, 12, 10, 0)));
    let acc = sync_account();
    let data = ItemData::new("Nuevo", When::Instant(utc_ms(2026, 12, 20, 9, 0)), Some(When::Instant(utc_ms(2026, 12, 20, 10, 0))));
    let w = p.write(&acc, CAL, &WriteOp::Create { id: "new-1".into(), data: data.clone() }, &cred()).unwrap();
    assert_eq!(w, Written { external_id: "/cal/ana/personal/new-1.ics".into(), etag: Some("\"n1\"".into()), sync: SyncStatus::Synced });
    let put = http.log().pop().unwrap();
    let text = body(&put);
    assert!(text.contains("UID:new-1") && text.contains("DTSTART;TZID=Europe/Madrid:20261220T100000") && !text.contains("METHOD"));
    assert!(header(&put, "Content-Type").unwrap().starts_with("text/calendar"));

    // update with the stored raw copy; a weak ETag is not kept (RFC 4791 §5.3.4)
    let mut item = ical::read_master(&ev("a", "Uno")).unwrap();
    item.data.title = "Uno bis".into();
    let up = WriteOp::Update { id: "/cal/ana/personal/a.ics".into(), etag: Some("\"ea\"".into()), data: item.data.clone(), scope: Scope::All };
    let w = p.write(&acc, CAL, &up, &cred()).unwrap();
    assert_eq!(w.etag, None);
    assert!(body(&http.log().pop().unwrap()).contains("SUMMARY:Uno bis"));
    // someone else changed it first
    let stale = WriteOp::Update { id: "/cal/ana/personal/a.ics".into(), etag: Some("\"old\"".into()), data: item.data.clone(), scope: Scope::All };
    assert_eq!(p.write(&acc, CAL, &stale, &cred()).unwrap_err().kind, FetchErrorKind::Conflict);
    // only whole series, never an override
    let one = WriteOp::Update { id: "/cal/ana/personal/a.ics".into(), etag: None, data: item.data.clone(), scope: Scope::One };
    assert_eq!(p.write(&acc, CAL, &one, &cred()).unwrap_err().kind, FetchErrorKind::Config);
    let ov = WriteOp::Delete { id: "/cal/ana/personal/a.ics#i1".into(), etag: None, scope: Scope::All };
    assert_eq!(p.write(&acc, CAL, &ov, &cred()).unwrap_err().kind, FetchErrorKind::Config);

    // delete: conflict, done, already gone
    let del = |id: &str, etag: &str| WriteOp::Delete { id: id.into(), etag: Some(etag.into()), scope: Scope::All };
    assert_eq!(p.write(&acc, CAL, &del("/cal/ana/personal/a.ics", "\"old\""), &cred()).unwrap_err().kind, FetchErrorKind::Conflict);
    assert!(p.write(&acc, CAL, &del("/cal/ana/personal/a.ics", "\"ea\""), &cred()).is_ok());
    assert_eq!(p.write(&acc, CAL, &del("/cal/ana/personal/gone.ics", "\"x\""), &cred()).unwrap().external_id, "/cal/ana/personal/gone.ics");

    // throttled and forbidden
    let up = |id: &str| WriteOp::Update { id: id.into(), etag: None, data: item.data.clone(), scope: Scope::All };
    assert_eq!(p.write(&acc, CAL, &up("/cal/ana/personal/slow.ics"), &cred()).unwrap_err().kind, FetchErrorKind::Throttled { retry_after_s: Some(120) });
    assert_eq!(p.write(&acc, CAL, &up("/cal/ana/personal/ro.ics"), &cred()).unwrap_err().kind, FetchErrorKind::Auth);
}

#[test]
fn update_without_raw_reads_the_server_copy_first() {
    let http = Fake::new(|r| match r.method.as_str() {
        "GET" => with(resp(200, &ev("a", "Servidor")), "ETag", "\"s2\""),
        "PUT" => with(resp(204, ""), "ETag", "\"s3\""),
        _ => resp(500, ""),
    });
    let p = CalDavProvider::caldav(http.clone());
    let acc = sync_account();
    let mut d = ItemData::new("Mío", When::Instant(utc_ms(2026, 12, 15, 9, 0)), Some(When::Instant(utc_ms(2026, 12, 15, 10, 0))));
    // the server copy moved on: conflict, nothing written
    let op = WriteOp::Update { id: "/cal/ana/personal/a.ics".into(), etag: Some("\"s1\"".into()), data: d.clone(), scope: Scope::All };
    assert_eq!(p.write(&acc, CAL, &op, &cred()).unwrap_err().kind, FetchErrorKind::Conflict);
    assert!(http.log().iter().all(|r| r.method != "PUT"));
    d.raw = None;
    let op = WriteOp::Update { id: "/cal/ana/personal/a.ics".into(), etag: Some("\"s2\"".into()), data: d, scope: Scope::All };
    assert_eq!(p.write(&acc, CAL, &op, &cred()).unwrap().etag.as_deref(), Some("\"s3\""));
    assert!(body(&http.log().pop().unwrap()).contains("SUMMARY:Mío"));
}

#[test]
fn write_op_and_sync_state_survive_json() {
    let op = WriteOp::Update { id: "/a.ics".into(), etag: Some("\"1\"".into()), data: ItemData::new("x", When::Date(3), None), scope: Scope::Following };
    let s = serde_json::to_string(&op).unwrap();
    assert_eq!(serde_json::from_str::<WriteOp>(&s).unwrap(), op);
    for raw in [r#"{"token":"t"}"#, r#"{"ctag":null,"etags":{"/a":"1"}}"#] {
        let st = State::parse(&SyncState(Some(raw.into())));
        assert_eq!(st.to_state().0.as_deref(), Some(raw));
    }
    assert!(matches!(State::parse(&SyncState(Some("garbage".into()))), State::None));
}
