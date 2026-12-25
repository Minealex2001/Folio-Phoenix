//! Signing in to the website with a Folio account (`oauth/`), played from both sides: the browser's page and the
//! website's own server. The page itself runs in a real browser in `page_browser.rs`.

mod common;
#[path = "common/home.rs"]
mod own;
mod soft;

use common::*;
use folio_cloud::admin::cli;
use folio_cloud::{Access, ROUTES};
use folio_cloud_proto::crypto::{b64url, hex, random, unb64url};
use p256::ecdsa::signature::Verifier as _;
use p256::ecdsa::{Signature, VerifyingKey};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use soft::*;

const BACK: &str = "https://example.org/api/cb";

/// A website, as its server sees it.
struct Site {
    base: String,
    /// The server's name in the browser.
    origin: String,
    id: String,
    secret: String,
}

/// One sign-in from the website: what it keeps until the browser comes back.
struct Try {
    verifier: String,
    state: String,
    nonce: String,
}

impl Site {
    fn new(srv: &Server) -> Site {
        let (id, secret) = srv.db().put_web_client("web", &[BACK, "http://localhost:3000/cb"]).unwrap();
        Site { base: srv.base.clone(), origin: srv.base.replace("127.0.0.1", "localhost"), id, secret }
    }

    fn start(&self) -> (Try, Vec<(&'static str, String)>) {
        let r = || hex(&random::<32>()[..]);
        let t = Try { verifier: r(), state: r(), nonce: r() };
        let q = vec![
            ("client_id", self.id.clone()),
            ("redirect_uri", BACK.into()),
            ("response_type", "code".into()),
            ("scope", "openid email account:read billing".into()),
            ("state", t.state.clone()),
            ("nonce", t.nonce.clone()),
            ("code_challenge", b64url(&Sha256::digest(t.verifier.as_bytes()))),
            ("code_challenge_method", "S256".into()),
        ];
        (t, q)
    }

    /// `GET /oauth/authorize`: status, `Location` and body.
    fn authorize(&self, q: &[(&str, String)]) -> (u16, String, String) {
        let r = agent().get(&format!("{}/oauth/authorize", self.origin)).query_pairs(q.iter().map(|(k, v)| (*k, v.as_str()))).header("Accept-Language", "es-ES").call().unwrap();
        let to = r.headers().get("location").map(|l| l.to_str().unwrap().to_string()).unwrap_or_default();
        (r.status().as_u16(), to, r.into_body().read_to_string().unwrap())
    }

    /// The page, open: its flow.
    fn page(&self) -> (Try, String) {
        let (t, q) = self.start();
        let (s, _, html) = self.authorize(&q);
        assert!(s == 200 && html.contains("<b>example.org</b>") && html.contains("Entrar en Folio"), "{s} {html}");
        (t, html.split_once("data-flow=\"").unwrap().1.split('"').next().unwrap().to_string())
    }

    /// A call of the page.
    fn call(&self, what: &str, body: Value) -> (u16, Value) {
        self.call_from(&self.origin, what, body)
    }

    fn call_from(&self, origin: &str, what: &str, body: Value) -> (u16, Value) {
        json_of(agent().post(&format!("{}/oauth/page/{what}", self.base)).header("Origin", origin).header("Content-Type", "application/json").send(body.to_string()).unwrap())
    }

    fn mail_code(&self, email: &str) -> String {
        json_of(agent().get(&format!("{}/dev/last-code", self.base)).query("email", email).call().unwrap()).1["code"].as_str().unwrap().to_string()
    }

    /// Up to the code the browser brings back.
    fn sign_in(&self, email: &str) -> (Try, String) {
        let (t, flow) = self.page();
        assert_eq!(self.call("email", json!({ "flow": flow, "email": email })), (200, json!({ "view": "code" })));
        let (s, mut r) = self.call("code", json!({ "flow": flow, "code": self.mail_code(email) }));
        assert_eq!(s, 200);
        if r["view"] == "new" {
            r = self.call("create", json!({ "flow": flow })).1;
        }
        let code = answer(&t, &self.origin, r["redirect"].as_str().unwrap(), "code");
        (t, code)
    }

    fn post(&self, path: &str, f: &[(&str, &str)]) -> (u16, Value) {
        json_of(agent().post(&format!("{}{path}", self.base)).header("Authorization", &self.basic()).send_form(f.iter().copied()).unwrap())
    }

    fn basic(&self) -> String {
        // (no base64 crate here: the alphabet differs from b64url in two letters, and the padding is optional)
        format!("Basic {}", b64url(format!("{}:{}", self.id, self.secret).as_bytes()).replace('-', "+").replace('_', "/"))
    }

    fn exchange(&self, t: &Try, code: &str) -> (u16, Value) {
        self.post("/oauth/token", &[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", BACK), ("code_verifier", &t.verifier)])
    }

    fn refresh(&self, token: &str) -> (u16, Value) {
        self.post("/oauth/token", &[("grant_type", "refresh_token"), ("refresh_token", token)])
    }

    fn get(&self, path: &str, token: &str) -> (u16, Value) {
        json_of(agent().get(&format!("{}{path}", self.base)).header("Authorization", &format!("Bearer {token}")).call().unwrap())
    }
}

fn json_of(r: ureq::http::Response<ureq::Body>) -> (u16, Value) {
    let s = r.status().as_u16();
    (s, serde_json::from_str(&r.into_body().read_to_string().unwrap()).unwrap_or(Value::Null))
}

/// The answer in the address the browser is sent to, with everything a website checks first.
fn answer(t: &Try, issuer: &str, to: &str, what: &str) -> String {
    let q = to.strip_prefix(BACK).and_then(|q| q.strip_prefix('?')).unwrap_or_else(|| panic!("{to}"));
    let get = |k: &str| q.split('&').find_map(|p| p.strip_prefix(&format!("{k}="))).unwrap_or_else(|| panic!("no {k} in {to}")).to_string();
    assert_eq!(get("state"), t.state);
    assert_eq!(get("iss"), issuer.replace(':', "%3A").replace('/', "%2F"));
    get(what)
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_else(|| panic!("no {k} in {v}"))
}

/// Everything here is blocking: the servers are other processes.
async fn blocking(f: impl FnOnce() + Send + 'static) {
    tokio::task::spawn_blocking(f).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn from_the_button_to_the_account() {
    let srv = Server::start(&[]);
    blocking(move || {
        let site = Site::new(&srv);
        let (_, d) = json_of(agent().get(&format!("{}/.well-known/openid-configuration", site.base)).call().unwrap());
        assert_eq!((text(&d, "issuer"), text(&d, "token_endpoint")), (site.origin.as_str(), format!("{}/oauth/token", site.origin).as_str()));

        // An address without an account: nothing is made until the person says so.
        let (t, flow) = site.page();
        site.call("email", json!({ "flow": flow, "email": "ana@example.test" }));
        assert_eq!(site.call("code", json!({ "flow": flow, "code": site.mail_code("ana@example.test") })), (200, json!({ "view": "new" })));
        assert_eq!(srv.db().account_by_email("ana@example.test").unwrap(), None);
        let to = site.call("create", json!({ "flow": flow })).1;
        let code = answer(&t, &site.origin, text(&to, "redirect"), "code");
        let account = srv.db().account_by_email("ana@example.test").unwrap().expect("created").to_string();
        let (s, tokens) = site.exchange(&t, &code);
        assert_eq!((s, text(&tokens, "scope"), text(&tokens, "token_type"), &tokens["expires_in"]), (200, "openid email account:read billing", "Bearer", &json!(3600)));

        // The id_token, checked with the published key alone.
        let id_token = text(&tokens, "id_token").to_string();
        let (signed, sig) = id_token.rsplit_once('.').unwrap();
        let (head, claims) = signed.split_once('.').unwrap();
        let part = |p: &str| serde_json::from_slice::<Value>(&unb64url(p).unwrap()).unwrap();
        let (_, keys) = json_of(agent().get(text(&d, "jwks_uri")).call().unwrap());
        let k = &keys["keys"][0];
        assert_eq!((part(head)["alg"].as_str(), &part(head)["kid"], k.get("d")), (Some("ES256"), &k["kid"], None));
        let point = [vec![4], unb64url(text(k, "x")).unwrap(), unb64url(text(k, "y")).unwrap()].concat();
        VerifyingKey::from_sec1_bytes(&point).unwrap().verify(signed.as_bytes(), &Signature::from_slice(&unb64url(sig).unwrap()).unwrap()).unwrap();
        let c = part(claims);
        assert_eq!((text(&c, "iss"), text(&c, "sub"), text(&c, "aud"), text(&c, "nonce"), text(&c, "email")), (site.origin.as_str(), account.as_str(), site.id.as_str(), t.nonce.as_str(), "ana@example.test"));
        assert!(c["exp"].as_i64().unwrap() > c["iat"].as_i64().unwrap() && c["auth_time"].as_i64().unwrap() <= c["iat"].as_i64().unwrap());

        let access = text(&tokens, "access_token");
        assert_eq!(site.get("/oauth/userinfo", access), (200, json!({ "sub": account, "email": "ana@example.test", "email_verified": true })));
        let (s, a) = site.get("/web/v1/account", access);
        assert_eq!((s, text(&a, "id"), text(&a, "state"), text(&a["plan"], "id"), &a["space"]["used_bytes"]), (200, account.as_str(), "new", "free", &json!(0)));

        // The same person again: the same account, with no question.
        let (t, code) = site.sign_in("Ana@Example.test");
        assert_eq!(site.get("/web/v1/account", text(&site.exchange(&t, &code).1, "access_token")).1["id"], account.as_str());

        // Its tokens are nowhere on the disk.
        std::thread::sleep(std::time::Duration::from_millis(2500)); // the log is written every now and then
        let secret = |n: &'static str, v: &str| (n, v.as_bytes().to_vec());
        assert_not_stored(srv.dir.path(), &[secret("the access token", access), secret("the refresh token", text(&tokens, "refresh_token")), secret("the client's secret", &site.secret), secret("a code", &code)]);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_token_of_the_website_opens_nothing_else() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "ana@example.test", "a").await;
    a.create_local();
    let nb = a.publish().await;
    let session = a.session.clone();
    blocking(move || {
        let site = Site::new(&srv);
        let (t, code) = site.sign_in("ana@example.test");
        let (_, tokens) = site.exchange(&t, &code);
        let access = text(&tokens, "access_token");
        assert_eq!(site.get("/web/v1/account", access).1["state"], "ready");
        for (method, path, need) in ROUTES {
            if matches!(need, Access::Public | Access::Website) || path.starts_with("/dev/") {
                continue;
            }
            let path = path.replace("{notebook}", &nb.to_string()).replace("{id}", &nb.to_string()).replace("{blob}", "x").replace("{doc_key}", "x").replace("{cred}", "x");
            for token in [access, text(&tokens, "refresh_token"), text(&tokens, "id_token")] {
                let r = ureq::http::Request::builder().method(*method).uri(format!("{}{path}", site.base)).header("Authorization", format!("Bearer {token}")).body(Vec::<u8>::new()).unwrap();
                assert_eq!(agent().run(r).map(|r| r.status().as_u16()).unwrap(), 401, "{method} {path}");
            }
        }
        // Nor does a device's session, or a token of another kind, pass for the website's.
        for token in [session.as_str(), text(&tokens, "refresh_token"), text(&tokens, "id_token"), "a.b.c.d", ""] {
            for path in ["/web/v1/account", "/oauth/userinfo"] {
                assert_eq!(site.get(path, token).0, 401, "{path}");
            }
        }
        // Without its scope, not even the account.
        let (t, mut q) = site.start();
        q.iter_mut().find(|p| p.0 == "scope").unwrap().1 = "openid".into();
        let html = site.authorize(&q).2;
        let flow = html.split_once("data-flow=\"").unwrap().1.split('"').next().unwrap().to_string();
        site.call("email", json!({ "flow": flow, "email": "ana@example.test" }));
        let to = site.call("code", json!({ "flow": flow, "code": site.mail_code("ana@example.test") })).1;
        let (_, tokens) = site.exchange(&t, &answer(&t, &site.origin, text(&to, "redirect"), "code"));
        let (s, e) = site.get("/web/v1/account", text(&tokens, "access_token"));
        assert_eq!((s, text(&e["error"], "code")), (403, "insufficient_scope"));
        assert_eq!(site.get("/oauth/userinfo", text(&tokens, "access_token")).1.as_object().unwrap().len(), 1, "only who it is");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn requests_that_are_not_right() {
    let srv = Server::start(&[]);
    blocking(move || {
        let site = Site::new(&srv);
        let with = |k: &str, v: &str| {
            let (t, mut q) = site.start();
            q.retain(|p| p.0 != k);
            if !v.is_empty() {
                q.push((Box::leak(k.to_string().into_boxed_str()), v.to_string()));
            }
            (t, site.authorize(&q))
        };
        // Nobody is sent to an address that is not the website's.
        for (k, v) in [("client_id", "x"), ("client_id", ""), ("redirect_uri", ""), ("redirect_uri", "https://example.org/api/cb/"), ("redirect_uri", "https://evil.example/cb"), ("response_mode", "fragment")] {
            let (s, to, html) = with(k, v).1;
            assert!(s == 400 && to.is_empty() && html.contains("data-view=\"expired\"") && html.contains("Vuelve a la web"), "{k}={v}: {s} {to}");
        }
        let (_, mut q) = site.start();
        q.push(("redirect_uri", "https://evil.example/cb".into()));
        assert_eq!(site.authorize(&q).0, 400, "twice");
        // The rest goes back to it.
        for (k, v, error) in [
            ("response_type", "token", "unsupported_response_type"),
            ("scope", "email", "invalid_scope"),
            ("code_challenge", "", "invalid_request"),
            ("code_challenge", "abc", "invalid_request"),
            ("code_challenge_method", "plain", "invalid_request"),
            ("code_challenge_method", "", "invalid_request"),
            ("prompt", "none", "login_required"),
            ("request", "x", "request_not_supported"),
        ] {
            let (t, (s, to, _)) = with(k, v);
            assert_eq!((s, answer(&t, &site.origin, &to, "error").as_str()), (303, error), "{k}={v}");
        }
        assert_eq!(with("prompt", "login").1.0, 200);
        assert!(with("ui_locales", "fr en").1.2.contains("Sign in to Folio"));

        // The page's calls, from another page or for a flow that is not there.
        let (t, flow) = site.page();
        assert_eq!(site.call_from("https://example.org", "email", json!({ "flow": flow, "email": "a@example.test" })).0, 403);
        assert_eq!(site.call("email", json!({ "flow": folio_cloud_proto::Uuid::new_v4(), "email": "a@example.test" })).0, 410);
        assert_eq!(site.call("email", json!({ "flow": flow, "email": "nobody" })).0, 400);
        assert_eq!(site.call("code", json!({ "flow": flow, "code": "12345678" })).0, 410, "none was asked");
        assert_eq!(site.call("create", json!({ "flow": flow })).0, 410, "no address was proved");
        let (_, to) = site.call("cancel", json!({ "flow": flow }));
        assert_eq!(answer(&t, &site.origin, text(&to, "redirect"), "error"), "access_denied");
        assert_eq!(site.call("email", json!({ "flow": flow, "email": "a@example.test" })).0, 410, "it is over");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn codes_are_for_one_page_and_a_few_tries() {
    let srv = Server::start(&[]);
    let app_code = code(&srv, "ana@example.test").await;
    blocking(move || {
        let site = Site::new(&srv);
        let (_, one) = site.page();
        let (_, two) = site.page();
        let send = |flow: &str| site.call("email", json!({ "flow": flow, "email": "ana@example.test" }));
        let try_code = |flow: &str, c: &str| site.call("code", json!({ "flow": flow, "code": c })).0;
        send(&one);
        let first = site.mail_code("ana@example.test");
        send(&two);
        // The app's code, or another page's, is not this one's; and asking here does not spoil the app's.
        assert_eq!(try_code(&two, &app_code), 401);
        assert_eq!(try_code(&two, &first), 401);
        let app = |c: &str| {
            let b = folio_cloud_proto::wire::encode(&folio_cloud_proto::api::EmailVerify { email: "ana@example.test".into(), code: c.into(), device: folio_cloud_proto::Uuid::new_v4(), label: "x".into(), device_key: [7; 32] });
            agent().post(&format!("{}/auth/email/verify", site.base)).send(&b[..]).unwrap().status().as_u16()
        };
        assert_eq!(app(&first), 401);
        assert_eq!(app(&app_code), 200);
        // To another address on the same page, the first one's code is no longer good.
        site.call("email", json!({ "flow": one, "email": "bea@example.test" }));
        assert_eq!(try_code(&one, &first), 401);
        let right = site.mail_code("bea@example.test");
        let wrong = format!("{:08}", (right.parse::<u32>().unwrap() + 1) % 100_000_000);
        for _ in 0..4 {
            assert_eq!(try_code(&one, &wrong), 401);
        }
        assert_eq!(try_code(&one, &right), 404, "no more tries");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_website_gets_tokens_and_once() {
    let srv = Server::start(&[]);
    blocking(move || {
        let site = Site::new(&srv);
        let (other_id, other_secret) = srv.db().put_web_client("other", &[BACK]).unwrap();
        let other = Site { id: other_id, secret: other_secret, base: site.base.clone(), origin: site.origin.clone() };
        let error = |r: (u16, Value)| (r.0, text(&r.1, "error").to_string());
        let grant = |s: u16| (s, "invalid_grant".to_string());

        let (t, code) = site.sign_in("ana@example.test");
        assert_eq!(error(other.exchange(&t, &code)), grant(400), "another website");
        let bad = Site { secret: "x".into(), id: site.id.clone(), base: site.base.clone(), origin: site.origin.clone() };
        assert_eq!(error(bad.exchange(&t, &code)), (401, "invalid_client".into()));
        let (_, mut tokens) = site.exchange(&t, &code);
        assert!(tokens["id_token"].is_string(), "what others tried did not spend it");
        // Used again: what it opened ends.
        assert_eq!(error(site.exchange(&t, &code)), grant(400));
        assert_eq!(site.get("/web/v1/account", text(&tokens, "access_token")).0, 401);

        // The wrong verifier or address spends it.
        let (mut t, code) = site.sign_in("ana@example.test");
        let good = std::mem::replace(&mut t.verifier, "x".repeat(43));
        assert_eq!(error(site.exchange(&t, &code)), grant(400));
        t.verifier = good;
        assert_eq!(error(site.exchange(&t, &code)), grant(400));

        // Renewing: the old access token ends, the refresh token changes, and two at once agree.
        let (t, code) = site.sign_in("ana@example.test");
        // (the secret in the form, the other way libraries send it)
        let f = [("grant_type", "authorization_code"), ("code", code.as_str()), ("redirect_uri", BACK), ("code_verifier", t.verifier.as_str()), ("client_id", site.id.as_str()), ("client_secret", site.secret.as_str())];
        tokens = json_of(agent().post(&format!("{}/oauth/token", site.base)).send_form(f).unwrap()).1;
        let first = text(&tokens, "refresh_token").to_string();
        assert_eq!(error(other.refresh(&first)), grant(400));
        let (s, second) = site.refresh(&first);
        assert!(s == 200 && second["refresh_token"] != tokens["refresh_token"] && second["access_token"] != tokens["access_token"]);
        assert_eq!(site.refresh(&first).1, second);
        assert_eq!(site.get("/web/v1/account", text(&second, "access_token")).0, 200);
        // Signing out.
        assert_eq!(other.post("/oauth/revoke", &[("token", &first)]).0, 200);
        assert_eq!(site.get("/web/v1/account", text(&second, "access_token")).0, 200, "not by another website");
        assert_eq!(site.post("/oauth/revoke", &[("token", text(&second, "refresh_token"))]).0, 200);
        assert_eq!(site.get("/web/v1/account", text(&second, "access_token")).0, 401);
        assert_eq!(error(site.refresh(text(&second, "refresh_token"))), grant(400));
        assert_eq!(site.post("/oauth/revoke", &[("token", "nonsense")]).0, 200);

        assert_eq!(error(site.post("/oauth/token", &[("grant_type", "password")])), (400, "unsupported_grant_type".into()));
        assert_eq!(error(site.post("/oauth/token", &[("grant_type", "refresh_token"), ("grant_type", "refresh_token")])), (400, "invalid_request".into()));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn suspended_deleted_and_not_invited() {
    let srv = Server::start(&[]);
    blocking(move || {
        let site = Site::new(&srv);
        let (t, code) = site.sign_in("ana@example.test");
        let (_, tokens) = site.exchange(&t, &code);
        let access = text(&tokens, "access_token");
        let ana = srv.db().account_by_email("ana@example.test").unwrap().unwrap();
        let (t, pending) = site.sign_in("ana@example.test");
        srv.db().set_suspended(ana, true).unwrap();
        assert_eq!(site.get("/web/v1/account", access).0, 401);
        assert_eq!(site.exchange(&t, &pending).0, 400, "suspended before the exchange");
        let (t, flow) = site.page();
        site.call("email", json!({ "flow": flow, "email": "ana@example.test" }));
        assert_eq!(site.call("code", json!({ "flow": flow, "code": site.mail_code("ana@example.test") })), (200, json!({ "view": "suspended" })));
        assert_eq!(answer(&t, &site.origin, text(&site.call("cancel", json!({ "flow": flow })).1, "redirect"), "error"), "access_denied");
        srv.db().set_suspended(ana, false).unwrap();
        assert_eq!(site.get("/web/v1/account", access).0, 200);
        // Signed out everywhere by an administrator, and deleted.
        srv.db().sign_out(ana, None).unwrap();
        assert_eq!(site.get("/web/v1/account", access).0, 401);
        let (t, code) = site.sign_in("ana@example.test");
        let (_, tokens) = site.exchange(&t, &code);
        srv.db().purge_account(ana).unwrap();
        assert_eq!(site.get("/oauth/userinfo", text(&tokens, "access_token")).0, 401);

        // Only by invitation: the page answers the same, and no code goes out.
        srv.db().set_setting("registration_open", "0").unwrap();
        let (_, flow) = site.page();
        assert_eq!(site.call("email", json!({ "flow": flow, "email": "eve@example.test" })), (200, json!({ "view": "code" })));
        assert_eq!(site.call("code", json!({ "flow": flow, "code": "12345678" })).0, 404);

        // The terminal.
        let dir = srv.dir.path();
        cli::web(dir, &["add", "tienda", "https://example.org/x"]).unwrap();
        assert!(cli::web(dir, &["add", "tienda", "http://example.org/x"]).is_err() && cli::web(dir, &["add", "x"]).is_err() && cli::web(dir, &["remove", "x"]).is_err());
        cli::web(dir, &["remove", "web"]).unwrap();
        assert_eq!(srv.db().web_clients().unwrap().iter().map(|c| c.name.clone()).collect::<Vec<_>>(), ["tienda"]);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_passkey() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "ana@example.test", "a").await;
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    let soft = Soft::new(Prf::OnUse);
    a.acct.add_passkey(&soft.provider(), 0, "PC").await.unwrap();
    let account = a.account;
    blocking(move || {
        let site = Site::new(&srv);
        let sign = |site: &Site, flow: &str| {
            let (s, options) = site.call("passkey/options", json!({ "flow": flow }));
            assert!(s == 200 && options.pointer("/publicKey/extensions/prf").is_none(), "what opens the notes is not asked for");
            let mut c = soft.sign(&options, &site.origin);
            c["clientExtensionResults"] = json!({});
            c.to_string()
        };
        let (t, flow) = site.page();
        let c = sign(&site, &flow);
        // For another page's challenge it is refused.
        let (_, two) = site.page();
        site.call("passkey/options", json!({ "flow": two }));
        assert_eq!(site.call("passkey/finish", json!({ "flow": two, "credential": c })).0, 401);
        let (_, to) = site.call("passkey/finish", json!({ "flow": flow, "credential": c }));
        let (_, tokens) = site.exchange(&t, &answer(&t, &site.origin, text(&to, "redirect"), "code"));
        assert_eq!(site.get("/web/v1/account", text(&tokens, "access_token")).1["id"], account.to_string());
    })
    .await;
}

// ------------------------------------------------------------------ buying (docs/FOLIO_CLOUD_WEB.md, 5 and 6)

/// Somebody signed in to the website, who buys.
struct Buyer {
    site: Site,
    token: String,
    account: folio_cloud_proto::Uuid,
}

const HOME: &str = "https://example.org/cuenta";

impl Buyer {
    fn new(srv: &Server, email: &str) -> Buyer {
        let site = Site::new(srv);
        let (t, mut q) = site.start();
        q.iter_mut().find(|p| p.0 == "scope").unwrap().1 = "openid account:read billing licenses".into();
        let html = site.authorize(&q).2;
        let flow = html.split_once("data-flow=\"").unwrap().1.split('"').next().unwrap().to_string();
        site.call("email", json!({ "flow": flow, "email": email }));
        let mut r = site.call("code", json!({ "flow": flow, "code": site.mail_code(email) })).1;
        if r["view"] == "new" {
            r = site.call("create", json!({ "flow": flow })).1;
        }
        let token = text(&site.exchange(&t, &answer(&t, &site.origin, text(&r, "redirect"), "code")).1, "access_token").to_string();
        Buyer { site, token, account: srv.db().account_by_email(email).unwrap().unwrap() }
    }

    fn post(&self, path: &str, body: Value) -> (u16, Value) {
        self.post_as(path, body, &folio_cloud_proto::Uuid::new_v4().to_string())
    }

    fn post_as(&self, path: &str, body: Value, idem: &str) -> (u16, Value) {
        let r = agent().post(&format!("{}/web/v1/{path}", self.site.base)).header("Authorization", &format!("Bearer {}", self.token)).header("Idempotency-Key", idem).header("Content-Type", "application/json");
        json_of(r.send(body.to_string()).unwrap())
    }

    fn ok(&self, path: &str, body: Value) -> Value {
        let (s, v) = self.post(path, body);
        assert_eq!(s, 200, "{path}: {v}");
        v
    }

    fn no(&self, path: &str, body: Value) -> String {
        let (s, v) = self.post(path, body);
        assert!((400..500).contains(&s), "{path}: {s} {v}");
        text(&v["error"], "code").to_string()
    }

    fn plan(&self) -> Value {
        self.site.get("/web/v1/account", &self.token).1["plan"].clone()
    }

    fn checkout(&self, price: &str, more: Value) -> Value {
        let mut b = json!({ "price_id": price, "return_url": HOME, "cancel_url": HOME });
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    }

    /// A button of the pretend Stripe: where it leads.
    fn press(&self, url: &str, what: &str) -> String {
        let r = agent().post(&url.replace("localhost", "127.0.0.1")).send_form([("do", what)]).unwrap();
        assert_eq!(r.status().as_u16(), 303, "{what}");
        r.headers()["location"].to_str().unwrap().to_string()
    }

    fn buy(&self, price: &str, more: Value) {
        let v = self.ok("checkout", self.checkout(price, more));
        assert_eq!(self.press(text(&v, "url"), "pay"), HOME);
    }

    /// Something done in Stripe's page of what one pays.
    fn manage(&self, srv: &Server, what: &str) {
        let url = self.ok("portal", json!({ "return_url": HOME }));
        let id = srv.db().subs().unwrap().into_iter().find(|s| s.account == self.account).unwrap().id;
        self.press(text(&url, "url"), &format!("{what}:{id}"));
    }
}

fn plan(name: &str, f: impl FnOnce(&mut folio_cloud::plans::Plan)) -> folio_cloud::plans::Plan {
    let mut p = folio_cloud::plans::Plan { name: folio_cloud::plans::Text { es: name.into(), en: name.into() }, history_days: 180, on_sale: true, ..Default::default() };
    f(&mut p);
    p
}

/// What there is to buy in these tests.
fn shop(srv: &Server) -> Value {
    let db = srv.db();
    for (id, p) in [
        ("personal", plan("Personal", |p| (p.month, p.year, p.space) = (Some(500), Some(5000), Some(10 << 30)))),
        ("student", plan("Estudiante", |p| (p.year, p.student) = (Some(2500), true))),
        ("teams", plan("Teams", |p| (p.month, p.team, p.space) = (Some(800), true, Some(20 << 30)))),
        ("ink", plan("Tintero", |p| (p.once, p.pack) = (Some(499), Some(1000)))),
        ("self10", plan("Licencia", |p| (p.once, p.license) = (Some(9900), Some(folio_cloud::plans::Edition { major: 1, max_editors: Some(10) })))),
    ] {
        db.set_draft(id, Some(&p)).unwrap();
    }
    db.publish_plans().unwrap();
    catalog(srv)
}

fn catalog(srv: &Server) -> Value {
    json_of(agent().get(&format!("{}/web/v1/catalog", srv.base)).call().unwrap()).1
}

fn price(c: &Value, plan: &str, every: Value) -> Value {
    let p = c["products"].as_array().unwrap().iter().find(|p| p["id"] == plan).unwrap_or_else(|| panic!("no {plan} in {c}"));
    p["prices"].as_array().unwrap().iter().find(|p| p["interval"] == every).unwrap().clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_plan_is_bought_changed_and_ended() {
    let srv = Server::start(&[]);
    blocking(move || {
        let c = shop(&srv);
        assert_eq!((c["on"].as_bool(), text(&c["products"][0], "id")), (Some(true), "free"), "{c}");
        let ana = Buyer::new(&srv, "ana@example.test");
        assert_eq!(ana.plan()["status"], "none");
        let year = text(&price(&c, "personal", json!("year")), "id").to_string();
        assert_eq!(ana.ok("quote", json!({ "price_id": year }))["amount_cents"], 5000);
        assert_eq!(ana.no("quote", json!({ "price_id": year, "seats": 3 })), "bad_request", "seats are of teams");
        assert_eq!(ana.no("portal", json!({ "return_url": HOME })), "nothing_to_manage");
        // Only to a page of the website.
        for bad in ["https://evil.example/", "https://example.org.evil.example/", "javascript:alert(1)", "https://example.org@evil.example/"] {
            assert_eq!(ana.no("checkout", ana.checkout(&year, json!({ "return_url": bad }))), "bad_request", "{bad}");
        }

        // The same click twice is the same payment; another one closes it.
        let b = ana.checkout(&year, json!({}));
        let (_, one) = ana.post_as("checkout", b.clone(), "the-same-click");
        assert_eq!(ana.post_as("checkout", b.clone(), "the-same-click").1, one);
        assert_eq!(ana.post_as("checkout", ana.checkout(text(&price(&c, "personal", json!("month")), "id"), json!({})), "the-same-click").0, 400);
        let two = ana.ok("checkout", b.clone());
        assert_ne!(one["url"], two["url"]);
        assert!(agent().get(&text(&one, "url").replace("localhost", "127.0.0.1")).call().unwrap().into_body().read_to_string().unwrap().contains("ya no está abierto"));
        assert_eq!(ana.press(text(&two, "url"), "cancel"), HOME);
        assert_eq!(ana.plan()["id"], "free");
        ana.press(text(&two, "url"), "pay");

        let p = ana.plan();
        assert_eq!((text(&p, "id"), text(&p, "status"), &p["price"]["amount_cents"], &p["seats"]), ("personal", "active", &json!(5000), &Value::Null));
        assert_eq!(srv.db().quota_of(ana.account, 1).unwrap(), 10 << 30);
        assert_eq!(ana.no("checkout", b), "already_subscribed");
        // Dearer from now on, not for who has it.
        srv.db().set_draft("personal", Some(&plan("Personal", |p| (p.year, p.space) = (Some(6000), Some(10 << 30))))).unwrap();
        srv.db().publish_plans().unwrap();
        assert_eq!((ana.plan()["price"]["amount_cents"].as_i64(), price(&catalog(&srv), "personal", json!("year"))["amount_cents"].as_i64()), (Some(5000), Some(6000)));
        assert_eq!(ana.no("quote", json!({ "price_id": year })), "not_for_sale");

        ana.manage(&srv, "late");
        assert_eq!((ana.plan()["status"].as_str(), ana.plan()["id"].as_str()), (Some("past_due"), Some("personal")));
        ana.manage(&srv, "resume");
        ana.manage(&srv, "stop");
        let p = ana.plan();
        assert!(p["status"] == "cancelled" && p["id"] == "personal" && p["ends_ms"].is_i64() && p["renews_ms"].is_null(), "{p}");
        ana.manage(&srv, "resume");
        assert_eq!(ana.plan()["status"], "active");
        ana.manage(&srv, "over");
        assert_eq!((ana.plan()["id"].as_str(), ana.plan()["status"].as_str()), (Some("free"), Some("none")));
        // Its pages' versions wait a month.
        assert_eq!(srv.db().history_until_lately(ana.account).unwrap(), 180);
        // And it can be bought again.
        ana.buy(text(&price(&catalog(&srv), "personal", json!("year")), "id"), json!({}));
        assert_eq!(ana.plan()["price"]["amount_cents"], 6000);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn discounts_seats_and_licences() {
    use folio_cloud::billing::offers::Discount;
    let srv = Server::start(&[]);
    blocking(move || {
        let c = shop(&srv);
        let year = text(&price(&c, "personal", json!("year")), "id").to_string();
        let long_ago = folio_log::now_ms() - 40 * 86_400_000;
        srv.db().conn().execute("UPDATE prices SET from_ms = ?1", [long_ago]).unwrap();
        let d = |f: &dyn Fn(&mut Discount)| {
            let mut d = Discount { name: "Estreno".into(), to: Some(vec!["personal".into()]), from: folio_log::now_ms() - 1000, month: true, year: true, payments: Some(1), ..Default::default() };
            f(&mut d);
            d
        };
        srv.db().put_discount("aaaa", &d(&|d| d.percent = Some(20))).unwrap();
        srv.db().put_discount("bbbb", &d(&|d| (d.percent, d.code, d.max) = (Some(50), Some("AMIGOS".into()), Some(1)))).unwrap();
        let o = price(&catalog(&srv), "personal", json!("year"))["offer"].clone();
        assert_eq!((o["amount_cents"].as_i64(), o["was_cents"].as_i64()), (Some(4000), Some(5000)), "{o}");

        let (ana, bea) = (Buyer::new(&srv, "ana@example.test"), Buyer::new(&srv, "bea@example.test"));
        assert_eq!(ana.no("quote", json!({ "price_id": year, "code": "NADA" })), "code_invalid");
        let q = ana.ok("quote", json!({ "price_id": year, "code": " amigos" }));
        assert_eq!((q["amount_cents"].as_i64(), q["normal_cents"].as_i64(), q["payments"].as_i64()), (Some(2500), Some(5000), Some(1)));
        // The only one is hers while she pays, and after.
        let v = ana.ok("checkout", ana.checkout(&year, json!({ "code": "AMIGOS" })));
        assert_eq!(bea.no("quote", json!({ "price_id": year, "code": "AMIGOS" })), "code_invalid");
        ana.press(text(&v, "url"), "pay");
        assert_eq!(ana.plan()["price"]["amount_cents"], 5000, "what the next payment is");
        assert_eq!(bea.no("quote", json!({ "price_id": year, "code": "AMIGOS" })), "code_invalid");
        // Nobody gets the same one twice.
        ana.manage(&srv, "over");
        assert_eq!(ana.no("quote", json!({ "price_id": year, "code": "AMIGOS" })), "code_invalid");

        // By editor.
        let team = text(&price(&c, "teams", json!("month")), "id").to_string();
        assert_eq!(bea.ok("quote", json!({ "price_id": team, "seats": 3 }))["amount_cents"], 2400);
        bea.buy(&team, json!({ "seats": 3 }));
        assert_eq!((bea.plan()["seats"].as_i64(), srv.db().seats_of(bea.account).unwrap()), (Some(3), Some(3)));
        bea.manage(&srv, "more");
        assert_eq!(srv.db().seats_of(bea.account).unwrap(), Some(4));

        // A licence is no plan, and it is bought once.
        let one = text(&price(&c, "self10", Value::Null), "id").to_string();
        bea.buy(&one, json!({}));
        assert_eq!(bea.plan()["id"], "teams");
        let l = bea.site.get("/web/v1/licenses", &bea.token).1["licenses"][0].clone();
        assert_eq!((text(&l, "product"), l["max_editors"].as_i64(), text(&l, "status")), ("self10", Some(10), "unused"));
        let payment: String = srv.db().conn().query_row("SELECT payment FROM licenses", [], |r| r.get(0)).unwrap();
        bea.press(&format!("{}/dev/stripe/{payment}", bea.site.origin), "refund");
        assert_eq!(bea.site.get("/web/v1/licenses", &bea.token).1["licenses"][0]["status"], "refunded");

        // Nor is ink, which is bought as many times as wanted.
        let ink = c["products"].as_array().unwrap().iter().find(|p| p["id"] == "ink").unwrap();
        assert_eq!((text(ink, "kind"), ink["drops"].as_i64()), ("ink", Some(1000)));
        let one = text(&price(&c, "ink", Value::Null), "id").to_string();
        bea.buy(&one, json!({}));
        bea.buy(&one, json!({}));
        let left = || srv.db().conn().query_row("SELECT micros FROM ink_left", [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!((left(), bea.plan()["id"].as_str().unwrap()), (2_000_000, "teams"));
        let payment: String = srv.db().conn().query_row("SELECT payment FROM ink_orders LIMIT 1", [], |r| r.get(0)).unwrap();
        bea.press(&format!("{}/dev/stripe/{payment}", bea.site.origin), "refund");
        assert_eq!(left(), 1_000_000);
        let account = || bea.site.get("/web/v1/account", &bea.token).1["ink"].clone();
        assert_eq!(account(), Value::Null, "nothing about it until it is on");
        srv.db().set_ink_setup(&folio_cloud::ink::Setup { on: true, ..Default::default() }).unwrap();
        assert_eq!((account()["bought"].as_i64(), account()["month"].as_i64()), (Some(1000), Some(0)));

        // Stripe's notices are signed; there is no secret here, so none is good.
        let r = agent().post(&format!("{}/billing/webhook/stripe", srv.base)).header("Stripe-Signature", "t=1,v1=00").send("{}").unwrap();
        assert_eq!(r.status().as_u16(), 400);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_students_plan_is_for_who_studies() {
    let srv = Server::start(&[]);
    blocking(move || {
        let c = shop(&srv);
        let year = text(&price(&c, "student", json!("year")), "id").to_string();
        let ana = Buyer::new(&srv, "ana@example.test");
        assert_eq!(ana.no("checkout", ana.checkout(&year, json!({}))), "student_required");
        assert_eq!(ana.no("student/start", json!({ "email": "ana@gmail.com" })), "not_academic");
        // A university of anywhere, a school of Spain.
        for (who, at) in [(&ana, "ana@alu.murciaeduca.es"), (&Buyer::new(&srv, "bea@example.test"), "bea@ox.ac.uk")] {
            who.ok("student/start", json!({ "email": at }));
            assert_eq!(who.no("student/verify", json!({ "code": "00000000" })), "wrong_code");
            let v = who.ok("student/verify", json!({ "code": who.site.mail_code(at) }));
            assert!(v["until_ms"].is_i64() && v["pending"] == false, "{v}");
            who.buy(&year, json!({}));
            assert_eq!(who.plan()["id"], "student");
        }
        // The same address does not make two.
        let eva = Buyer::new(&srv, "eva@example.test");
        assert_eq!(eva.no("student/start", json!({ "email": "ANA@alu.murciaeduca.es" })), "student_used");
        // A school with a name of its own waits for the administrator, once.
        eva.ok("student/start", json!({ "email": "eva@iesdelpueblo.test" }));
        let v = eva.ok("student/verify", json!({ "code": eva.site.mail_code("eva@iesdelpueblo.test") }));
        assert!(v["until_ms"].is_null() && v["pending"] == true, "{v}");
        assert_eq!(eva.no("checkout", eva.checkout(&year, json!({}))), "student_required");
        assert_eq!(srv.db().set_school("iesdelpueblo.test", true).unwrap(), [eva.account]);
        eva.buy(&year, json!({}));

        // A year later nobody proved it again: it does not renew, and it does if they do.
        let look = || assert_eq!(agent().post(&format!("{}/dev/stripe", srv.base)).send_empty().unwrap().status().as_u16(), 200);
        srv.db().conn().execute("UPDATE students SET until = 1 WHERE account_id = ?1", [ana.account.to_string()]).unwrap();
        let renews = srv.db().sub_of(ana.account).unwrap().unwrap().renews;
        look();
        assert_eq!(ana.plan()["status"], "active", "there is time");
        srv.db().conn().execute("UPDATE subscriptions SET renews = ?1 WHERE account_id = ?2", rusqlite::params![folio_log::now_ms() + 86_400_000, ana.account.to_string()]).unwrap();
        look();
        assert_eq!(ana.plan()["status"], "cancelled");
        srv.db().conn().execute("UPDATE students SET until = ?1 WHERE account_id = ?2", rusqlite::params![renews + 1, ana.account.to_string()]).unwrap();
        look();
        assert_eq!(ana.plan()["status"], "active");
    })
    .await;
}

/// A company's own server asks for its licence, and stops without it (docs/FOLIO_CLOUD_LICENCIAS.md).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_companys_server_and_its_licence() {
    use own::Home;
    let srv = Server::start(&["--admin-listen", "127.0.0.1:0"]);
    let rt = tokio::runtime::Handle::current();
    blocking(move || {
        let c = shop(&srv);
        let bea = Buyer::new(&srv, "bea@example.test");
        let one = text(&price(&c, "self10", Value::Null), "id").to_string();
        bea.buy(&one, json!({}));
        let licenses = |b: &Buyer| b.site.get("/web/v1/licenses", &b.token).1["licenses"].clone();
        let id = text(&licenses(&bea)[0], "id").to_string();
        srv.db().conn().execute("UPDATE licenses SET max_editors = 1", []).unwrap();

        let key = folio_cloud::license::public_key_in(srv.dir.path()).unwrap();
        let more = ["--dev", "--license-server", &srv.base, "--license-key", &key].map(String::from);
        let new = |name: &str| {
            let dirs = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            let mut h = Home::start_with("home", dirs.0.path(), dirs.1.path(), &more);
            let pw = own::new_password();
            h.ok("POST", "/api/own/password", json!({ "password": pw }));
            h.ok("PUT", "/api/own", json!({ "name": name }));
            h.ok("POST", "/api/own/finish", json!({}));
            (h, pw, dirs)
        };
        let (mut h, pw, _dirs) = new("Estudio");
        assert_eq!(h.ok("GET", "/api/own/license", Value::Null)["state"], "family");

        // The code of its panel, typed on the website by who bought it, and by nobody else.
        let code = text(&h.ok("POST", "/api/own/license/ask", json!({}))["asking"], "code").to_string();
        let at = format!("activations/{}", code.to_lowercase());
        let v = bea.site.get(&format!("/web/v1/{at}"), &bea.token).1;
        assert_eq!((text(&v["server"], "name"), &v["licenses"]), ("Estudio", &json!([id])), "{v}");
        let ana = Buyer::new(&srv, "ana@example.test");
        assert_eq!(ana.site.get(&format!("/web/v1/{at}"), &ana.token).1["licenses"], json!([]));
        assert_eq!(ana.no(&format!("{at}/approve"), json!({ "license_id": id })), "gone");
        assert_eq!(h.ok("GET", "/api/own/license", Value::Null)["state"], "family");
        bea.ok(&format!("{at}/approve"), json!({ "license_id": id }));
        let l = h.ok("GET", "/api/own/license", Value::Null);
        assert_eq!((text(&l, "state"), l["license"]["max_editors"].as_i64(), &l["asking"], l["license"]["fixed"].as_bool()), ("good", Some(1), &Value::Null, Some(false)), "{l}");
        assert_eq!(licenses(&bea)[0]["server"]["name"], "Estudio");
        assert_eq!(bea.no(&format!("{at}/approve"), json!({ "license_id": id })), "gone", "used once");

        // As many people as it wants, and one that edits.
        let mails: Vec<String> = (0..8).map(|i| format!("p{i}@example.test")).collect();
        h.ok("POST", "/api/invites", json!({ "emails": mails, "lang": "es" }));
        let base = format!("https://{}", text(&h.ok("GET", "/api/own", Value::Null)["address"], "connect"));
        let mut people = Vec::new();
        for m in &mails[..2] {
            rt.block_on(folio_sync::account::request_code(&base, m)).unwrap();
            let codes = h.ok("GET", "/api/own/codes", Value::Null)["codes"].clone();
            let c = text(codes.as_array().unwrap().iter().find(|c| c["email"] == **m).unwrap(), "code").to_string();
            let (d, p) = place();
            let (a, _) = rt.block_on(folio_sync::account::create_account(&base, m, &c, own::new_password().as_bytes(), false, &p, "PC")).unwrap();
            let s = std::sync::Arc::new(std::sync::Mutex::new(folio_store::Store::create(d.path().join("n.folio"), Default::default()).unwrap()));
            people.push((d, a, s));
        }
        let publish = |i: usize| rt.block_on(people[i].1.publish(people[i].2.clone(), None, false)).map(drop);
        publish(0).unwrap();
        let e = publish(1).unwrap_err();
        assert_eq!(e.downcast_ref::<folio_sync::AccountError>(), Some(&folio_sync::AccountError::NoSeats), "{e:#}");
        assert!(rt.block_on(people[1].1.notebooks()).unwrap().is_empty(), "nothing was left half made");
        assert_eq!(h.ok("GET", "/api/own/license", Value::Null)["editors"], 1);

        // One licence, one server.
        let (mut h2, _pw2, _dirs2) = new("Nuevo");
        let code2 = text(&h2.ok("POST", "/api/own/license/ask", json!({}))["asking"], "code").to_string();
        let approve2 = format!("activations/{code2}/approve");
        assert_eq!(bea.no(&approve2, json!({ "license_id": id })), "already_activated");

        // Let go, the first stops at once and keeps what it has.
        h.no("POST", "/api/own/license/release", json!({}), "confirm");
        h.ok("POST", "/api/own/confirm", json!({ "password": pw }));
        let l = h.ok("POST", "/api/own/license/release", json!({}));
        assert_eq!((text(&l, "state"), text(&l, "why")), ("stopped", "released"));
        assert_eq!(licenses(&bea)[0]["status"], "moving");
        let e = rt.block_on(people[0].1.notebooks()).unwrap_err();
        assert_eq!(folio_sync::http_status(&e), Some(503), "{e:#}");
        h.no("POST", "/api/own/license/family", json!({}), "too_many");
        bea.ok(&approve2, json!({ "license_id": id }));
        assert_eq!(h2.ok("GET", "/api/own/license", Value::Null)["state"], "good");

        // Its server broke: whoever bought it asks, and Folio's administrator says yes.
        bea.ok(&format!("licenses/{id}/move"), json!({}));
        assert_eq!(licenses(&bea)[0]["move_asked"], true);
        assert!(srv.db().conn().query_row("SELECT move_asked IS NOT NULL FROM licenses", [], |r| r.get::<_, bool>(0)).unwrap());
        srv.db().conn().execute("UPDATE licenses SET install = NULL, token = NULL", []).unwrap();
        assert_eq!(text(&h2.ok("POST", "/api/own/license/check", json!({})), "why"), "moved");

        // The first again, until the payment is given back.
        let code = text(&h.ok("POST", "/api/own/license/ask", json!({}))["asking"], "code").to_string();
        bea.ok(&format!("activations/{code}/approve"), json!({ "license_id": id }));
        assert_eq!(h.ok("GET", "/api/own/license", Value::Null)["state"], "good");
        assert_eq!(rt.block_on(people[0].1.notebooks()).unwrap().len(), 1, "it goes on where it was");
        let payment: String = srv.db().conn().query_row("SELECT payment FROM licenses", [], |r| r.get(0)).unwrap();
        bea.press(&format!("{}/dev/stripe/{payment}", bea.site.origin), "refund");
        let l = h.ok("POST", "/api/own/license/check", json!({}));
        assert_eq!((text(&l, "state"), text(&l, "why")), ("stopped", "refunded"));

        // Once nobody can take the payment back it is for good, and it is not asked about.
        srv.db().conn().execute("UPDATE licenses SET refunded_at = NULL, bought_at = bought_at - ?1", [121 * 86_400_000_i64]).unwrap();
        let l = h.ok("POST", "/api/own/license/check", json!({}));
        assert_eq!((text(&l, "state"), l["license"]["fixed"].as_bool()), ("good", Some(true)), "{l}");
        srv.db().conn().execute("UPDATE licenses SET refunded_at = 1", []).unwrap();
        assert_eq!(h.ok("POST", "/api/own/license/check", json!({}))["state"], "good");
        // It keeps nothing of who bought it.
        assert!(!h.ok("GET", "/api/own/license", Value::Null).to_string().contains("bea@"));
    })
    .await;
}
