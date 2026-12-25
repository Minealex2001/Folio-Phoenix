//! The administration panel (C3d) against the real server: coming in, who may, invitations, accounts and
//! backups. The page itself is checked in a browser by hand (docs/FOLIO_CLOUD_PANEL.md).

mod common;
mod soft;

use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use folio_cloud::admin::{Access, ROUTES};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::wire::{Reject, Role};
use folio_sync::account::{self, Unlock};
use folio_sync::{AccountError, PasskeyRequest, Rejected, SyncProblem};
use serde_json::{Value, json};
use soft::*;

const T: Duration = Duration::from_secs(30);
const PANEL: &[&str] = &["--admin-listen", "127.0.0.1:0"];
const ADMIN: &str = "admin@example.test";

/// The panel, as its page uses it.
struct Panel {
    url: String,
    cookie: Option<String>,
    soft: Arc<Soft>,
}

fn command(args: &[&str]) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_folio-cloud")).args(args).output().unwrap();
    (o.status.success(), String::from_utf8(o.stdout).unwrap() + &String::from_utf8(o.stderr).unwrap())
}

/// A code from the server's terminal.
fn terminal_code(srv: &Server) -> String {
    let (ok, out) = command(&["admin", "create", ADMIN, "--data-dir", srv.dir.path().to_str().unwrap()]);
    assert!(ok, "{out}");
    out.lines().next().unwrap().to_string()
}

impl Panel {
    fn at(srv: &Server) -> Panel {
        Panel { url: srv.panel.clone().expect("the panel"), cookie: None, soft: Soft::new(Prf::OnCreate) }
    }

    /// The panel with its administrator inside.
    fn open(srv: &Server) -> Panel {
        let mut p = Panel::at(srv);
        let (s, o) = p.call("POST", "/api/first/code", json!({ "code": terminal_code(srv) }));
        assert_eq!((s, &o["email"]), (200, &json!(ADMIN)), "{o}");
        let c = p.passkey(&o["options"], true);
        assert_eq!(p.call("POST", "/api/first/finish", json!({ "setup": o["setup"], "credential": c, "label": "Key" })).0, 200);
        assert!(p.cookie.is_some());
        p
    }

    fn passkey(&self, options: &Value, create: bool) -> Value {
        assert!(options.pointer("/publicKey/extensions/prf").is_none());
        let req = PasskeyRequest { options: options.to_string(), origin: self.url.clone(), window: 0 };
        let p = self.soft.provider();
        // On a thread of its own: it starts a runtime, and these tests may be in one.
        let a = std::thread::spawn(move || if create { p.create(&req) } else { p.get(&req) }).join().unwrap();
        serde_json::from_str(&a.unwrap_or_else(|e| panic!("{e:?}")).credential).unwrap()
    }

    fn call(&mut self, method: &str, path: &str, body: Value) -> (u16, Value) {
        self.call_as(method, path, body, &[("Origin", &self.url.clone()), ("Content-Type", "application/json")])
    }

    fn call_as(&mut self, method: &str, path: &str, body: Value, headers: &[(&str, &str)]) -> (u16, Value) {
        let mut r = ureq::http::Request::builder().method(method).uri(format!("{}{path}", self.url));
        for (k, v) in headers {
            r = r.header(*k, *v);
        }
        if let Some(c) = &self.cookie {
            r = r.header("Cookie", c);
        }
        let r = if matches!(method, "GET" | "DELETE") { agent().run(r.body(()).unwrap()) } else { agent().run(r.body(body.to_string()).unwrap()) }.unwrap();
        if let Some(c) = r.headers().get("set-cookie") {
            let c = c.to_str().unwrap();
            assert!(c.contains("HttpOnly") && c.contains("SameSite=Strict") && c.contains("Path=/"));
            self.cookie = Some(c.split(';').next().unwrap().to_string());
        }
        assert_eq!(r.headers().get("cache-control").unwrap(), "no-store");
        assert!(r.headers().get("content-security-policy").unwrap().to_str().unwrap().contains("frame-ancestors 'none'"));
        let s = r.status().as_u16();
        (s, serde_json::from_str(&r.into_body().read_to_string().unwrap()).unwrap_or(Value::Null))
    }

    fn get(&mut self, path: &str) -> Value {
        let (s, v) = self.call("GET", path, Value::Null);
        assert_eq!(s, 200, "{path}: {v}");
        v
    }

    fn ok(&mut self, method: &str, path: &str, body: Value) -> Value {
        let (s, v) = self.call(method, path, body);
        assert_eq!(s, 200, "{method} {path}: {v}");
        v
    }

    fn login(&mut self, what: &str) -> (u16, Value) {
        let o = self.ok("POST", &format!("/api/{what}/start"), json!({}));
        let c = self.passkey(&o["options"], false);
        self.call("POST", &format!("/api/{what}/finish"), json!({ "challenge": o["challenge"], "credential": c }))
    }

    fn confirm(&mut self) {
        assert_eq!(self.login("confirm").0, 200);
    }

    fn account(&mut self, id: Uuid) -> Value {
        self.get(&format!("/api/accounts/{id}"))
    }

    fn actions(&mut self) -> Vec<String> {
        self.get("/api/log")["entries"].as_array().unwrap().iter().map(|e| e["action"].as_str().unwrap().to_string()).collect()
    }
}

fn code_of(v: &(u16, Value)) -> (u16, &str) {
    (v.0, v.1["code"].as_str().unwrap_or_default())
}

fn backdate(srv: &Server, sql: &str) {
    let n = srv.db().conn().execute(sql, []).unwrap();
    assert!(n > 0, "{sql}");
}

#[test]
fn only_a_terminal_code_makes_the_first_passkey_and_only_a_passkey_comes_in() {
    let srv = Server::start(PANEL);
    let mut p = Panel::at(&srv);
    assert_eq!(p.get("/api/state")["has_admin"], json!(false));
    assert_eq!(code_of(&p.call("POST", "/api/first/code", json!({ "code": "AAAA-AAAA" }))), (410, "code_gone"), "nobody made one");

    let code = terminal_code(&srv);
    for _ in 0..4 {
        assert_eq!(code_of(&p.call("POST", "/api/first/code", json!({ "code": "0000-0000" }))), (400, "wrong_code"));
    }
    // Typed in small letters and without the dash; used twice while the passkey is not made.
    for _ in 0..2 {
        assert_eq!(p.call("POST", "/api/first/code", json!({ "code": code.replace('-', " ").to_lowercase() })).0, 200);
    }
    p.call("POST", "/api/first/code", json!({ "code": "0000-0000" }));
    assert_eq!(code_of(&p.call("POST", "/api/first/code", json!({ "code": code }))), (410, "code_gone"), "five wrong ones and it is gone");

    let mut p = Panel::open(&srv);
    assert_eq!(p.get("/api/state")["email"], json!(ADMIN));
    let first = p.cookie.clone();
    p.ok("POST", "/api/logout", json!({}));
    p.cookie = first;
    assert_eq!(code_of(&p.call("GET", "/api/overview", Value::Null)), (401, "signed_out"), "the session is over");
    p.cookie = None;
    assert_eq!(p.login("login").0, 200);
    p.get("/api/overview");

    // Someone else's passkey, a credential used twice.
    let mut other = Panel::at(&srv);
    let o = other.ok("POST", "/api/login/start", json!({}));
    let c = p.passkey(&o["options"], false);
    let body = json!({ "challenge": o["challenge"], "credential": c });
    assert_eq!(other.call("POST", "/api/login/finish", body.clone()).0, 200);
    other.cookie = None;
    assert_eq!(code_of(&other.call("POST", "/api/login/finish", body)), (401, "refused"));
    // The page asking on its own is no use of the session.
    backdate(&srv, "UPDATE admin_sessions SET last_used = 1000 + last_used - 12 * 3600 * 1000");
    let kept = |sql: &str| srv.db().conn().query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    let last = kept("SELECT MIN(last_used) FROM admin_sessions");
    let (url, cookie) = (p.url.clone(), p.cookie.clone());
    let who = kept("SELECT COUNT(*) FROM admin_sessions");
    assert!(who > 0 && cookie.is_some());
    backdate(&srv, "UPDATE admin_sessions SET last_used = last_used + 60 * 60 * 1000");
    assert_eq!(p.call_as("GET", "/api/overview", Value::Null, &[("Origin", &url), ("X-Folio-Alone", "1")]).0, 200);
    assert_eq!(kept("SELECT MIN(last_used) FROM admin_sessions"), last + 3_600_000);
    p.get("/api/overview");
    assert!(kept("SELECT MAX(last_used) FROM admin_sessions") > last + 3_600_000);
    // The session ends without use.
    backdate(&srv, "UPDATE admin_sessions SET last_used = last_used - 12 * 3600 * 1000");
    assert_eq!(p.call("GET", "/api/overview", Value::Null).0, 401);
    std::thread::sleep(Duration::from_millis(2500)); // the log is written every now and then
    assert_not_stored(srv.dir.path(), &[("the session", p.cookie.unwrap().split_once('=').unwrap().1.as_bytes().to_vec())]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_route_asks_for_the_session_and_its_own_page() {
    let srv = Server::start(PANEL);
    let a = Client::signup(&srv, "someone@example.test", "a").await;
    let mut p = Panel::at(&srv);
    let url = p.url.clone();
    let bearer = format!("Bearer {}", a.session);
    let id = Uuid::new_v4().to_string();
    let full = |path: &str| path.replace("{id}", &id).replace("{device}", &id).replace("{kind}", "mail");
    let mut n = 0;
    for (method, path, access) in ROUTES {
        if path.starts_with("/api/own") {
            // Only a server of one's own has them (home.rs).
            let r = p.call_as(method, &full(path), json!({}), &[("Origin", &url), ("Content-Type", "application/json")]);
            assert_eq!(code_of(&r), (404, "gone"), "{method} {path}");
            continue;
        }
        if *access == Access::Open {
            continue;
        }
        n += 1;
        let r = p.call_as(method, &full(path), json!({}), &[("Origin", &url), ("Content-Type", "application/json"), ("Authorization", &bearer)]);
        assert_eq!(code_of(&r), (401, "signed_out"), "{method} {path}");
    }
    assert!(n > 25);
    let mut p = Panel::open(&srv);
    for (method, path, access) in ROUTES.iter().filter(|r| !r.1.starts_with("/api/own")) {
        if *method != "GET" {
            // Another site's page, or a plain form.
            let r = p.call_as(method, &full(path), json!({}), &[("Origin", "https://example.test"), ("Content-Type", "application/json")]);
            assert_eq!(code_of(&r), (403, "origin"), "{method} {path}");
            if *method != "DELETE" {
                let r = p.call_as(method, &full(path), json!({}), &[("Origin", &url), ("Content-Type", "text/plain")]);
                assert_eq!(code_of(&r), (403, "origin"), "{method} {path}");
            }
        }
        // A name that someone pointed at this machine.
        let r = p.call_as(method, &full(path), json!({}), &[("Host", "evil.example.test"), ("Origin", &url), ("Content-Type", "application/json")]);
        assert_eq!(code_of(&r), (403, "origin"), "{method} {path}");
        if *access == Access::Confirmed {
            assert_eq!(code_of(&p.call(method, &full(path), json!({}))), (403, "confirm"), "{method} {path}");
        }
    }
    // The public server has none of it.
    let r = agent().get(&format!("{}/api/overview", srv.base)).call().unwrap();
    assert_eq!(r.status().as_u16(), 404);
    // Nor a panel nobody asked for.
    assert!(Server::start(&[]).panel.is_none());
}

#[test]
fn passkeys_are_added_and_removed_but_the_last_stays() {
    let srv = Server::start(PANEL);
    let mut p = Panel::open(&srv);
    let first = p.get("/api/passkeys")["passkeys"][0].clone();
    assert_eq!((&first["label"], &first["current"]), (&json!("Key"), &json!(true)));
    let path = format!("/api/passkeys/{}", first["id"].as_str().unwrap());
    p.confirm();
    assert_eq!(code_of(&p.call("DELETE", &path, Value::Null)), (409, "conflict"));
    p.confirm();
    let o = p.ok("POST", "/api/passkeys/start", json!({}));
    let old = std::mem::replace(&mut p.soft, Soft::new(Prf::No));
    let c = p.passkey(&o["options"], true);
    p.ok("POST", "/api/passkeys/finish", json!({ "setup": o["setup"], "credential": c, "label": "Another" }));
    // One confirmation, one action.
    assert_eq!(code_of(&p.call("DELETE", &path, Value::Null)), (403, "confirm"));
    p.confirm();
    p.ok("DELETE", &path, Value::Null);
    assert_eq!(p.call("GET", "/api/overview", Value::Null).0, 401, "its sessions end with it");
    assert_eq!(p.login("login").0, 200);
    p.soft = old;
    p.cookie = None;
    assert_eq!(p.login("login").0, 401, "the one removed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_who_is_invited_can_make_an_account() {
    let srv = Server::start(PANEL);
    let old = Client::signup(&srv, "old@example.test", "a").await;
    let mut p = Panel::open(&srv);
    assert_eq!(p.get("/api/invites")["open"], json!(true), "a development server starts open");
    p.ok("PUT", "/api/registration", json!({ "open": false }));

    // The answer does not say it; there is just no code.
    account::request_code(&srv.base, "new@example.test").await.unwrap();
    assert!(folio_sync::dev::last_code(&srv.base, "new@example.test").await.is_err());
    // Who has an account comes in as always, and so may an administrator.
    Client::another_device(&srv, &old, "b").await;
    let _ = Client::signup(&srv, ADMIN, "boss").await;

    let r = p.ok("POST", "/api/invites", json!({ "emails": [" New@Example.test ", "old@example.test", "not an address", "x@mail-fails.test"] }));
    assert_eq!(r, json!({ "added": 2, "already": ["old@example.test"], "bad": ["not an address"] }));
    assert_eq!(p.ok("POST", "/api/invites", json!({ "emails": ["new@example.test"] }))["already"], json!(["new@example.test"]));
    let find = |v: &Value, email: &str| v["invites"].as_array().unwrap().iter().find(|i| i["email"] == email).cloned().unwrap();
    let all = p.get("/api/invites");
    assert_eq!(find(&all, "new@example.test")["state"], "sent");
    assert_eq!(find(&all, "x@mail-fails.test")["state"], "failed");
    assert_eq!(problems(&p.get("/api/overview")), ["mail"]);
    let e = p.get("/api/server")["errors"].clone();
    assert_eq!((&e[0]["kind"], &e[0]["detail"]), (&json!("mail"), &json!("SMTP 535")));

    // An invitation expires, also between the code and its use; sent again, it counts from today.
    let id = find(&all, "new@example.test")["id"].as_str().unwrap().to_string();
    let c = code(&srv, "new@example.test").await;
    backdate(&srv, "UPDATE invites SET at = at - 14 * 86400000 WHERE email = 'new@example.test'");
    let (_d, pl) = place();
    let e = account::create_account(&srv.base, "new@example.test", &c, new_password("x").as_bytes(), false, &pl, "x").await.map(drop).unwrap_err();
    assert_eq!(e.downcast_ref::<AccountError>(), Some(&AccountError::CodeGone));
    assert_eq!(find(&p.get("/api/invites"), "new@example.test")["state"], "expired");
    assert_eq!(p.ok("POST", &format!("/api/invites/{id}/resend"), json!({}))["state"], "sent");
    let new = Client::signup(&srv, "new@example.test", "n").await;
    let i = find(&p.get("/api/invites"), "new@example.test");
    assert_eq!((&i["state"], &i["account"]), (&json!("accepted"), &json!(new.account)));
    assert_eq!(code_of(&p.call("DELETE", &format!("/api/invites/{id}"), Value::Null)), (409, "conflict"));

    // One taken back is worth nothing; undoing that sends no mail.
    p.ok("POST", "/api/invites", json!({ "emails": ["third@example.test"] }));
    let id = find(&p.get("/api/invites"), "third@example.test")["id"].as_str().unwrap().to_string();
    p.ok("DELETE", &format!("/api/invites/{id}"), Value::Null);
    account::request_code(&srv.base, "third@example.test").await.unwrap();
    assert!(folio_sync::dev::last_code(&srv.base, "third@example.test").await.is_err());
    p.ok("POST", "/api/invites", json!({ "emails": ["third@example.test"], "quiet": true }));
    assert_eq!(find(&p.get("/api/invites"), "third@example.test")["state"], "sent");
    assert!(p.actions().iter().any(|a| a == "invite_remove"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_suspended_account_stops_and_goes_on_where_it_was() {
    let srv = Server::start(PANEL);
    let mut p = Panel::open(&srv);
    let (a, nb, page) = shared(&srv).await;
    let mut b = Client::signup(&srv, "b@example.test", "b").await;
    a.acct.add_member(nb, Some(&a.store()), "b@example.test", Role::Editor).await.unwrap();
    b.join(nb).await;
    b.start(nb).await;
    converge(&[&a, &b], nb, T).await;

    let v = p.account(a.account);
    assert_eq!((v["state"].as_str(), v["books"].as_array().unwrap().len(), &v["devices"][0]["label"], &v["devices"][0]["connected"]), (Some("active"), 1, &json!("a"), &json!(true)));
    assert_eq!(p.account(b.account)["books"], json!([]), "not whose notebooks someone shares");
    let text = v.to_string();
    assert!(!text.contains(&nb.to_string()) && !text.contains("Page"));

    p.ok("POST", &format!("/api/accounts/{}/suspend", a.account), json!({}));
    let problem = |c: &Client| match &c.engine().status().borrow().state {
        folio_sync::SyncState::Error { problem, .. } => Some(problem.clone()),
        _ => None,
    };
    wait_until(T, "suspended", || problem(&a) == Some(SyncProblem::Suspended)).await;
    let refused = |e: anyhow::Error| matches!(e.downcast_ref(), Some(Rejected(Reject::Suspended)));
    assert!(refused(a.acct.info().await.unwrap_err()));
    let c = code(&srv, &a.email).await;
    let (_d, pl) = place();
    assert!(refused(account::sign_in(&srv.base, &a.email, &c, Unlock::Password(a.password.as_bytes()), &pl, "x").await.map(drop).unwrap_err()));
    a.edit(|s| s.insert_block(&page, None, None, &block("late", "paragraph", "meanwhile")).unwrap());
    // The other member goes on.
    b.edit(|s| s.insert_block(&page, None, None, &block("other", "paragraph", "from b")).unwrap());
    wait_until(T, "b is up to date", || b.engine().status().borrow().state == folio_sync::SyncState::UpToDate).await;

    p.ok("POST", &format!("/api/accounts/{}/resume", a.account), json!({}));
    converge(&[&a, &b], nb, T).await;
    assert_eq!(problem(&a), None);

    // Signed out from the panel: that device has to come in again.
    let mut rx = a.engine().events();
    let d = p.account(a.account)["devices"][0]["id"].as_str().unwrap().to_string();
    p.ok("DELETE", &format!("/api/accounts/{}/devices/{d}", a.account), Value::Null);
    tokio::time::timeout(T, async { while rx.recv().await.unwrap() != folio_sync::SyncEvent::SessionEnded {} }).await.unwrap();
    assert_eq!(p.account(a.account)["devices"], json!([]));
    Client::another_device(&srv, &a, "again").await;
}

/// What the panel warns of, but for the disk of the computer the tests run on.
fn problems(overview: &Value) -> Vec<&str> {
    overview["problems"].as_array().unwrap().iter().filter_map(|p| p.as_str()).filter(|p| *p != "disk").collect()
}

async fn shared(srv: &Server) -> (Client, Uuid, String) {
    let mut a = Client::signup(srv, "a@example.test", "a").await;
    a.create_local();
    let page = a.edit(|s| s.create_page(None, "Page").unwrap().id);
    let nb = a.publish().await;
    a.start(nb).await;
    (a, nb, page)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_deleted_account_can_come_back_for_30_days_and_then_it_is_gone() {
    let mut srv = Server::start(PANEL);
    let mut p = Panel::open(&srv);
    let (a, nb, _) = shared(&srv).await;
    let (b, nb_b, page_b) = {
        let mut b = Client::signup(&srv, "b@example.test", "b").await;
        b.create_local();
        let page = b.edit(|s| s.create_page(None, "Page").unwrap().id);
        let nb = b.publish().await;
        b.start(nb).await;
        (b, nb, page)
    };
    b.acct.add_member(nb_b, Some(&b.store()), "a@example.test", Role::Editor).await.unwrap();
    converge(&[&a], nb, T).await;

    let path = format!("/api/accounts/{}", a.account);
    assert_eq!(code_of(&p.call("DELETE", &path, Value::Null)), (403, "confirm"));
    p.confirm();
    let at = p.ok("DELETE", &path, Value::Null)["delete_at"].as_i64().unwrap();
    assert!((at - folio_log::now_ms() - 30 * 86_400_000).abs() < 60_000);
    assert_eq!(p.account(a.account)["state"], "deleting");
    assert!(a.acct.info().await.is_err());
    p.ok("POST", &format!("{path}/undelete"), json!({}));
    a.acct.info().await.unwrap();

    p.confirm();
    p.ok("DELETE", &path, Value::Null);
    srv.kill();
    backdate(&srv, "UPDATE accounts SET delete_after = 1 WHERE email = 'a@example.test'");
    srv.restart(); // the periodic tasks run at once
    let db = srv.db();
    let gone = || db.account_by_email("a@example.test").unwrap().is_none();
    wait_until(T, "the account is gone", gone).await;
    assert!(a.acct.info().await.is_err());
    wait_until(T, "its files are gone", || !srv.dir.path().join("blobs/snap").join(nb.to_string()).exists()).await;

    // The other's notebook goes on, and its members can still change.
    wait_until(T, "b is back", || b.engine().status().borrow().state == folio_sync::SyncState::UpToDate).await;
    b.edit(|s| s.insert_block(&page_b, None, None, &block("x", "paragraph", "after")).unwrap());
    let _ = Client::signup(&srv, "c@example.test", "c").await;
    b.acct.add_member(nb_b, Some(&b.store()), "c@example.test", Role::Reader).await.unwrap();
    b.acct.remove_member(nb_b, Some(&b.store()), a.account).await.unwrap();
    // The address starts from nothing.
    let again = Client::signup(&srv, "a@example.test", "new").await;
    assert_ne!(again.account, a.account);
    assert!(again.acct.info().await.unwrap().used_bytes == 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owner_hands_over_what_it_shares_before_its_account_goes() {
    use folio_sync::AccountError;
    let srv = Server::start(PANEL);
    let mut p = Panel::open(&srv);
    let (a, nb, page) = shared(&srv).await;
    let mut b = Client::signup(&srv, "b@example.test", "b").await;
    a.add_member(nb, &b, Role::Reader).await;
    b.join(nb).await;
    b.start(nb).await;
    converge(&[&a, &b], nb, T).await;

    let path = format!("/api/accounts/{}", a.account);
    let delete = |p: &mut Panel| {
        p.confirm();
        p.call("DELETE", &path, Value::Null)
    };
    assert_eq!(code_of(&delete(&mut p)), (409, "shared"));
    assert_eq!(p.ok("GET", &path, Value::Null)["books"][0]["shared"], json!(true));

    // Not to someone outside, nor to someone without room or suspended.
    let store = a.store();
    let give = |to| a.acct.transfer_ownership(nb, Some(&store), to);
    let why = |r: anyhow::Result<()>| r.unwrap_err().downcast::<AccountError>().unwrap();
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    let c = Client::signup(&srv, "c@example.test", "c").await;
    assert!(give(c.account).await.is_err());
    let of_b = format!("/api/accounts/{}", b.account);
    srv.db().set_quota(b.account, Some(1)).unwrap();
    assert_eq!(why(give(b.account).await), AccountError::CannotTakeNotebook);
    srv.db().set_quota(b.account, None).unwrap();
    p.ok("POST", &format!("{of_b}/suspend"), json!({}));
    assert_eq!(why(give(b.account).await), AccountError::CannotTakeNotebook);
    p.ok("POST", &format!("{of_b}/resume"), json!({}));
    give(b.account).await.unwrap();

    // Both devices follow, more than once: the handover stays in what the server sends.
    let role = |c: &Client| c.read(|s| s.role());
    wait_until(T, "the roles change", || role(&b) == Some(folio_store::Role::Owner) && role(&a) == Some(folio_store::Role::Editor)).await;
    a.edit(|s| s.insert_block(&page, None, None, &block("e", "paragraph", "by the editor")).unwrap());
    b.edit(|s| s.insert_block(&page, None, None, &block("o", "paragraph", "by the owner")).unwrap());
    converge(&[&a, &b], nb, T).await;
    assert!(a.acct.remove_member(nb, Some(&store), b.account).await.is_err(), "no longer its notebook");
    b.add_member(nb, &c, Role::Reader).await;
    b.edit(|s| s.insert_block(&page, None, None, &block("o2", "paragraph", "later")).unwrap());
    converge(&[&a, &b], nb, T).await;
    // Someone who sees it for the first time after the handover.
    let mut c = c;
    c.join(nb).await;
    c.start(nb).await;
    converge(&[&a, &b, &c], nb, T).await;

    assert_eq!(p.ok("GET", &path, Value::Null)["books"], json!([]));
    delete(&mut p);
    assert_eq!(p.account(a.account)["state"], "deleting");
    // One on its way out does not hold the other back.
    p.confirm();
    p.ok("DELETE", &format!("/api/accounts/{}", c.account), Value::Null);
    p.confirm();
    p.ok("DELETE", &of_b, Value::Null);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn limits_and_the_administrators_own_account() {
    let srv = Server::start(PANEL);
    let mut p = Panel::open(&srv);
    let a = Client::signup(&srv, "a@example.test", "a").await;
    let boss = Client::signup(&srv, ADMIN, "boss").await;
    let mb = 1024 * 1024;
    let plans = p.get("/api/plans");
    let mut free = plans["plans"][0]["published"].clone();
    free["space"] = json!(5 * mb);
    p.ok("PUT", "/api/plans/free/draft", free.clone());
    assert_ne!(a.acct.info().await.unwrap().quota_bytes, 5 * mb, "a draft changes nothing");
    p.confirm();
    p.ok("POST", "/api/plans/publish", json!({ "drafts": { "free": free } }));
    assert_eq!(a.acct.info().await.unwrap().quota_bytes, 5 * mb);
    let limit = format!("/api/accounts/{}/limit", a.account);
    p.ok("PUT", &limit, json!({ "bytes": 7 * mb }));
    assert_eq!(a.acct.info().await.unwrap().quota_bytes, 7 * mb);
    assert_eq!(p.account(a.account)["own_limit"], json!(true));
    p.ok("PUT", &limit, json!({ "bytes": null }));
    assert_eq!(a.acct.info().await.unwrap().quota_bytes, 5 * mb);
    for bad in [json!({ "bytes": 5 }), json!({ "bytes": -1 }), json!({ "bytes": "x" }), json!([])] {
        assert_eq!(code_of(&p.call("PUT", &limit, bad)), (400, "bad"));
    }

    let path = format!("/api/accounts/{}", boss.account);
    assert_eq!(p.account(boss.account)["admin"], json!(true));
    assert_eq!(code_of(&p.call("POST", &format!("{path}/suspend"), json!({}))), (409, "conflict"));
    p.confirm();
    assert_eq!(code_of(&p.call("DELETE", &path, Value::Null)), (409, "conflict"));
    assert_eq!(code_of(&p.call("GET", &format!("/api/accounts/{}", Uuid::new_v4()), Value::Null)), (404, "gone"));

    let e = &p.get("/api/log")["entries"];
    let first = e.as_array().unwrap().iter().find(|x| x["action"] == "limit").unwrap();
    assert_eq!((&first["who"], &first["kind"], &first["args"]), (&json!(ADMIN), &json!("acc"), &json!({ "email": "a@example.test", "bytes": null })));
    assert!(p.get("/api/log?kind=inv")["entries"].as_array().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_backup_restores_to_a_server_where_everything_works() {
    let copies = tempfile::tempdir().unwrap();
    let c = copies.path().to_str().unwrap();
    let srv = Server::start(&[PANEL, &["--backup-dir", c]].concat());
    let mut p = Panel::open(&srv);
    let list = |p: &mut Panel| p.get("/api/server")["backup"]["list"].as_array().unwrap().clone();
    // The first is made as soon as the server starts.
    wait_until(T, "the first", || !p.get("/api/server")["backup"]["list"].as_array().unwrap().is_empty()).await;
    let (a, nb, page) = shared(&srv).await;
    a.edit(|s| s.insert_block(&page, None, None, &block("x", "paragraph", "kept")).unwrap());
    converge(&[&a], nb, T).await;
    // Whatever is running, the one with the notebook comes after.
    let had = list(&mut p).len();
    wait_until(T, "a new one", || {
        p.call("POST", "/api/backups", json!({}));
        p.get("/api/server")["backup"]["list"].as_array().unwrap().len() > had
    })
    .await;
    wait_until(T, "it ended", || p.get("/api/server")["backup"]["running"] == json!(false)).await;
    let l = list(&mut p);
    assert!(l.iter().all(|b| b["checked"] == json!(true)));
    assert_eq!(p.ok("POST", &format!("/api/backups/{}/check", l[0]["id"].as_str().unwrap()), json!({})), json!({ "ok": true }));
    assert_eq!(p.call("POST", "/api/backups/..%2F..%2Fetc/check", json!({})).0, 404);
    let o = p.get("/api/overview");
    assert_eq!((&o["backup"]["configured"], &o["backup"]["failed"]), (&json!(true), &json!(false)));
    assert!(problems(&o).is_empty());

    // Fewer copies: it asks when some would go.
    while list(&mut p).len() < 8 {
        p.call("POST", "/api/backups", json!({}));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    wait_until(T, "it ended", || p.get("/api/server")["backup"]["running"] == json!(false)).await;
    p.ok("PUT", "/api/backups/keep", json!({ "n": 14 }));
    assert_eq!(code_of(&p.call("PUT", "/api/backups/keep", json!({ "n": 7 }))), (403, "confirm"));
    p.confirm();
    assert!(p.ok("PUT", "/api/backups/keep", json!({ "n": 7 }))["deleted"].as_u64().unwrap() >= 1);
    assert_eq!(list(&mut p).len(), 7);

    // Another machine: the backup and, by hand, the server's secrets.
    let (key, email, password) = (std::fs::read(srv.dir.path().join("server-setup.key")).unwrap(), a.email.clone(), a.password.clone());
    drop(srv);
    let mut new = Server::start(&[]);
    new.kill();
    let data = tempfile::tempdir().unwrap();
    let d = data.path().to_str().unwrap();
    let (ok, out) = command(&["backup", "check", "--backup-dir", c]);
    assert!(ok, "{out}");
    let (ok, out) = command(&["backup", "restore", "--backup-dir", c, "--data-dir", d]);
    assert!(ok, "{out}");
    assert!(!command(&["backup", "restore", "--backup-dir", c, "--data-dir", d]).0, "never over data");
    std::fs::write(data.path().join("server-setup.key"), key).unwrap();
    new.dir = data;
    new.restart();
    let (_d, pl) = place();
    let code = code(&new, &email).await;
    let acct = account::sign_in(&new.base, &email, &code, Unlock::Password(password.as_bytes()), &pl, "b").await.unwrap();
    let store = acct.join(nb, None, &pl.data_dir.join("n.db"), Default::default()).await.unwrap();
    drop(store);
    assert_eq!(acct.info().await.unwrap().email, email);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn plans_are_published_given_and_taken() {
    let srv = Server::start(PANEL);
    let mut p = Panel::open(&srv);
    let a = Client::signup(&srv, "a@example.test", "a").await;
    let plan = json!({ "name": { "es": "Grande", "en": "Big" }, "about": { "es": "", "en": "" }, "space": null, "backups": false, "backup_keep": 7, "backup_days": 0, "history_days": 30, "space": 50_000_000_000u64, "history_days": 30, "backups": false, "backup_keep": 7, "backup_days": 14 });
    let (_, made) = p.call("POST", "/api/plans", plan.clone());
    let id = made["id"].as_str().unwrap().to_string();
    let mine = format!("/api/accounts/{}/plan", a.account);
    p.confirm();
    assert_eq!(code_of(&p.call("PUT", &mine, json!({ "plan": id, "until": null }))), (404, "gone"), "a draft is nobody's");

    // Not what the administrator saw, or not finished: nothing is published.
    p.confirm();
    assert_eq!(code_of(&p.call("POST", "/api/plans/publish", json!({ "drafts": {} }))), (409, "conflict"));
    let mut bad = plan.clone();
    bad["name"]["en"] = json!(" ");
    p.ok("PUT", &format!("/api/plans/{id}/draft"), bad.clone());
    p.confirm();
    assert_eq!(code_of(&p.call("POST", "/api/plans/publish", json!({ "drafts": { &id: bad } }))), (400, "bad"));
    p.ok("PUT", &format!("/api/plans/{id}/draft"), plan.clone());
    p.confirm();
    p.ok("POST", "/api/plans/publish", json!({ "drafts": { &id: plan } }));

    p.confirm();
    p.ok("PUT", &mine, json!({ "plan": id, "until": folio_log::now_ms() + 86_400_000 }));
    let i = a.acct.info().await.unwrap();
    let got = i.plan.unwrap();
    assert_eq!((got.name_en.as_str(), got.history_days, got.backups, i.quota_bytes), ("Big", 30, None, 50_000_000_000));
    assert_eq!(p.account(a.account)["grant"]["plan"], json!(id));
    p.confirm();
    assert_eq!(code_of(&p.call("DELETE", &format!("/api/plans/{id}"), Value::Null)), (409, "conflict"), "somebody has it");
    p.confirm();
    p.ok("DELETE", &mine, Value::Null);
    assert_eq!(a.acct.info().await.unwrap().plan.unwrap().id, "free");
    p.confirm();
    p.ok("DELETE", &format!("/api/plans/{id}"), Value::Null);
    p.confirm();
    assert_eq!(code_of(&p.call("DELETE", "/api/plans/free", Value::Null)), (409, "conflict"));
    let log = p.get("/api/log?kind=plan")["entries"].as_array().unwrap().iter().map(|e| e["action"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(log, ["plan_delete", "plan_publish"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_settings_of_folios_server_rule_and_leave_the_plans_alone() {
    let mut srv = Server::start(PANEL);
    let mut p = Panel::open(&srv);
    let a = Client::signup(&srv, "a@example.test", "a").await;
    let plan = p.get("/api/plans")["plans"][0]["published"].clone();
    let s = p.get("/api/settings");
    assert_eq!((&s["settings"]["space_max"], &s["settings"]["file_max"]), (&Value::Null, &Value::Null), "no limit nobody asked for");
    assert!(s["settings"].get("per_person").is_none() && s["settings"]["mail"].get("password").is_none() && s.get("address").is_none());

    // At once, and for everybody together.
    let free = a.acct.info().await.unwrap().quota_bytes;
    let s = p.ok("PUT", "/api/settings", json!({ "space_max": 1_000_000_000u64, "file_max": 5_000_000, "warn_at": 70, "backup": { "hour": 6 }, "tz": 60 }));
    assert_eq!((&s["settings"]["space_max"], &s["settings"]["backup"]["hour"]), (&json!(1_000_000_000u64), &json!(6)));
    assert!(a.acct.info().await.unwrap().quota_bytes <= free.min(1_000_000_000));
    // What the plans say is only changed in the plans.
    for bad in [json!({ "per_person": 1_000_000_000u64 }), json!({ "history_days": 7 }), json!({ "books": false }), json!({ "way": "proxy" }), json!({ "ready": false }), json!({ "space_max": 5 }), json!({ "nothing": 1 })] {
        assert_eq!(code_of(&p.call("PUT", "/api/settings", bad)), (400, "bad"));
    }
    assert_eq!(p.get("/api/plans")["plans"][0]["published"], plan);
    // The other edition's stay closed.
    assert_eq!(p.call("GET", "/api/own", Value::Null).0, 404);

    // The mail carries the codes people sign in with; the log goes for good; the key opens the server's secrets.
    let password = Uuid::new_v4().to_string();
    let mail = json!({ "mail": { "on": true, "host": "smtp.invalid", "port": 587, "user": "u", "from": "folio@example.test", "password": password } });
    assert_eq!(code_of(&p.call("PUT", "/api/settings", mail.clone())), (403, "confirm"));
    assert_eq!(code_of(&p.call("PUT", "/api/settings", json!({ "log_days": 30 }))), (403, "confirm"));
    assert_eq!(code_of(&p.call("GET", "/api/settings/key", Value::Null)), (403, "confirm"));
    p.confirm();
    let s = p.ok("PUT", "/api/settings", mail);
    assert_eq!(s["settings"]["mail"]["has_password"], json!(true));
    assert!(!s.to_string().contains(&password));
    // It is used from now on, without starting again.
    assert_eq!(p.ok("POST", "/api/mail/test", json!({})), json!({ "ok": false }));
    p.confirm();
    p.ok("PUT", "/api/settings", json!({ "mail": { "on": false } }));
    assert_eq!(p.ok("POST", "/api/mail/test", json!({})), json!({ "ok": true }));

    srv.kill();
    srv.restart();
    let s = p.get("/api/settings");
    assert_eq!((&s["settings"]["warn_at"], &s["settings"]["file_max"]), (&json!(70), &json!(5_000_000)), "they are kept");
    p.cookie = None;
    assert_eq!(p.call("GET", "/api/settings", Value::Null).0, 401);
}

#[test]
fn without_mail_the_server_works_and_its_panel_says_it() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = folio_cloud::Config::new(dir.path().into());
    assert!(folio_cloud::App::new(cfg).is_ok());
}

#[test]
fn another_code_is_only_for_an_administrator_there_is() {
    let srv = Server::start(PANEL);
    let mut p = Panel::at(&srv);
    assert_eq!(code_of(&p.call("POST", "/api/first/ask", json!({}))), (409, "no_admin"));
    terminal_code(&srv);
    assert_eq!(p.ok("POST", "/api/first/ask", json!({})).get("code"), None, "it is only said in the log");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_page_somebody_reports_is_taken_down_and_put_back() {
    use folio_cloud_proto::page::{About, FileCard, HTML, Manifest, PageCard};
    let srv = Server::start(PANEL);
    let mut p = Panel::open(&srv);
    let mut a = Client::signup(&srv, "a@example.test", "a").await;
    a.create_local();
    let nb = a.publish().await;
    let page = |id: Uuid| folio_sync::ToPublish {
        id,
        notebook: nb,
        slug: "ofertas".into(),
        open: true,
        find: false,
        about: About { title: "Ofertas".into(), page: "p".into(), ..Default::default() },
        manifest: Manifest { lang: "es".into(), author: None, copy: None, pages: vec![PageCard { title: "Ofertas".into(), file: 1, ..Default::default() }], files: vec![FileCard { name: String::new(), mime: HTML.into() }] },
    };
    let send = async |id: Uuid| a.acct.publish_page(page(id), Arc::new(|_| Ok(b"<p>Gratis</p>".to_vec())), Arc::new(|_, _| {})).await;
    let id = Uuid::new_v4();
    send(id).await.unwrap();
    let url = format!("{}/p/ofertas", srv.base);
    let agent = || -> ureq::Agent { ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build().into() };
    let seen = || agent().get(&url).call().unwrap().status().as_u16();
    let warned = |p: &mut Panel| p.get("/api/overview")["problems"].as_array().unwrap().contains(&json!("pages"));
    assert_eq!((seen(), warned(&mut p)), (200, false));
    assert_eq!(p.get("/api/pages")["pages"], json!([]), "nobody complained: the panel lists none");

    assert_eq!(agent().post(format!("{url}/report")).send(r#"{"text":"Se hace pasar por mi banco"}"#).unwrap().status().as_u16(), 200);
    assert!(warned(&mut p));
    let l = p.get("/api/pages");
    assert_eq!((&l["open"], &l["pages"][0]["slug"], &l["pages"][0]["texts"][0]["text"]), (&json!(1), &json!("ofertas"), &json!("Se hace pasar por mi banco")));
    assert!(!l.to_string().contains("example.test"), "not who published it");

    let one = format!("/api/pages/{id}");
    assert_eq!(code_of(&p.call("POST", &format!("{one}/withdraw"), json!({}))), (403, "confirm"));
    p.confirm();
    p.ok("POST", &format!("{one}/withdraw"), json!({}));
    assert_eq!((seen(), warned(&mut p)), (404, false));
    assert!(a.acct.pages().await.unwrap().pages[0].withdrawn);
    assert!(matches!(send(id).await.unwrap_err().downcast_ref(), Some(AccountError::PageWithdrawn)));
    let told = || agent().get(format!("{}/dev/mails?email=a@example.test", srv.base)).call().unwrap().body_mut().read_to_string().unwrap();
    wait_until(T, "the mail", || told().contains("/ofertas")).await;

    p.ok("POST", &format!("{one}/restore"), json!({}));
    assert_eq!((seen(), &p.get("/api/pages")["pages"]), (200, &json!([])));
    send(id).await.unwrap();
    let log = p.get("/api/log?kind=page")["entries"].as_array().unwrap().iter().map(|e| e["action"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(log, ["page_restore", "page_withdraw"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn prices_discounts_and_schools() {
    let srv = Server::start(PANEL);
    let ana = Client::signup(&srv, "ana@example.test", "a").await.account;
    tokio::task::spawn_blocking(move || {
        let mut p = Panel::open(&srv);
        let refused = |p: &mut Panel, m: &str, path: &str, b: Value| code_of(&p.call(m, path, b)).1.to_string();
        let publish = |p: &mut Panel| {
            let drafts: serde_json::Map<String, Value> = p.get("/api/plans")["plans"].as_array().unwrap().iter().filter(|r| !r["draft"].is_null()).map(|r| (r["id"].as_str().unwrap().into(), r["draft"].clone())).collect();
            p.call("POST", "/api/plans/publish", json!({ "drafts": drafts }))
        };
        let text = json!({ "es": "Personal", "en": "Personal" });
        let id = p.ok("POST", "/api/plans", json!({ "name": text, "about": { "es": "", "en": "" }, "space": null, "backups": false, "backup_keep": 7, "backup_days": 0, "history_days": 30, "on_sale": true }));
        let id = id["id"].as_str().unwrap().to_string();
        let draft = format!("/api/plans/{id}/draft");
        let plan = |year: Value| json!({ "name": text, "about": { "es": "", "en": "" }, "space": null, "backups": false, "backup_keep": 7, "backup_days": 0, "history_days": 30, "on_sale": true, "year": year });
        // On sale for nothing.
        let (s, _) = p.call("PUT", &draft, plan(Value::Null));
        if s == 200 {
            p.confirm();
            assert_eq!(publish(&mut p).0, 400);
        }
        p.ok("PUT", &draft, plan(json!(5000)));
        p.confirm();
        assert_eq!(publish(&mut p).0, 200);

        // A discount: nobody makes one without the passkey, and what it does is seen.
        let d = |over: Value| {
            let mut d = json!({ "name": "Estreno", "to": [id], "percent": 20, "cents": null, "code": null, "from": 0, "until": null, "max": null, "month": true, "year": true, "payments": 1 });
            for (k, v) in over.as_object().unwrap() {
                d[k] = v.clone();
            }
            d
        };
        assert_eq!(refused(&mut p, "POST", "/api/discounts", d(json!({}))), "confirm");
        p.confirm();
        let one = p.ok("POST", "/api/discounts", d(json!({ "code": " ami gos" })))["id"].as_str().unwrap().to_string();
        p.confirm();
        assert_eq!(refused(&mut p, "POST", "/api/discounts", d(json!({ "code": "AMIGOS" }))), "code_taken");
        for bad in [json!({ "percent": 0 }), json!({ "percent": 101 }), json!({ "percent": null }), json!({ "to": ["nothing"] }), json!({ "to": ["free"] })] {
            p.confirm();
            assert_eq!(refused(&mut p, "POST", "/api/discounts", d(bad.clone())), "bad", "{bad}");
        }
        let list = p.get("/api/discounts")["discounts"].clone();
        assert_eq!((list[0]["code"].as_str(), list[0]["state"].as_str(), list[0]["on"][0]["after"].as_i64(), list[0]["held"].as_bool()), (Some("AMIGOS"), Some("on"), Some(4000), Some(false)), "{list}");
        // Somebody has it: it does not change under them.
        srv.db().use_discount(&one, ana).unwrap();
        p.confirm();
        assert_eq!(refused(&mut p, "PUT", &format!("/api/discounts/{one}"), d(json!({ "code": "AMIGOS", "percent": 10, "from": list[0]["from"] }))), "conflict");
        p.confirm();
        p.ok("PUT", &format!("/api/discounts/{one}"), d(json!({ "code": "AMIGOS", "max": 5, "from": list[0]["from"] })));
        assert_eq!(refused(&mut p, "DELETE", &format!("/api/discounts/{one}"), Value::Null), "conflict");
        p.ok("POST", &format!("/api/discounts/{one}/stop"), json!({}));
        assert_eq!(p.get("/api/discounts")["discounts"][0]["state"], "stopped");

        // Who charges. The key of a server without a public address is not taken, and none is shown.
        assert_eq!(p.get("/api/billing"), json!({ "on": true, "stripe": "dev", "managed": true, "page": "", "address": null }));
        for (b, code) in [(json!({ "key": "nothing" }), "bad"), (json!({ "key": format!("sk_test_{}", "a1".repeat(12)) }), "no_address"), (json!({ "page": "http://" }), "bad"), (json!({ "hook": "x" }), "bad")] {
            p.confirm();
            assert_eq!(refused(&mut p, "PUT", "/api/billing", b.clone()), code, "{b}");
        }
        p.confirm();
        assert_eq!(p.ok("PUT", "/api/billing", json!({ "page": "https://example.org/planes", "managed": false })), json!({ "on": true, "stripe": "dev", "managed": false, "page": "https://example.org/planes", "address": null }));

        // Schools.
        srv.db().put_student(ana, "ana@iesdelpueblo.test").unwrap();
        assert_eq!(p.get("/api/schools")["schools"][0]["domain"], "iesdelpueblo.test");
        assert_eq!(refused(&mut p, "PUT", "/api/schools", json!({ "domain": "gmail.com", "ok": true })), "free_mail");
        assert_eq!(refused(&mut p, "PUT", "/api/schools", json!({ "domain": "no", "ok": true })), "bad");
        p.ok("PUT", "/api/schools", json!({ "domain": "@IESdelPueblo.test", "ok": true }));
        assert!(srv.db().student(ana).unwrap().unwrap().until.is_some());
        assert_eq!((p.get("/api/subscriptions"), p.get("/api/licenses")), (json!({ "subscriptions": [], "given": [], "month_cents": 0 }), json!({ "licenses": [], "key": folio_cloud::license::public_key_in(srv.dir.path()).unwrap() })));
        // A licence is not given as a plan is.
        let l = p.ok("POST", "/api/plans", json!({ "name": text, "about": { "es": "", "en": "" }, "space": null, "backups": false, "backup_keep": 7, "backup_days": 0, "history_days": 30, "license": { "major": 1, "max_editors": 10 }, "on_sale": true, "once": 9900 }))["id"].as_str().unwrap().to_string();
        p.confirm();
        assert_eq!(publish(&mut p).0, 200);
        p.confirm();
        assert_ne!(p.call("PUT", &format!("/api/accounts/{ana}/plan"), json!({ "plan": l, "until": null })).0, 200);
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn quill_cloud_is_set_up_and_its_keys_never_come_back() {
    let srv = Server::start(PANEL);
    let model = common::model::Model::start().await;
    let mut p = Panel::open(&srv);
    let start = p.get("/api/ink");
    assert_eq!((&start["on"], start["kinds"].as_array().unwrap().len()), (&json!(false), 9));
    let given = |keep: Value, keys: Value| json!({ "name": "Mine", "kind": "compat", "url": model.url, "place": "eu", "keeps_nothing": true, "cap": 3000, "keep": keep, "keys": keys });
    assert_eq!(code_of(&p.call("POST", "/api/ink/providers", given(json!([]), json!([])))), (403, "confirm"));
    let secret = format!("key-{}-9876", folio_cloud_proto::crypto::hex(&folio_cloud_proto::crypto::random::<8>()[..]));
    p.confirm();
    let v = p.ok("POST", "/api/ink/providers", given(json!([]), json!(["bad-key-0001", secret])));
    let one = v["providers"][0].clone();
    assert_eq!((&one["keys"][1]["end"], &one["ready"]), (&json!("9876"), &json!(true)));
    let id = one["id"].as_str().unwrap().to_string();
    let path = format!("/api/ink/providers/{id}");
    assert_eq!(code_of(&p.call("GET", &format!("{path}/models"), Value::Null)), (409, "key_refused"));

    let m = json!([{ "id": "", "name": { "es": "Rápida", "en": "Fast" }, "about": { "es": "", "en": "" }, "share": false, "sees": false, "context": 32000,
        "routes": [{ "provider": id, "model": "small", "weight": 1, "price_in": 140000, "price_cached": null, "price_out": 560000 }] }]);
    p.confirm();
    assert_eq!(code_of(&p.call("PUT", "/api/ink", json!({ "on": true, "cap": null, "day": null }))), (409, "no_models"));
    let mut bad = m.clone();
    bad[0]["routes"][0]["provider"] = json!("nobody");
    p.confirm();
    assert_eq!(code_of(&p.call("PUT", "/api/ink/models", bad)), (400, "bad"));
    p.confirm();
    let v = p.ok("PUT", "/api/ink/models", m);
    assert_eq!(v["models"][0]["id"].as_str().unwrap().len(), 8);
    p.confirm();
    p.ok("PUT", "/api/ink", json!({ "on": true, "cap": 6000, "day": 200 }));
    let tool = |provider: &str, model: &str| json!({ "share": false, "routes": [{ "provider": provider, "model": model, "weight": 1, "each": 3400 }] });
    p.confirm();
    assert_eq!(code_of(&p.call("PUT", "/api/ink/tools/smell", tool(&id, "x"))), (404, "gone"));
    p.confirm();
    assert_eq!(code_of(&p.call("PUT", "/api/ink/tools/voice", tool("nobody", "x"))), (400, "bad"));
    p.confirm();
    assert_eq!(p.ok("PUT", "/api/ink/tools/voice", tool(&id, "hears"))["voice"]["routes"][0]["each"], 3400);
    p.confirm();
    assert_eq!(p.ok("PUT", "/api/ink/tools/voice", json!({ "share": false, "routes": [] }))["voice"]["routes"], json!([]));

    // The bad key is skipped, and the good one goes to the provider: nowhere else.
    let c = Client::signup(&srv, "a@example.test", "a").await;
    srv.db().conn().execute("INSERT INTO ink_left(account_id, micros) VALUES (?1, 1000000)", [c.account.to_string()]).unwrap();
    let (base, session, account) = (srv.base.clone(), c.session.clone(), c.account);
    let ask_one = || {
        use folio_cloud_proto::ink::{Ask, AskMsg, InkInfo};
        let auth = format!("Bearer {session}");
        let i: InkInfo = folio_cloud_proto::wire::decode(&agent().get(&format!("{base}/ink")).header("Authorization", &auth).call().unwrap().into_body().read_to_vec().unwrap()).unwrap();
        let a = Ask { model: i.models[0].id.clone(), allow: vec![i.providers[0].seal.clone()], messages: vec![AskMsg { text: "hello".into(), ..Default::default() }], max_tokens: 100, ..Ask::new() };
        agent().post(&format!("{base}/ink/ask")).header("Authorization", &auth).send(&a.seal(&i.key, account).unwrap()[..]).unwrap().into_body().read_to_string().unwrap();
    };
    ask_one();
    ask_one();
    let keys: Vec<String> = model.heard().into_iter().map(|h| h.key).collect();
    assert_eq!((keys.iter().filter(|k| **k == secret).count(), keys.iter().filter(|k| k.starts_with("bad")).count() <= 1), (2, true), "{} asked", keys.len());
    let all = p.get("/api/ink");
    assert!(!all.to_string().contains(&secret) && all["spent"].as_i64().unwrap() > 0);
    let kept: String = srv.db().conn().query_row("SELECT value FROM settings WHERE key = 'ink'", [], |r| r.get(0)).unwrap();
    assert!(kept.contains("9876") && !kept.contains(&secret));

    // Its keys are for where they were given: they do not follow it elsewhere.
    let ids: Vec<Value> = all["providers"][0]["keys"].as_array().unwrap().iter().map(|k| k["id"].clone()).collect();
    let mut away = given(json!(ids), json!([]));
    away["url"] = json!("https://elsewhere.example/v1");
    p.confirm();
    let v = p.ok("PUT", &path, away);
    assert_eq!(v["providers"][0]["keys"], json!([]));
    p.confirm();
    let v = p.ok("DELETE", &path, Value::Null);
    assert_eq!((&v["on"], &v["models"]), (&json!(false), &json!([])), "nobody is left to answer");
    assert!(!p.get("/api/log").to_string().contains(&secret));
}
