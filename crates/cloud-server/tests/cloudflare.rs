//! The address of a server of one's own, set up by itself in Cloudflare (docs/FOLIO_CLOUD_PROPIO.md, «Con
//! Cloudflare»), against a small Cloudflare of its own and a `cloudflared` that is a script. Nothing leaves this
//! computer, but the name of a test domain that does not exist.
#![cfg(unix)]

#[path = "common/home.rs"]
mod harness;

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use folio_cloud_proto::crypto::{hex, random};
use harness::{Home, new_password};
use serde_json::{Value, json};

const NAME: &str = "folio.casa.test";

#[derive(Default)]
struct World {
    token: String,
    tunnel_token: String,
    /// What the token may do besides seeing the zone.
    may: Vec<&'static str>,
    ip: String,
    records: Vec<Value>,
    tunnel: Option<Value>,
    ways_in: Value,
    n: u32,
    /// `GET /x` of everything asked.
    asked: Vec<String>,
}

/// Cloudflare's API, its DNS over HTTPS and its «what is my address», in one port.
struct Fake {
    at: String,
    world: Arc<Mutex<World>>,
    dir: tempfile::TempDir,
}

impl Fake {
    fn start() -> Fake {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        let world = Arc::new(Mutex::new(World { token: hex(&random::<20>()[..]), tunnel_token: hex(&random::<20>()[..]), may: vec!["dns", "tunnel"], ip: "203.0.113.4".into(), ..Default::default() }));
        let dir = tempfile::tempdir().unwrap();
        let runs = dir.path().join("runs");
        let w = world.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let (w, runs) = (w.clone(), runs.clone());
                std::thread::spawn(move || answer(s, &w, &runs));
            }
        });
        // It writes when it starts and ends, and tells its token as a careless program would. Left alone, it ends at the
        // next thing it says, as the real one.
        let p = dir.path().join("cloudflared");
        std::fs::write(
            &p,
            "#!/bin/sh\nd=$(dirname \"$0\")\necho \"start $* $TUNNEL_TOKEN\" >> \"$d/runs\"\necho \"2026-12-23T10:00:00Z ERR using $TUNNEL_TOKEN for folio.casa.test now\" >&2\ntrap 'echo stop >> \"$d/runs\"; exit 0' TERM\nwhile :; do sleep 0.1; echo INF >&2; done\n",
        )
        .unwrap();
        // Run by root, the server gives it up, and the script writes here.
        for (f, mode) in [(p.as_path(), 0o755), (dir.path(), 0o777)] {
            std::fs::set_permissions(f, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
        }
        Fake { at, world, dir }
    }

    fn w(&self) -> std::sync::MutexGuard<'_, World> {
        self.world.lock().unwrap()
    }

    fn args(&self) -> Vec<String> {
        let a = &self.at;
        [("--cloudflare-api", format!("{a}/api")), ("--cloudflare-dns", format!("{a}/dns")), ("--cloudflare-ip", format!("{a}/trace")), ("--cloudflare-every-secs", "1".into()), ("--cloudflared", self.dir.path().join("cloudflared").display().to_string())]
            .into_iter()
            .flat_map(|(k, v)| [k.to_string(), v])
            .collect()
    }

    fn runs(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.path().join("runs")).unwrap_or_default().lines().map(str::to_string).collect()
    }
}

fn answer(mut s: TcpStream, w: &Mutex<World>, runs: &Path) -> Option<()> {
    let mut r = BufReader::new(s.try_clone().ok()?);
    let mut first = String::new();
    r.read_line(&mut first).ok()?;
    let (mut len, mut auth) = (0usize, String::new());
    loop {
        let mut l = String::new();
        r.read_line(&mut l).ok()?;
        let Some((k, v)) = l.trim().split_once(':') else { break };
        match k.to_ascii_lowercase().as_str() {
            "content-length" => len = v.trim().parse().ok()?,
            "authorization" => auth = v.trim().trim_start_matches("Bearer ").into(),
            _ => {}
        }
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body).ok()?;
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let mut p = first.split_whitespace();
    let (method, path) = (p.next()?, p.next()?);
    let (status, text) = if path == "/trace" {
        (200, format!("fl=1\nip={}\nts=1\n", w.lock().unwrap().ip))
    } else if let Some(q) = path.strip_prefix("/dns?name=") {
        (200, dns(q.strip_suffix("&type=NS")?))
    } else {
        let mut w = w.lock().unwrap();
        w.asked.push(format!("{method} {path}"));
        let up = std::fs::read_to_string(runs).unwrap_or_default().lines().last().is_some_and(|l| l.starts_with("start"));
        let (s, v) = api(&mut w, method, path.strip_prefix("/api")?, &auth, body, up);
        (s, if s == 200 { json!({ "success": true, "errors": [], "result": v }) } else { json!({ "success": false, "errors": [v], "result": null }) }.to_string())
    };
    write!(s, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len()).ok()
}

fn dns(name: &str) -> String {
    let ns = |all: &[&str]| all.iter().map(|d| json!({ "name": name, "type": 2, "TTL": 300, "data": d })).collect::<Vec<_>>();
    let a = match name {
        "casa.test" => ns(&["ada.ns.cloudflare.com.", "bob.ns.cloudflare.com."]),
        "otra.test" => ns(&["ns1.example.net."]),
        "lejos.test" => ns(&["ada.ns.cloudflare.com."]),
        // An alias of something that is there.
        "alias.otra.test" => vec![json!({ "name": name, "type": 5, "data": "casa.test." }), json!({ "name": "casa.test", "type": 2, "data": "ada.ns.cloudflare.com." })],
        _ => vec![],
    };
    json!({ "Status": 0, "Answer": a }).to_string()
}

fn api(w: &mut World, method: &str, path: &str, auth: &str, body: Value, up: bool) -> (u16, Value) {
    const TUNNELS: &str = "/accounts/acc1/cfd_tunnel";
    let no = |s: u16, code: i64, m: &str| (s, json!({ "code": code, "message": m }));
    if auth != w.token {
        return if path == "/user/tokens/verify" { no(401, 1000, "Invalid API Token") } else { no(403, 9109, "Invalid access token") };
    }
    let need = if path.contains("/dns_records") { "dns" } else if path.starts_with("/accounts") { "tunnel" } else { "" };
    if !need.is_empty() && !w.may.contains(&need) {
        return no(403, 10000, "Authentication error");
    }
    let (p, q) = path.split_once('?').unwrap_or((path, ""));
    w.n += 1;
    let new = format!("id{}", w.n);
    match (method, p) {
        ("GET", "/user/tokens/verify") => (200, json!({ "status": "active" })),
        ("GET", "/zones") if q == "name=casa.test" => (200, json!([{ "id": "zone1", "name": "casa.test", "status": "active", "account": { "id": "acc1" } }])),
        ("GET", "/zones") => (200, json!([])),
        ("GET", "/zones/zone1/dns_records") => (200, w.records.iter().filter(|r| q == format!("name={}", r["name"].as_str().unwrap())).cloned().collect()),
        ("POST", "/zones/zone1/dns_records") => {
            // As Cloudflare does: one or the other.
            if w.records.iter().any(|r| r["name"] == body["name"] && r["type"] != "TXT" && (r["type"] == "CNAME" || body["type"] == "CNAME")) {
                return no(400, 81053, "An A, AAAA, or CNAME record with that host already exists.");
            }
            let mut r = body;
            r["id"] = json!(new);
            w.records.push(r.clone());
            (200, r)
        }
        ("GET", TUNNELS) => (200, w.tunnel.iter().filter(|t| q == format!("name={}&is_deleted=false", t["name"].as_str().unwrap())).cloned().collect()),
        ("POST", TUNNELS) => {
            assert_eq!(body["config_src"], "cloudflare");
            w.tunnel = Some(json!({ "id": new, "name": body["name"] }));
            (200, json!({ "id": new, "name": body["name"], "token": w.tunnel_token }))
        }
        _ => {
            if let Some(i) = p.strip_prefix("/zones/zone1/dns_records/") {
                let Some(at) = w.records.iter().position(|r| r["id"] == i) else { return no(404, 81044, "Record does not exist.") };
                if method == "DELETE" {
                    return (200, json!({ "id": w.records.remove(at)["id"] }));
                }
                assert_eq!(method, "PATCH");
                for (k, v) in body.as_object().unwrap() {
                    w.records[at][k] = v.clone();
                }
                return (200, w.records[at].clone());
            }
            let Some((i, rest)) = p.strip_prefix(TUNNELS).and_then(|p| p.strip_prefix('/')).map(|p| p.split_once('/').unwrap_or((p, ""))) else { return no(404, 7003, "No route") };
            if w.tunnel.as_ref().is_none_or(|t| t["id"] != i) {
                return no(404, 1003, "Tunnel not found");
            }
            match (method, rest) {
                ("GET", "") => (200, json!({ "id": i, "status": if up { "healthy" } else { "inactive" } })),
                ("GET", "token") => (200, json!(w.tunnel_token)),
                ("PUT", "configurations") => {
                    w.ways_in = body["config"]["ingress"].clone();
                    (200, json!({}))
                }
                ("DELETE", "connections") => (200, json!({})),
                ("DELETE", "") if up => no(400, 1022, "The tunnel has active connections"),
                ("DELETE", "") => {
                    w.tunnel = None;
                    (200, json!({}))
                }
                _ => no(405, 1, "?"),
            }
        }
    }
}

#[track_caller]
fn until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !f() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Not in any file of the server but its database, nor in what it printed.
fn never_told(h: &Home, data: &Path, secrets: &[&str]) {
    let mut n = 0;
    let mut dirs = vec![data.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                dirs.push(p);
            } else if !p.file_name().unwrap().to_string_lossy().starts_with("folio-cloud.db") {
                n += 1;
                let t = String::from_utf8_lossy(&std::fs::read(&p).unwrap()).into_owned();
                assert!(!secrets.iter().any(|s| t.contains(s)), "{}: {t}", p.display());
            }
        }
    }
    assert!(n > 0, "there is a log");
    assert!(!h.said.lock().unwrap().iter().any(|l| secrets.iter().any(|s| l.contains(s))));
}

struct Place {
    data: tempfile::TempDir,
    copies: tempfile::TempDir,
    password: String,
}

fn place() -> Place {
    Place { data: tempfile::tempdir().unwrap(), copies: tempfile::tempdir().unwrap(), password: new_password() }
}

fn server(f: &Fake, p: &Place) -> Home {
    let mut h = Home::start_with("home", p.data.path(), p.copies.path(), &f.args());
    h.ok("POST", "/api/own/password", json!({ "password": p.password }));
    h
}

fn cf(h: &mut Home) -> Value {
    h.ok("GET", "/api/own", Value::Null)["address"]["cloudflare"].clone()
}

#[test]
fn it_sees_by_itself_whether_a_name_is_on_cloudflare() {
    let (f, p) = (Fake::start(), place());
    let mut h = server(&f, &p);
    let mut look = |d: &str| h.ok("POST", "/api/own/cloudflare/look", json!({ "domain": d }));
    let v = look(" Folio.Casa.test. ");
    assert_eq!([&v["cloudflare"], &v["zone"], &v["shallow"], &v["program"]], [&json!(true), &json!("casa.test"), &json!(true), &json!(true)]);
    assert!(v["token_page"].as_str().unwrap().starts_with("https://dash.cloudflare.com/profile/api-tokens?"));
    assert_eq!(look("a.folio.casa.test")["shallow"], false);
    for no in ["folio.otra.test", "alias.otra.test", "nadie.test", "nonsense", "192.168.1.2", "a.b/../c"] {
        assert_eq!(look(no), json!({ "cloudflare": false }), "{no}");
    }
    assert!(f.w().asked.is_empty(), "Cloudflare's API is not asked without a token");
}

#[test]
fn a_tunnel_from_nothing_to_nothing() {
    let (f, p) = (Fake::start(), place());
    let mut h = server(&f, &p);
    let token = f.w().token.clone();
    let inside = f.w().tunnel_token.clone();
    f.w().records.push(json!({ "id": "txt", "type": "TXT", "name": NAME, "content": "mine", "comment": null }));
    f.w().records.push(json!({ "id": "www", "type": "A", "name": "www.casa.test", "content": "192.0.2.1", "comment": null }));

    // One level more has no certificate in Cloudflare; and a tunnel is not made by saying so.
    h.no("POST", "/api/own/cloudflare", json!({ "by": "tunnel", "domain": "a.folio.casa.test", "token": token }), "cf_deep");
    h.no("PUT", "/api/own", json!({ "way": "tunnel", "domain": NAME }), "bad");
    let v = h.ok("POST", "/api/own/cloudflare", json!({ "by": "tunnel", "domain": NAME, "token": format!(" {token}\n") }));
    assert_eq!([&v["restarting"], &v["settings"]["way"], &v["address"]["connect"]], [&json!(true), &json!("tunnel"), &json!(NAME)]);
    assert!(!v.to_string().contains(&token) && !v.to_string().contains(&inside));
    assert_eq!(h.back()["signed_in"], true);

    // The name leads to the tunnel, the tunnel to Folio's port, and nothing to the panel's.
    let t = f.w().tunnel.clone().unwrap();
    let all = f.w().records.clone();
    let r = all.iter().find(|r| r["type"] == "CNAME").unwrap();
    assert_eq!([&r["name"], &r["content"], &r["proxied"]], [&json!(NAME), &json!(format!("{}.cfargotunnel.com", t["id"].as_str().unwrap())), &json!(true)]);
    assert_eq!(all.len(), 3);
    assert_eq!(f.w().ways_in, json!([{ "hostname": NAME, "service": format!("http://{}", h.folio), "originRequest": {} }, { "service": "http_status:404" }]));
    until("the program starts", || !f.runs().is_empty());
    assert_eq!(f.runs(), [format!("start tunnel run {inside}")]);
    let v = h.ok("POST", "/api/own/check-address", json!({ "way": "tunnel", "domain": NAME }));
    assert_eq!([&v["tunnel"], &v["reach"]], [&json!(true), &Value::Null]);

    // What the tunnel brings comes without https, from this computer; the house still comes in with its own.
    assert_eq!(h.status("http").unwrap()["service"], "folio-cloud");
    assert_eq!(h.status("https").unwrap()["service"], "folio-cloud");
    // Limits are per person and not one for all the tunnel.
    let ask = |who: &str| {
        let r = harness::agent().post(format!("http://{}/auth/passkey/login/start", h.folio)).header("cf-connecting-ip", who).header("content-type", "application/json").send("{}").unwrap();
        r.status().as_u16()
    };
    let mut n = 0;
    while ask("198.51.100.7") != 429 {
        n += 1;
        assert!(n < 500, "no limit");
    }
    assert_ne!(ask("198.51.100.8"), 429);
    // The panel is not for whoever comes through it.
    let origin = h.panel.clone();
    let host = format!("{NAME}:{}", h.panel.rsplit(':').next().unwrap());
    for path in ["/", "/api/state", "/api/own"] {
        assert_eq!(h.raw("GET", path, Value::Null, &[("Origin", &origin), ("Host", &host), ("CF-Connecting-IP", "198.51.100.7")]).0, 403, "{path}");
    }
    for path in ["/", "/api/state", "/api/own"] {
        let r = harness::agent().get(format!("http://{}{path}", h.folio)).header("host", NAME).header("cf-connecting-ip", "198.51.100.7").config().max_redirects(0).build().call().unwrap();
        let s = r.status().as_u16();
        assert!(s == 404 || (path == "/" && s < 300), "{path}: {s}");
        assert!(r.headers().get("location").is_none());
    }

    // Started again, everything is as it was, and what was changed there is put right.
    f.w().ways_in = Value::Null;
    drop(h);
    let mut h = Home::start_with("home", p.data.path(), p.copies.path(), &f.args());
    until("the ways in are put back", || !f.w().ways_in.is_null());
    assert_eq!(f.w().ways_in[0]["service"], format!("http://{}", h.folio));
    h.ok("POST", "/api/own/login", json!({ "password": p.password }));
    let v = cf(&mut h);
    assert_eq!([&v["by"], &v["has_token"], &v["problem"]], [&json!("tunnel"), &json!(true), &Value::Null]);
    assert!(!v.to_string().contains(&token));
    until("the program runs", || f.runs().last().is_some_and(|l| l.starts_with("start")));

    // The pages may have a name of their own; with another, the last one goes away.
    let led = |f: &Fake, n: &str| f.w().records.iter().any(|r| r["type"] == "CNAME" && r["name"] == n) && f.w().ways_in.to_string().contains(n);
    h.no("PUT", "/api/own", json!({ "pages": NAME }), "bad");
    h.ok("PUT", "/api/own", json!({ "pages": "Paginas.casa.test" }));
    until("the pages' name", || led(&f, "paginas.casa.test") && led(&f, NAME));
    h.ok("PUT", "/api/own", json!({ "pages": "p.casa.test" }));
    until("the other one", || led(&f, "p.casa.test") && !f.w().records.iter().any(|r| r["name"] == "paginas.casa.test"));

    // Back home: what Folio made goes away, and only that.
    h.ok("PUT", "/api/own", json!({ "way": "home" }));
    h.back();
    until("the tunnel is removed", || f.w().tunnel.is_none());
    assert_eq!(f.runs().last().unwrap(), "stop");
    assert_eq!(f.w().records.iter().map(|r| r["id"].as_str().unwrap()).collect::<Vec<_>>(), ["txt", "www"]);
    assert_eq!(cf(&mut h)["by"], Value::Null);
    never_told(&h, p.data.path(), &[&token, &inside]);
}

#[test]
fn a_program_that_ends_is_started_again_and_ends_with_the_server() {
    let (f, p) = (Fake::start(), place());
    let mut h = server(&f, &p);
    let token = f.w().token.clone();
    // It tells its number, to be killed.
    let exe = f.dir.path().join("cloudflared");
    let t = std::fs::read_to_string(&exe).unwrap().replace("while :", "echo $$ > \"$d/pid\"\nwhile :");
    std::fs::write(&exe, t).unwrap();
    h.ok("POST", "/api/own/cloudflare", json!({ "by": "tunnel", "domain": NAME, "token": token }));
    h.back();
    let pid = || std::fs::read_to_string(f.dir.path().join("pid")).unwrap_or_default().trim().to_string();
    until("it starts", || !pid().is_empty());
    let first = pid();
    std::process::Command::new("kill").args(["-9", &first]).status().unwrap();
    until("it starts again", || pid() != first && !pid().is_empty());
    std::process::Command::new("kill").arg(h.child.id().to_string()).status().unwrap();
    until("the server ends", || h.child.try_wait().unwrap().is_some());
    assert_eq!(f.runs().last().unwrap(), "stop");
}

#[test]
fn straight_home_and_the_address_of_home_changes() {
    let (f, p) = (Fake::start(), place());
    let mut h = server(&f, &p);
    let token = f.w().token.clone();
    f.w().ip = "100.70.1.2".into();
    h.no("POST", "/api/own/cloudflare", json!({ "by": "direct", "domain": NAME, "token": token }), "cf_shared");
    f.w().ip = "203.0.113.4".into();
    let v = h.ok("POST", "/api/own/cloudflare", json!({ "by": "direct", "domain": NAME, "token": token }));
    assert_eq!([&v["restarting"], &v["settings"]["way"], &v["address"]["cloudflare"]["ip"]], [&json!(true), &json!("domain"), &json!("203.0.113.4")]);
    h.back();
    let r = f.w().records.clone();
    assert_eq!((r.len(), &r[0]["type"], &r[0]["content"], &r[0]["proxied"]), (1, &json!("A"), &json!("203.0.113.4"), &json!(false)));

    // Only when it changes is Cloudflare told.
    std::thread::sleep(Duration::from_millis(1500));
    f.w().asked.clear();
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(f.w().asked, Vec::<String>::new());
    f.w().ip = "203.0.113.99".into();
    until("the name follows", || f.w().records[0]["content"] == "203.0.113.99");
    until("the panel says it", || cf(&mut h)["ip"] == "203.0.113.99");
    f.w().ip = "10.0.0.7".into();
    until("the panel tells", || cf(&mut h)["problem"] == "cf_shared");
    assert_eq!(f.w().records[0]["content"], "203.0.113.99");
    f.w().ip = "203.0.113.99".into();
    until("it is over", || cf(&mut h)["problem"].is_null());

    // Now with a tunnel, the token it has and the same name: one takes the place of the other.
    h.ok("POST", "/api/own/cloudflare", json!({ "by": "tunnel", "domain": NAME }));
    h.back();
    assert_eq!(f.w().records.iter().map(|r| r["type"].clone()).collect::<Vec<_>>(), ["CNAME"]);
    // Another name, the same tunnel.
    h.ok("POST", "/api/own/cloudflare", json!({ "by": "tunnel", "domain": "casa.test" }));
    h.back();
    until("the last name goes", || f.w().records.len() == 1);
    assert_eq!(f.w().records[0]["name"], "casa.test");
    // And straight again: the tunnel goes, its record does not come back.
    h.ok("POST", "/api/own/cloudflare", json!({ "by": "direct", "domain": "casa.test" }));
    h.back();
    until("the tunnel goes", || f.w().tunnel.is_none());
    assert_eq!(f.w().records.iter().map(|r| (r["type"].clone(), r["name"].clone())).collect::<Vec<_>>(), [(json!("A"), json!("casa.test"))]);
    // From now on by hand.
    let v = h.ok("DELETE", "/api/own/cloudflare", Value::Null);
    assert_eq!([&v["settings"]["way"], &v["address"]["cloudflare"]["by"]], [&json!("domain"), &Value::Null]);
    until("its record goes", || f.w().records.is_empty());
    never_told(&h, p.data.path(), &[&token, "203.0.113"]);
}

#[test]
fn what_somebody_else_made_is_only_changed_if_they_say_so() {
    let (f, p) = (Fake::start(), place());
    let mut h = server(&f, &p);
    h.ok("POST", "/api/own/finish", json!({}));
    let token = f.w().token.clone();
    let theirs = json!({ "id": "old", "type": "A", "name": NAME, "content": "192.0.2.9", "proxied": true, "ttl": 1, "comment": "the shop" });
    f.w().records.push(theirs.clone());
    for by in ["tunnel", "direct"] {
        assert_eq!(h.ok("POST", "/api/own/cloudflare", json!({ "by": by, "domain": NAME, "token": token })), json!({ "there": { "type": "A", "content": "192.0.2.9" } }));
    }
    assert_eq!(f.w().records, [theirs]);
    assert!(f.w().tunnel.is_none() && cf(&mut h)["by"].is_null(), "nothing is made meanwhile");
    // The password again, as for whatever is lost.
    let yes = json!({ "by": "tunnel", "domain": NAME, "token": token, "replace": true });
    h.no("POST", "/api/own/cloudflare", yes.clone(), "confirm");
    h.ok("POST", "/api/own/confirm", json!({ "password": p.password }));
    h.ok("POST", "/api/own/cloudflare", yes);
    h.back();
    assert_eq!(f.w().records.iter().map(|r| r["type"].clone()).collect::<Vec<_>>(), ["CNAME"]);

    // Somebody takes the name back by hand: Folio does not fight for it, and does not remove it.
    f.w().records[0]["comment"] = json!("mine now");
    f.w().records[0]["content"] = json!("elsewhere.example.net");
    drop(h);
    let mut h = Home::start_with("home", p.data.path(), p.copies.path(), &f.args());
    h.ok("POST", "/api/own/login", json!({ "password": p.password }));
    until("the panel tells", || cf(&mut h)["problem"] == "cf_other");
    h.ok("PUT", "/api/own", json!({ "way": "home" }));
    h.back();
    until("the tunnel goes", || f.w().tunnel.is_none());
    assert_eq!(f.w().records[0]["content"], "elsewhere.example.net");
}

#[test]
fn what_the_token_lacks_is_named() {
    let (f, p) = (Fake::start(), place());
    let mut h = server(&f, &p);
    let token = f.w().token.clone();
    let mut no = |domain: &str, token: &str, code: &str| h.no("POST", "/api/own/cloudflare", json!({ "by": "tunnel", "domain": domain, "token": token }), code);
    no(NAME, "", "cf_token");
    no(NAME, "with spaces, and\r\nheaders: too", "cf_token");
    let other = hex(&random::<20>()[..]);
    no(NAME, &other, "cf_token");
    no("folio.lejos.test", &token, "cf_zone");
    f.w().may = vec!["dns"];
    no(NAME, &token, "cf_need_tunnel");
    f.w().may = vec!["tunnel"];
    no(NAME, &token, "cf_need_dns");
    assert!(f.w().tunnel.is_none() && f.w().records.is_empty());
    f.w().may = vec!["dns", "tunnel"];
    h.ok("POST", "/api/own/cloudflare", json!({ "by": "tunnel", "domain": NAME, "token": token }));
    h.back();

    // Its token was taken away before the way was changed: the owner is told what is left there.
    f.w().token = hex(&random::<20>()[..]);
    h.ok("PUT", "/api/own", json!({ "way": "home" }));
    h.back();
    until("it is told", || cf(&mut h)["left"] == json!([NAME]));
    assert_eq!(h.ok("DELETE", "/api/own/cloudflare/left", Value::Null)["address"]["cloudflare"]["left"], json!([]));
    never_told(&h, p.data.path(), &[&token, &other]);
}

#[test]
fn without_the_program_there_is_no_tunnel_and_without_internet_it_says_so() {
    let (f, p) = (Fake::start(), place());
    let token = f.w().token.clone();
    let mut args = f.args();
    *args.last_mut().unwrap() = "/nowhere/cloudflared".into();
    let mut h = Home::start_with("home", p.data.path(), p.copies.path(), &args);
    h.ok("POST", "/api/own/password", json!({ "password": p.password }));
    assert_eq!(h.ok("POST", "/api/own/cloudflare/look", json!({ "domain": NAME }))["program"], false);
    h.no("POST", "/api/own/cloudflare", json!({ "by": "tunnel", "domain": NAME, "token": token }), "cf_no_program");
    drop(h);
    for (i, a) in args.iter_mut().enumerate() {
        if i % 2 == 1 && a.starts_with("http") {
            *a = "http://127.0.0.1:1/".into();
        }
    }
    let mut h = Home::start_with("home", p.data.path(), p.copies.path(), &args);
    h.ok("POST", "/api/own/login", json!({ "password": p.password }));
    assert_eq!(h.ok("POST", "/api/own/cloudflare/look", json!({ "domain": NAME })), json!({ "cloudflare": null }));
    h.no("POST", "/api/own/cloudflare", json!({ "by": "direct", "domain": NAME, "token": token }), "cf_offline");
}

/// To look at the page with a browser, by hand: `cargo test -p folio-cloud --test cloudflare -- --ignored --nocapture`.
/// It says where the panel is and stays until it is stopped.
#[test]
#[ignore = "by hand"]
fn a_panel_to_look_at() {
    let (f, p) = (Fake::start(), place());
    let h = Home::start_with("home", p.data.path(), p.copies.path(), &f.args());
    println!("PANEL {} TOKEN {}", h.panel, f.w().token);
    let mut line = String::new();
    // Each line changes something of the fake Cloudflare.
    while std::io::stdin().read_line(&mut line).is_ok_and(|n| n > 0) {
        match line.trim().split_once(' ') {
            Some(("theirs", ip)) => f.w().records.push(json!({ "id": "old", "type": "A", "name": NAME, "content": ip, "proxied": true, "ttl": 1, "comment": null })),
            Some(("token", t)) => f.w().token = t.into(),
            Some(("ip", ip)) => f.w().ip = ip.into(),
            _ => {}
        }
        line.clear();
    }
}
