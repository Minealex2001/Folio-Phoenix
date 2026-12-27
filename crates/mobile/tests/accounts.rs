//! Calendars of accounts and subscriptions on the phone, against a small server of here. With `FOLIO_TEST_CALDAV=<address>`
//! and `FOLIO_TEST_CALDAV_USER` / `_PASSWORD`, the account is of a real one (tried with Radicale 3.9).

use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use folio_mobile::*;

#[derive(Default)]
struct Keeps(Mutex<BTreeMap<String, Vec<u8>>>);

impl Vault for Keeps {
    fn get(&self, key: String) -> Option<Vec<u8>> {
        self.0.lock().unwrap().get(&key).cloned()
    }
    fn put(&self, key: String, value: Vec<u8>) -> bool {
        self.0.lock().unwrap().insert(key, value);
        true
    }
    fn delete(&self, key: String) {
        self.0.lock().unwrap().remove(&key);
    }
}

struct Quiet;

impl Certificates for Quiet {
    fn trusted(&self, _: Vec<Vec<u8>>, _: String) -> bool {
        false
    }
}

impl Listener for Quiet {
    fn settings(&self, _: Vec<Setting>) {}
    fn settings_state(&self) {}
    fn asking(&self) {}
    fn said(&self) {}
    fn changed(&self, _: Vec<String>, _: bool) {}
    fn files(&self) {}
    fn sync(&self, _: SyncNow) {}
    fn signed_out(&self) {}
    fn invitations(&self, _: Vec<String>) {}
    fn people(&self) {}
    fn moved(&self) {}
}

fn password() -> String {
    let mut b = [0u8; 12];
    getrandom::fill(&mut b).unwrap();
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A calendar of a CalDAV server: its events by address, with a number that goes up. And an `.ics` file.
#[derive(Default)]
struct Dav {
    items: Mutex<BTreeMap<String, (u32, String)>>,
    password: Mutex<String>,
    /// `Authorization` it takes.
    basic: Mutex<String>,
}

impl Dav {
    fn start(self: &Arc<Self>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        let me = self.clone();
        std::thread::spawn(move || l.incoming().flatten().for_each(|s| me.answer(s)));
        at
    }

    fn put(&self, path: &str, body: &str) {
        let mut all = self.items.lock().unwrap();
        let n = all.get(path).map_or(1, |(n, _)| n + 1);
        all.insert(path.into(), (n, body.into()));
    }

    fn answer(&self, mut s: TcpStream) {
        let mut r = BufReader::new(s.try_clone().unwrap());
        let mut line = String::new();
        if r.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let mut words = line.split_whitespace();
        let (method, path) = (words.next().unwrap().to_string(), words.next().unwrap().to_string());
        let mut heads = BTreeMap::new();
        loop {
            let mut h = String::new();
            r.read_line(&mut h).unwrap();
            let Some((k, v)) = h.trim().split_once(':') else { break };
            heads.insert(k.to_lowercase(), v.trim().to_string());
        }
        let mut body = vec![0; heads.get("content-length").and_then(|n| n.parse().ok()).unwrap_or(0)];
        r.read_exact(&mut body).unwrap();
        let body = String::from_utf8(body).unwrap();
        let mut say = |code: &str, extra: &str, text: &str| {
            let _ = write!(s, "HTTP/1.1 {code}\r\nConnection: close\r\nContent-Length: {}\r\n{extra}\r\n{text}", text.len());
        };
        if path == "/fiestas.ics" {
            return say("200 OK", "Content-Type: text/calendar\r\n", FEASTS);
        }
        if heads.get("authorization") != Some(&*self.basic.lock().unwrap()) {
            return say("401 Unauthorized", "WWW-Authenticate: Basic realm=\"x\"\r\n", "");
        }
        let esc = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;");
        let item = |p: &str, n: u32, data: Option<&str>| {
            let data = data.map(|d| format!("<C:calendar-data>{}</C:calendar-data>", esc(d))).unwrap_or_default();
            format!("<response><href>{p}</href><propstat><prop><getetag>\"{n}\"</getetag>{data}</prop><status>HTTP/1.1 200 OK</status></propstat></response>")
        };
        let multi = |inner: String| format!("<?xml version=\"1.0\"?><multistatus xmlns=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:caldav\">{inner}</multistatus>");
        let mut all = self.items.lock().unwrap();
        match method.as_str() {
            "PROPFIND" if path.trim_end_matches('/') == "/cal/work" => {
                let mut out = "<response><href>/cal/work/</href><propstat><prop><resourcetype><collection/><C:calendar/></resourcetype><displayname>Trabajo</displayname><current-user-privilege-set><privilege><all/></privilege></current-user-privilege-set></prop><status>HTTP/1.1 200 OK</status></propstat></response>".to_string();
                if heads.get("depth").map(String::as_str) == Some("1") {
                    out.extend(all.iter().map(|(p, (n, _))| item(p, *n, None)));
                }
                say("207 Multi-Status", "Content-Type: application/xml\r\n", &multi(out));
            }
            "REPORT" if body.contains("sync-collection") => say("403 Forbidden", "", ""),
            "REPORT" => {
                let asked = |p: &str| !body.contains("calendar-multiget") || body.contains(p);
                say("207 Multi-Status", "Content-Type: application/xml\r\n", &multi(all.iter().filter(|(p, _)| asked(p)).map(|(p, (n, d))| item(p, *n, Some(d))).collect()));
            }
            "PUT" | "DELETE" => {
                let now = all.get(&path).map(|(n, _)| format!("\"{n}\""));
                let fresh = heads.get("if-none-match").is_some() && now.is_some();
                if fresh || heads.get("if-match").is_some_and(|m| Some(m) != now.as_ref()) {
                    return say("412 Precondition Failed", "", "");
                }
                if method == "DELETE" {
                    all.remove(&path);
                    return say("204 No Content", "", "");
                }
                let n = all.get(&path).map_or(1, |(n, _)| n + 1);
                all.insert(path, (n, body));
                say("201 Created", &format!("ETag: \"{n}\"\r\n"), "");
            }
            _ => say("404 Not Found", "", ""),
        }
    }

    /// The password it takes from now on.
    fn takes(&self, user: &str, password: &str) {
        *self.password.lock().unwrap() = password.into();
        *self.basic.lock().unwrap() = format!("Basic {}", base64(format!("{user}:{password}").as_bytes()));
    }
}

fn base64(b: &[u8]) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    b.chunks(3)
        .flat_map(|c| {
            let n = c.iter().fold(0u32, |n, x| n << 8 | u32::from(*x)) << (8 * (3 - c.len()));
            (0..4).map(move |i| if i <= c.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' })
        })
        .collect()
}

const FEASTS: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//x//x//ES\r\nX-WR-CALNAME:Fiestas\r\nBEGIN:VEVENT\r\nUID:f1\r\nDTSTAMP:20270101T000000Z\r\nDTSTART;VALUE=DATE:20270315\r\nSUMMARY:San Leandro\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

fn draft(calendar: &str, title: &str, day: &str, hour: u32) -> EventDraft {
    EventDraft { calendar: calendar.into(), title: title.into(), place: String::new(), notes: String::new(), day: day.into(), minute: hour * 60, last_day: day.into(), end_minute: hour * 60 + 60, all_day: false, rule: None, alarms: vec![10] }
}

fn phone(dir: &std::path::Path) -> (Arc<Folio>, Arc<Keeps>) {
    let vault = Arc::new(Keeps::default());
    (Folio::new(dir.to_str().unwrap().into(), "es".into(), "Pixel".into(), vault.clone(), Arc::new(Quiet), Arc::new(Quiet)).unwrap(), vault)
}

#[test]
fn an_account_is_connected_read_and_written() {
    let dir = tempfile::tempdir().unwrap();
    let (folio, vault) = phone(dir.path());
    let nb = folio.create_notebook("Casa".into()).unwrap();
    let real = std::env::var("FOLIO_TEST_CALDAV").ok();
    let dav = Arc::new(Dav::default());
    let mine = password();
    dav.takes("ana", &mine);
    let (address, user, secret) = match &real {
        Some(a) => (a.clone(), std::env::var("FOLIO_TEST_CALDAV_USER").unwrap(), std::env::var("FOLIO_TEST_CALDAV_PASSWORD").unwrap()),
        None => (format!("{}/cal/work/", dav.start()), "ana".into(), mine.clone()),
    };

    let why = |r: Result<Arc<CalFound>, Problem>| match r.err().unwrap() {
        Problem::Other { text } => text,
        p => panic!("{p:?}"),
    };
    assert_eq!(why(nb.clone().cal_sign_in("icloud".into(), String::new(), "ana".into(), "x".into())), folio_i18n::tr("cal-acct-err-not-email"));
    assert_eq!(why(nb.clone().cal_sign_in("caldav".into(), address.clone(), user.clone(), password())), folio_i18n::tr("cal-accounts-server-denied"));
    let found = nb.clone().cal_sign_in("caldav".into(), address.clone(), user.clone(), secret.clone()).unwrap();
    let offers = found.offers();
    assert!(offers.iter().any(|o| o.writable) && found.new_events().is_some(), "{offers:?}");
    let id = found.keep(offers.iter().map(|o| CalOffer { name: format!("{} mío", o.name), ..o.clone() }).collect(), found.new_events()).unwrap();
    assert!(found.keep(offers, None).is_err(), "it was kept already");
    // Its access is with the system's secrets, and in no other place.
    assert!(vault.0.lock().unwrap().values().any(|v| v == secret.as_bytes()));
    assert_eq!(why(nb.clone().cal_sign_in("caldav".into(), address, user.clone(), secret.clone())), folio_i18n::tr("cal-acct-err-already"));

    let links = nb.cal_links().unwrap();
    let a = &links.accounts[0];
    assert_eq!((a.id.as_str(), a.health, a.meets), (id.as_str(), CalHealth::Never, None));
    let into = a.into.clone().unwrap();
    let row = nb.calendars().unwrap().into_iter().find(|c| c.id == into).unwrap();
    assert!(row.makes && !row.own && row.service.as_deref() == Some("caldav") && row.name.ends_with(" mío"));

    let before = dav.items.lock().unwrap().len();
    nb.add_event(draft(&into, "Dentista", "2027-03-10", 9)).unwrap();
    let day = || nb.events("2027-03-10".into(), "2027-03-11".into()).unwrap();
    // Seen at once.
    assert!(day().len() == 1 && day()[0].changes && !day()[0].own && day()[0].minute == 540, "{:?}", day());
    let r = nb.cal_read(CalWhich::Opening).unwrap();
    assert!(r.ok && r.count >= 1, "{r:?}");
    assert_eq!(day().len(), 1);
    if real.is_none() {
        let all = dav.items.lock().unwrap();
        assert_eq!(all.len(), before + 1);
        assert!(all.values().any(|(_, d)| d.contains("SUMMARY:Dentista") && d.contains("TRIGGER:-PT10M")), "{all:?}");
    }
    assert_eq!(nb.cal_links().unwrap().accounts[0].health, CalHealth::Good);
    assert_eq!(nb.cal_read(CalWhich::Due).unwrap().count, 0);

    // Another hour.
    let at = |e: &CalEvent| Moment { id: e.id.clone(), calendar: e.calendar.clone(), day: e.day.clone(), minute: e.minute };
    let e = day().remove(0);
    nb.change_event(at(&e), draft(&into, "Dentista", "2027-03-10", 11), Reach::All).unwrap();
    assert!(nb.cal_read_one(into.clone()).unwrap().ok);
    assert_eq!(day()[0].minute, 660);

    // A weekly one, with one time out and another moved.
    let mut weekly = draft(&into, "Coro", "2027-04-01", 18);
    weekly.rule = Some("FREQ=WEEKLY".into());
    nb.add_event(weekly).unwrap();
    assert!(nb.cal_read_account(id.clone()).unwrap().ok);
    let choir = || nb.events("2027-04-01".into(), "2027-04-30".into()).unwrap().into_iter().filter(|e| e.title == "Coro").collect::<Vec<_>>();
    assert_eq!(choir().iter().map(|e| e.day.as_str()).collect::<Vec<_>>(), ["2027-04-01", "2027-04-08", "2027-04-15", "2027-04-22", "2027-04-29"]);
    nb.delete_event(at(&choir()[1]), Reach::One).unwrap();
    let mut moved = draft(&into, "Coro", "2027-04-16", 18);
    moved.rule = Some("FREQ=WEEKLY".into());
    nb.change_event(at(&choir()[1]), moved, Reach::One).unwrap();
    assert!(nb.cal_read_one(into.clone()).unwrap().ok);
    assert_eq!(choir().iter().map(|e| e.day.as_str()).collect::<Vec<_>>(), ["2027-04-01", "2027-04-16", "2027-04-22", "2027-04-29"]);

    // Somebody changes it there first: theirs stays, and it is said.
    if real.is_none() {
        let e = day().remove(0);
        nb.change_event(at(&e), draft(&into, "Dentista", "2027-03-10", 12), Reach::All).unwrap();
        let (path, text) = dav.items.lock().unwrap().iter().find(|(_, (_, d))| d.contains("Dentista")).map(|(p, (_, d))| (p.clone(), d.clone())).unwrap();
        dav.put(&path, &text.replace("SUMMARY:Dentista", "SUMMARY:Dentista (cambiado)"));
        nb.cal_read_one(into.clone()).unwrap();
        assert_eq!((day()[0].title.as_str(), day()[0].minute), ("Dentista (cambiado)", 660));
        let c = nb.cal_clashes().unwrap().remove(0);
        assert!(c.mine.contains("Dentista") && c.theirs.contains("cambiado"), "{c:?}");
        nb.cal_settle(c.id, true).unwrap();
        nb.cal_read_one(into.clone()).unwrap();
        assert_eq!((day()[0].title.as_str(), day()[0].minute, nb.cal_clashes().unwrap().len()), ("Dentista", 720, 0));

        // The server no longer takes the password: a new one, and the calendars are as they were.
        let new = password();
        dav.takes("ana", &new);
        assert!(!nb.cal_read_one(into.clone()).unwrap().ok);
        assert_eq!(nb.cal_links().unwrap().accounts[0].health, CalHealth::SignIn);
        assert!(nb.cal_sign_in_again(id.clone(), password()).is_err());
        nb.cal_sign_in_again(id.clone(), new).unwrap();
        assert!(nb.cal_read_one(into.clone()).unwrap().ok);
        assert_eq!(nb.cal_links().unwrap().accounts[0].health, CalHealth::Good);
    }

    let e = day().remove(0);
    nb.delete_event(at(&e), Reach::All).unwrap();
    nb.delete_event(at(&choir()[0]), Reach::All).unwrap();
    assert!(nb.cal_read_one(into.clone()).unwrap().ok);
    assert!(day().is_empty() && choir().iter().all(|e| e.day == "2027-04-16"));

    nb.cal_account_every(id.clone(), 30).unwrap();
    nb.cal_change(into.clone(), "Oficina".into(), "danger".into(), 30).unwrap();
    let a = nb.cal_links().unwrap().accounts.remove(0);
    let c = a.calendars.iter().find(|c| c.id == into).unwrap();
    assert_eq!((a.minutes, c.name.as_str(), c.color.as_str()), (30, "Oficina", "danger"));
    nb.cal_forget(id).unwrap();
    assert!(nb.cal_links().unwrap().accounts.is_empty() && nb.calendars().unwrap().iter().all(|c| c.own));
    assert!(vault.0.lock().unwrap().iter().all(|(k, _)| !k.contains("acc_")), "nothing of it is left");
}

#[test]
fn a_calendar_at_an_address() {
    let dir = tempfile::tempdir().unwrap();
    let (folio, _) = phone(dir.path());
    let nb = folio.create_notebook("Casa".into()).unwrap();
    let at = format!("{}/fiestas.ics", Arc::new(Dav::default()).start());
    assert!(nb.cal_look(String::new()).is_err() && nb.cal_look("ftp://x".into()).is_err());
    assert!(nb.cal_look(at.replace("fiestas", "otras")).is_err());
    let look = nb.cal_look(at.clone()).unwrap();
    assert_eq!((look.name.as_str(), look.events.as_str()), ("Fiestas", "1 evento"));
    let id = nb.cal_subscribe(look.clone(), 60).unwrap();
    let e = nb.events("2027-03-15".into(), "2027-03-16".into()).unwrap().remove(0);
    assert!(e.title == "San Leandro" && e.all_day && !e.changes);
    assert!(nb.cal_look(at).is_err() && nb.cal_subscribe(look, 60).is_err(), "it is here already");
    let s = nb.cal_links().unwrap().subs.remove(0);
    assert_eq!((s.health, s.minutes), (CalHealth::Good, 60));
    nb.cal_unsubscribe(id).unwrap();
    assert!(nb.events("2027-03-15".into(), "2027-03-16".into()).unwrap().is_empty());
}

#[test]
fn signing_in_on_the_page_of_the_service_can_be_left() {
    let dir = tempfile::tempdir().unwrap();
    let (folio, _) = phone(dir.path());
    let nb = folio.create_notebook("Casa".into()).unwrap();
    assert!(nb.cal_links().unwrap().kinds.iter().any(|k| k.id == "microsoft" && k.browser));
    let s = nb.clone().cal_browser("microsoft".into(), None).unwrap();
    assert!(s.address().starts_with("https://") && s.address().contains("code_challenge="));
    let there = s.clone();
    let t = std::thread::spawn(move || there.finish().unwrap());
    std::thread::sleep(std::time::Duration::from_millis(100));
    s.stop();
    assert!(matches!(t.join().unwrap(), CalSigned::Stopped));
    assert!(nb.cal_browser("caldav".into(), None).is_err());
}
