//! A server of one's own (`folio-cloud home`, docs/FOLIO_CLOUD_PROPIO.md), as the page and Folio find it. Passwords
//! are made at run time. The certificate of Let's Encrypt is tried by hand (docs/FOLIO_CLOUD_DESARROLLO.md).

use std::io::{BufRead as _, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use folio_cloud::admin::{Access, ROUTES};
use folio_cloud_proto::crypto::{hex, random};
use serde_json::{Value, json};

struct Home {
    child: Child,
    folio: String,
    panel: String,
    cookie: Option<String>,
    /// What Docker would keep as its log.
    said: Arc<Mutex<Vec<String>>>,
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn new_password() -> String {
    hex(&random::<12>()[..])
}

fn agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().disable_verification(true).build();
    ureq::Agent::config_builder().http_status_as_error(false).tls_config(tls).timeout_global(Some(Duration::from_secs(20))).build().into()
}

impl Home {
    fn start(data: &Path, backups: &Path) -> Home {
        Home::start_as("home", data, backups)
    }

    fn start_as(edition: &str, data: &Path, backups: &Path) -> Home {
        let mut child = Command::new(env!("CARGO_BIN_EXE_folio-cloud"))
            .args([edition, "--listen", "127.0.0.1:0", "--admin-listen", "127.0.0.1:0", "--data-dir"])
            .arg(data)
            .arg("--backup-dir")
            .arg(backups)
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut panel = String::new();
        let folio = loop {
            let l = lines.next().expect("it starts").unwrap();
            if let Some(a) = l.strip_prefix("administration panel at ") {
                panel = a.trim().replace("localhost", "127.0.0.1");
            }
            if let Some(a) = l.strip_prefix("listening on ") {
                break a.trim().to_string();
            }
        };
        let said = Arc::new(Mutex::new(Vec::new()));
        let to = said.clone();
        std::thread::spawn(move || lines.map_while(Result::ok).for_each(|l| to.lock().unwrap().push(l)));
        Home { child, folio, panel, cookie: None, said }
    }

    fn raw(&mut self, method: &str, path: &str, body: Value, headers: &[(&str, &str)]) -> (u16, Vec<u8>) {
        let mut r = ureq::http::Request::builder().method(method).uri(format!("{}{path}", self.panel));
        for (k, v) in headers {
            r = r.header(*k, *v);
        }
        if let Some(c) = &self.cookie {
            r = r.header("Cookie", c);
        }
        let r = if matches!(method, "GET" | "DELETE") { agent().run(r.body(()).unwrap()) } else { agent().run(r.body(body.to_string()).unwrap()) };
        let Ok(r) = r else { return (0, Vec::new()) };
        if let Some(c) = r.headers().get("set-cookie") {
            self.cookie = Some(c.to_str().unwrap().split(';').next().unwrap().into());
        }
        (r.status().as_u16(), r.into_body().read_to_vec().unwrap())
    }

    fn call(&mut self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let origin = self.panel.clone();
        let (s, b) = self.raw(method, path, body, &[("Origin", &origin), ("Content-Type", "application/json")]);
        (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    #[track_caller]
    fn ok(&mut self, method: &str, path: &str, body: Value) -> Value {
        let (s, v) = self.call(method, path, body);
        assert_eq!(s, 200, "{method} {path}: {v}");
        v
    }

    #[track_caller]
    fn no(&mut self, method: &str, path: &str, body: Value, code: &str) {
        let (s, v) = self.call(method, path, body);
        assert!(s >= 400 && v["code"] == code, "{method} {path}: {s} {v}, not {code}");
    }

    /// After something that starts it again.
    fn back(&mut self) -> Value {
        std::thread::sleep(Duration::from_millis(400));
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let (s, v) = self.call("GET", "/api/state", Value::Null);
            if s == 200 {
                return v;
            }
            assert!(Instant::now() < until, "it does not come back");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn status(&self, scheme: &str) -> Option<Value> {
        let r = agent().get(format!("{scheme}://{}/status", self.folio)).call().ok()?;
        serde_json::from_str(&r.into_body().read_to_string().ok()?).ok()
    }
}

#[test]
fn from_nothing_to_a_server_of_ones_own() {
    let (data, copies) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut h = Home::start(data.path(), copies.path());
    let st = h.ok("GET", "/api/state", Value::Null);
    assert_eq!([&st["edition"], &st["password"], &st["ready"], &st["signed_in"]], [&json!("own"), &json!(false), &json!(false), &json!(false)]);
    assert_eq!(h.ok("GET", "/api/own/restorable", Value::Null), json!({ "list": [] }));

    // Nothing else is open before there is a password, nor Folio's own ways in, ever.
    for (m, p, a) in ROUTES.iter().filter(|r| r.1.starts_with("/api/")) {
        let path = p.replace("{id}", "x");
        let (s, _) = h.call(m, &path, json!({}));
        let own = path.starts_with("/api/own");
        match a {
            Access::Open => assert!(if own || path == "/api/state" { s != 404 } else { s == 404 }, "{m} {path}: {s}"),
            _ => assert!(s == 401 || (!own && s == 404), "{m} {path}: {s}"),
        }
    }

    let pw = new_password();
    h.no("POST", "/api/own/password", json!({ "password": "short" }), "bad");
    h.ok("POST", "/api/own/password", json!({ "password": pw }));
    assert!(h.cookie.is_some());
    // Whoever comes later is not the owner.
    let mut other = Home { child: Command::new("true").spawn().unwrap(), folio: h.folio.clone(), panel: h.panel.clone(), cookie: None, said: Default::default() };
    other.no("POST", "/api/own/password", json!({ "password": new_password() }), "conflict");
    other.no("GET", "/api/own/restorable", Value::Null, "conflict");
    other.no("POST", "/api/own/restore", json!({ "id": "x" }), "conflict");
    assert_eq!(other.call("GET", "/api/own", Value::Null).0, 401);

    let v = h.ok("GET", "/api/own", Value::Null);
    assert!(v["settings"]["space_max"].as_u64().unwrap() >= 1_000_000_000 && v["settings"].get("ready").is_none());
    assert!(v["settings"]["mail"].get("password").is_none() && v["settings"]["mail"]["has_password"] == json!(false));
    assert_eq!([&v["seats"], &v["people"], &v["backup"]["folder"], &v["backup"]["same_disk"]], [&json!(6), &json!(0), &json!(true), &json!(true)]);
    let connect = v["address"]["connect"].as_str().unwrap().to_string();
    let (addr, print) = folio_cloud_proto::pin::split_address(&connect).unwrap();
    assert_eq!((addr, print.as_deref()), (h.folio.as_str(), v["address"]["fingerprint"].as_str()));

    // Everything with https; without it, only this computer (Docker's check).
    assert_eq!(h.status("https").unwrap()["service"], "folio-cloud");
    assert!(h.status("http").is_some());

    // The wizard changes what it wants, a field at a time, and the key is there to take.
    let v = h.ok("PUT", "/api/own", json!({ "name": "Casa", "backup": { "keep": 7 }, "history_days": 7 }));
    assert_eq!([&v["settings"]["name"], &v["settings"]["backup"]["keep"], &v["settings"]["backup"]["hour"]], [&json!("Casa"), &json!(7), &json!(4)]);
    for bad in [json!({ "nothing": 1 }), json!({ "ready": true }), json!({ "name": "" }), json!({ "way": "domain", "domain": "no" }), json!([]), json!({ "backup": 3 })] {
        h.no("PUT", "/api/own", bad, "bad");
    }
    let origin = h.panel.clone();
    let (s, key) = h.raw("GET", "/api/own/key", Value::Null, &[("Origin", &origin)]);
    assert!(s == 200 && key == std::fs::read(data.path().join("server-setup.key")).unwrap());
    assert_eq!(h.ok("POST", "/api/own/finish", json!({}))["settings"]["name"], "Casa");
    assert_eq!(h.ok("GET", "/api/state", Value::Null)["ready"], true);

    // From now on what deletes, and the key, ask for the password.
    h.ok("PUT", "/api/own", json!({ "history_days": 30 }));
    h.no("GET", "/api/own/key", Value::Null, "confirm");
    h.no("PUT", "/api/own", json!({ "history_days": 7 }), "confirm");
    h.no("PUT", "/api/own", json!({ "books": false }), "confirm");
    assert_eq!(h.ok("GET", "/api/own", Value::Null)["settings"]["history_days"], 30);
    h.no("POST", "/api/own/confirm", json!({ "password": new_password() }), "refused");
    h.ok("POST", "/api/own/confirm", json!({ "password": pw }));
    assert_eq!(h.ok("PUT", "/api/own", json!({ "history_days": 7 }))["settings"]["history_days"], 7);
    h.no("PUT", "/api/own", json!({ "books": false }), "confirm");

    // Six people, counting the invitations.
    let mails: Vec<String> = (0..7).map(|i| format!("p{i}@example.test")).collect();
    h.no("POST", "/api/invites", json!({ "emails": mails, "lang": "es" }), "full");
    h.ok("POST", "/api/invites", json!({ "emails": mails[..6], "lang": "es" }));
    h.no("POST", "/api/invites", json!({ "emails": mails[6..], "lang": "es" }), "full");

    // Without mail, a code to sign in is read in the panel.
    let base = format!("https://{connect}");
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(folio_sync::account::request_code(&base, &mails[0])).unwrap();
    let codes = h.ok("GET", "/api/own/codes", Value::Null);
    assert_eq!([&codes["codes"][0]["email"], &codes["codes"].as_array().unwrap().len().into()], [&json!(mails[0]), &json!(1)]);

    // With it Folio makes an account, over the pinned HTTPS alone, and its notebooks' socket too.
    let (place, code) = (tempfile::tempdir().unwrap(), codes["codes"][0]["code"].as_str().unwrap().to_string());
    let secrets = std::sync::Arc::new(folio_sync::secrets::FileSecrets::in_data_dir(place.path()));
    let at = folio_sync::account::Place { data_dir: place.path().into(), secrets };
    let (acc, _) = rt.block_on(folio_sync::account::create_account(&base, &mails[0], &code, new_password().as_bytes(), false, &at, "PC")).unwrap();
    let t = folio_sync::WsTransport::new(&base, &acc.session);
    assert!(rt.block_on(t.session_valid()).unwrap());
    assert!(rt.block_on(folio_sync::Transport::connect(&t)).is_ok());
    assert_eq!(h.ok("GET", "/api/own", Value::Null)["people"], 6, "an invitation used is not another person");
    // Another server in its place is not it.
    let wrong = format!("https://{addr}#AAAA-AAAA-AAAA-AAAA");
    for bad in [wrong.as_str(), &format!("https://{addr}"), &format!("https://{addr}#nonsense")] {
        assert!(rt.block_on(folio_sync::account::request_code(bad, &mails[1])).is_err(), "{bad}");
        assert!(rt.block_on(folio_sync::manage::probe_server(bad)).is_err(), "{bad}");
        assert!(rt.block_on(folio_sync::Transport::connect(&folio_sync::WsTransport::new(bad, &acc.session))).is_err(), "{bad}");
    }
    rt.block_on(folio_sync::manage::probe_server(&base)).unwrap();

    // Changing the way in starts it again, on the same ports and with the same fingerprint.
    let v = h.ok("PUT", "/api/own", json!({ "way": "proxy", "domain": " Folio.Example.org. " }));
    assert_eq!([&v["restarting"], &v["address"]["connect"]], [&json!(true), &json!("folio.example.org")]);
    assert_eq!(h.back()["signed_in"], true);
    assert!(h.status("https").is_none() && h.status("http").is_some());
    h.ok("PUT", "/api/own", json!({ "way": "home" }));
    h.back();
    assert_eq!(h.ok("GET", "/api/own", Value::Null)["address"]["connect"], json!(connect));
    assert!(h.status("https").is_some());

    let (s, text) = h.raw("GET", "/api/own/diagnostics", Value::Null, &[("Origin", &origin)]);
    let text = String::from_utf8(text).unwrap();
    assert!(s == 200 && text.contains("accounts 1") && !text.contains("example.test") && !text.contains("Casa"), "{text}");
}

#[test]
fn the_panel_is_only_for_who_knows_the_password() {
    let (data, copies) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut h = Home::start(data.path(), copies.path());
    let (pw, new) = (new_password(), new_password());

    // A page of the internet whose name leads here, and one that sends from elsewhere.
    let origin = h.panel.clone();
    for (host, from) in [("evil.example.com:23651", "http://evil.example.com:23651"), ("", "http://evil.example.com"), ("", "null")] {
        let mut hs = vec![("Origin", from), ("Content-Type", "application/json")];
        if !host.is_empty() {
            hs.push(("Host", host));
        }
        let (s, b) = h.raw("POST", "/api/own/password", json!({ "password": pw }), &hs);
        assert!(s >= 400, "{host} {from}: {s} {}", String::from_utf8_lossy(&b));
    }
    assert!(h.raw("POST", "/api/own/password", json!({ "password": pw }), &[("Origin", &origin), ("Content-Type", "text/plain")]).0 >= 400);

    h.ok("POST", "/api/own/password", json!({ "password": pw }));
    let mine = h.cookie.take();
    h.ok("POST", "/api/own/login", json!({ "password": pw }));
    assert!(h.cookie.is_some() && h.cookie != mine);
    h.no("POST", "/api/own/change-password", json!({ "old": new, "password": new }), "refused");
    h.ok("POST", "/api/own/change-password", json!({ "old": pw, "password": new }));
    // The other session ended.
    let here = std::mem::replace(&mut h.cookie, mine);
    assert_eq!(h.call("GET", "/api/own", Value::Null).0, 401);
    h.cookie = here;
    assert_eq!(h.ok("GET", "/api/own", Value::Null)["sessions"], 1);

    h.cookie = None;
    for _ in 0..5 {
        h.no("POST", "/api/own/login", json!({ "password": pw }), "refused");
    }
    h.no("POST", "/api/own/login", json!({ "password": new }), "wait");
}

#[test]
fn a_backup_makes_the_same_server_somewhere_else() {
    let dirs: Vec<_> = (0..3).map(|_| tempfile::tempdir().unwrap()).collect();
    let copies = tempfile::tempdir().unwrap();
    let pw = new_password();
    let (key, print) = {
        let mut h = Home::start(dirs[0].path(), copies.path());
        h.ok("POST", "/api/own/password", json!({ "password": pw }));
        h.ok("PUT", "/api/own", json!({ "name": "Casa" }));
        h.ok("POST", "/api/own/finish", json!({}));
        assert!(matches!(h.call("POST", "/api/backups", json!({})).0, 200 | 409));
        let until = Instant::now() + Duration::from_secs(30);
        while h.ok("GET", "/api/own", Value::Null)["backup"]["last"].is_null() {
            assert!(Instant::now() < until, "no backup");
            std::thread::sleep(Duration::from_millis(100));
        }
        let print = h.ok("GET", "/api/own", Value::Null)["address"]["fingerprint"].clone();
        (hex(&std::fs::read(dirs[0].path().join("server-setup.key")).unwrap()), print)
    };

    let mut h = Home::start(dirs[1].path(), copies.path());
    let other = hex(&std::fs::read(dirs[1].path().join("server-setup.key")).unwrap());
    let l = h.ok("GET", "/api/own/restorable", Value::Null);
    let id = l["list"][0]["id"].clone();
    h.no("POST", "/api/own/restore", json!({ "id": id }), "need_key");
    h.no("POST", "/api/own/restore", json!({ "id": id, "key": other }), "wrong_key");
    h.no("POST", "/api/own/restore", json!({ "id": id, "key": "00" }), "wrong_key");
    assert!(h.call("POST", "/api/own/restore", json!({ "id": "../x" })).0 >= 400);
    assert_eq!(h.ok("GET", "/api/state", Value::Null)["password"], false);
    h.ok("POST", "/api/own/restore", json!({ "id": id, "key": key }));
    let st = h.back();
    assert_eq!([&st["ready"], &st["host"], &st["signed_in"]], [&json!(true), &json!("Casa"), &json!(false)]);
    h.ok("POST", "/api/own/login", json!({ "password": pw }));
    assert_eq!(h.ok("GET", "/api/own", Value::Null)["address"]["fingerprint"], print);

    // Without the key, another fingerprint.
    let mut h = Home::start(dirs[2].path(), copies.path());
    h.ok("POST", "/api/own/restore", json!({ "id": id, "without_key": true }));
    h.back();
    h.ok("POST", "/api/own/login", json!({ "password": pw }));
    assert_ne!(h.ok("GET", "/api/own", Value::Null)["address"]["fingerprint"], print);
}

#[test]
fn a_forgotten_password_is_changed_with_the_code_of_the_log() {
    let (data, copies) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut h = Home::start(data.path(), copies.path());
    let (old, new) = (new_password(), new_password());
    h.no("POST", "/api/own/forgot", json!({}), "conflict");
    h.ok("POST", "/api/own/password", json!({ "password": old }));
    let mine = h.cookie.take();
    let codes = |h: &Home| -> Vec<String> {
        std::thread::sleep(Duration::from_millis(200));
        h.said.lock().unwrap().iter().filter(|l| l.contains("15 minutes")).map(|l| l.rsplit(' ').next().unwrap().to_string()).collect()
    };
    h.no("POST", "/api/own/forgot/finish", json!({ "code": "AAAA-AAAA", "password": new }), "code_gone");
    h.ok("POST", "/api/own/forgot", json!({}));
    h.ok("POST", "/api/own/forgot", json!({}));
    let first = codes(&h);
    assert_eq!(first.len(), 1, "asked for twice, it is the same");
    for _ in 0..5 {
        h.no("POST", "/api/own/forgot/finish", json!({ "code": "AAAA-AAAA", "password": new }), "wrong_code");
    }
    h.no("POST", "/api/own/forgot/finish", json!({ "code": first[0], "password": new }), "code_gone");
    h.ok("POST", "/api/own/forgot", json!({}));
    let code = codes(&h).pop().unwrap();
    assert_ne!(code, first[0]);
    h.no("POST", "/api/own/forgot/finish", json!({ "code": code, "password": "short" }), "bad");
    h.ok("POST", "/api/own/forgot/finish", json!({ "code": code.to_lowercase().replace('-', " "), "password": new }));
    assert_eq!(h.call("GET", "/api/own", Value::Null).0, 200);
    // Whoever was in is out, the code is spent, and only the new one is good.
    h.cookie = mine;
    assert_eq!(h.call("GET", "/api/own", Value::Null).0, 401);
    h.no("POST", "/api/own/forgot/finish", json!({ "code": code, "password": old }), "code_gone");
    h.no("POST", "/api/own/login", json!({ "password": old }), "refused");
    h.ok("POST", "/api/own/login", json!({ "password": new }));
}

#[test]
fn folio_finds_it_and_shows_the_code_of_its_panel() {
    use folio_sync::{AccountError, find};
    let (data, copies) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut h = Home::start(data.path(), copies.path());
    h.ok("POST", "/api/own/password", json!({ "password": new_password() }));
    let a = h.ok("GET", "/api/own", Value::Null)["address"].clone();
    let print = a["fingerprint"].as_str().unwrap().to_string();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let look = |t: &str| rt.block_on(find::look(t));

    // Just the address: Folio shows the code, to be compared.
    let f = look(&h.folio).unwrap();
    assert_eq!((f.confirm.as_deref(), f.address.as_str(), f.name.as_deref()), (Some(&*print), &*h.folio, Some("Folio")));
    assert_eq!(f.base, format!("https://{}#{print}", h.folio));
    // What it keeps is what the rest of Folio connects with.
    assert_eq!(rt.block_on(folio_sync::manage::probe_server(&f.base)).unwrap(), f.info);
    // The whole address of the panel already says it.
    assert_eq!(look(a["connect"].as_str().unwrap()).unwrap().confirm, None);
    // Another one's code is not taken.
    let other = if print.starts_with('A') { print.replacen('A', "B", 1) } else { format!("A{}", &print[1..]) };
    let e = look(&format!("{}#{other}", h.folio)).unwrap_err();
    assert!(matches!(e.downcast_ref(), Some(AccountError::Unproven)), "{e:#}");
    // Something that is not Folio.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap().to_string();
    std::thread::spawn(move || l.incoming().flatten().for_each(|mut c| drop(std::io::Write::write_all(&mut c, b"hello\r\n"))));
    assert_eq!(look(&at).unwrap_err().downcast_ref(), Some(&find::FindError::Other));
}

#[test]
fn folios_own_server_is_set_up_the_same_way_and_keeps_its_plans() {
    let (data, copies) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    {
        let mut h = Home::start_as("public", data.path(), copies.path());
        let st = h.ok("GET", "/api/state", Value::Null);
        assert_eq!([&st["edition"], &st["password"], &st["ready"]], [&json!("folio"), &json!(false), &json!(false)]);
        assert_eq!(h.call("GET", "/api/plans", Value::Null).0, 401);
        h.ok("POST", "/api/own/password", json!({ "password": new_password() }));
        let plans = h.ok("GET", "/api/plans", Value::Null);
        // Passkeys need a name with a certificate: here a password opens it.
        assert_eq!(h.call("POST", "/api/login/start", json!({})).0, 404);
        assert_eq!(h.call("GET", "/api/settings", Value::Null).0, 404);
        let v = h.ok("GET", "/api/own", Value::Null);
        assert!(v["seats"].is_null() && v["settings"]["per_person"].is_null() && v["settings"]["way"] == "home", "{v}");
        h.no("PUT", "/api/own", json!({ "per_person": 1_000_000_000 }), "bad");
        h.ok("PUT", "/api/own", json!({ "space_max": 2_000_000_000u64, "name": "Folio" }));
        h.ok("POST", "/api/own/finish", json!({}));
        assert_eq!(h.ok("GET", "/api/plans", Value::Null), plans, "its plans are not the wizard's");
        // More people than a server of one's own has room for.
        let many: Vec<String> = (0..9).map(|i| format!("p{i}@example.org")).collect();
        assert_eq!(h.ok("POST", "/api/invites", json!({ "emails": many, "quiet": true }))["added"], 9);
        // Until there is mail, its panel has the codes too: of who is invited, and of nobody else.
        let connect = h.ok("GET", "/api/own", Value::Null)["address"]["connect"].as_str().unwrap().to_string();
        let rt = tokio::runtime::Runtime::new().unwrap();
        for who in [many[0].as_str(), "stranger@example.org"] {
            rt.block_on(folio_sync::account::request_code(&format!("https://{connect}"), who)).unwrap();
        }
        let codes = h.ok("GET", "/api/own/codes", Value::Null);
        assert_eq!([&codes["codes"][0]["email"], &codes["codes"].as_array().unwrap().len().into()], [&json!(many[0]), &json!(1)]);
        // Publishing asks for the password again, and so does the mail, which carries the codes.
        h.no("POST", "/api/plans/publish", json!({}), "confirm");
        h.no("PUT", "/api/own", json!({ "mail": { "from": "a@example.org" } }), "confirm");
        assert!(h.ok("GET", "/api/overview", Value::Null)["problems"].as_array().unwrap().contains(&json!("mail")));
        assert!(!h.ok("GET", "/api/own", Value::Null)["key_saved"].as_bool().unwrap());
    }
    // Started as one's own, it would write over the plans: it does not start.
    let out = Command::new(env!("CARGO_BIN_EXE_folio-cloud")).args(["home", "--listen", "127.0.0.1:0", "--admin-listen", "127.0.0.1:0", "--data-dir"]).arg(data.path()).arg("--backup-dir").arg(copies.path()).output().unwrap();
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("other kind of server"));
}
