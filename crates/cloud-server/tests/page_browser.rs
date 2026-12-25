//! The passkey page in a real browser (Chrome, Edge or Chromium), headless, with an empty profile in a
//! temporary folder and a **virtual authenticator** of the DevTools protocol
//! (<https://chromedevtools.github.io/devtools-protocol/tot/WebAuthn/>): no system dialog, nobody's passkeys.
//! It checks what the other tests cannot: `desktop.js` (WebAuthn, HPKE in WebCrypto) and the page's policy.
//!
//! By hand: `FOLIO_TEST_BROWSER=<path of the browser> ./x.ps1 test -p folio-cloud --test page_browser -- --ignored`.
//! With `FOLIO_TEST_SHOTS=<folder>` it leaves screenshots of the page there.

mod common;

use std::process::{Child, Command, Stdio};
use std::time::Duration;

use common::*;
use folio_cloud_proto::crypto::unb64url;
use folio_sync::account;
use folio_sync::{AccountError, Browser, SignIn};
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

struct Chrome {
    child: Child,
    _profile: tempfile::TempDir,
    ws: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    session: Option<String>,
    id: u64,
    /// Errors the page or its policy reported.
    problems: Vec<String>,
}

impl Drop for Chrome {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Chrome {
    async fn start(exe: &str) -> Chrome {
        let profile = tempfile::tempdir().unwrap();
        let child = Command::new(exe)
            .args(["--headless=new", "--remote-debugging-port=0", "--no-first-run", "--no-default-browser-check", "--disable-extensions", "--disable-sync", "--window-size=900,640"])
            .arg(format!("--user-data-dir={}", profile.path().display()))
            .arg("about:blank")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("the browser starts");
        let port_file = profile.path().join("DevToolsActivePort");
        let mut address = None;
        wait_until(Duration::from_secs(30), "the browser's DevTools port", || {
            let t = std::fs::read_to_string(&port_file).unwrap_or_default();
            address = t.split_once('\n').map(|(p, path)| format!("ws://127.0.0.1:{}{}", p.trim(), path.trim()));
            address.is_some()
        })
        .await;
        let (ws, _) = tokio_tungstenite::connect_async(address.unwrap()).await.unwrap();
        let mut c = Chrome { child, _profile: profile, ws, session: None, id: 0, problems: Vec::new() };
        let t = c.call("Target.createTarget", json!({ "url": "about:blank" })).await;
        let s = c.call("Target.attachToTarget", json!({ "targetId": t["targetId"], "flatten": true })).await;
        c.session = s["sessionId"].as_str().map(str::to_string);
        for m in ["Page.enable", "Runtime.enable", "Log.enable"] {
            c.call(m, json!({})).await;
        }
        c.call("WebAuthn.enable", json!({ "enableUI": false })).await;
        c
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let mut m = json!({ "id": self.id, "method": method, "params": params });
        if let Some(s) = &self.session {
            m["sessionId"] = s.clone().into();
        }
        self.ws.send(Message::text(m.to_string())).await.unwrap();
        loop {
            let m = tokio::time::timeout(Duration::from_secs(30), self.ws.next()).await.expect(method).unwrap().unwrap();
            let Ok(t) = m.to_text() else { continue };
            let v: Value = serde_json::from_str(t).unwrap_or(Value::Null);
            if v["id"] == self.id {
                assert!(v.get("error").is_none(), "{method}: {}", v["error"]);
                return v["result"].clone();
            }
            match v["method"].as_str() {
                Some("Runtime.exceptionThrown") => self.problems.push(v["params"].to_string()),
                Some("Log.entryAdded") if v["params"]["entry"]["level"] == "error" => self.problems.push(v["params"]["entry"].to_string()),
                _ => {}
            }
        }
    }

    /// A new, empty virtual authenticator, instead of the ones there were. Asked back before any use, so
    /// that a WebAuthn call can never reach the real ones.
    async fn authenticator(&mut self, prf: bool) -> String {
        self.call("WebAuthn.disable", json!({})).await;
        self.call("WebAuthn.enable", json!({ "enableUI": false })).await;
        let o = json!({ "protocol": "ctap2", "ctap2Version": "ctap2_1", "transport": "internal", "hasResidentKey": true, "hasUserVerification": true, "hasPrf": prf,
            "isUserVerified": true, "automaticPresenceSimulation": true });
        let id = self.call("WebAuthn.addVirtualAuthenticator", json!({ "options": o })).await["authenticatorId"].as_str().unwrap().to_string();
        let c = self.call("WebAuthn.getCredentials", json!({ "authenticatorId": id })).await;
        assert_eq!(c["credentials"], json!([]));
        id
    }

    async fn eval(&mut self, js: &str) -> Value {
        self.call("Runtime.evaluate", json!({ "expression": js, "userGesture": true, "awaitPromise": true, "returnByValue": true })).await["result"]["value"].clone()
    }

    async fn go(&mut self, url: &str) {
        self.call("Page.navigate", json!({ "url": url })).await;
        self.until("document.readyState === 'complete' && location.pathname === '/auth/desktop'").await;
    }

    async fn until(&mut self, js: &str) {
        for _ in 0..200 {
            if self.eval(js).await == true {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("never true: {js}; the page shows {}", self.eval("document.body.innerText").await);
    }

    async fn click(&mut self, id: &str) {
        self.eval(&format!("document.getElementById('{id}').click()")).await;
    }

    async fn shot(&mut self, name: &str) {
        let Ok(dir) = std::env::var("FOLIO_TEST_SHOTS") else { return };
        tokio::time::sleep(Duration::from_millis(400)).await;
        let r = self.call("Page.captureScreenshot", json!({})).await;
        let b = r["data"].as_str().unwrap().replace('+', "-").replace('/', "_");
        std::fs::write(std::path::Path::new(&dir).join(format!("{name}.png")), unb64url(b.trim_end_matches('=')).unwrap()).unwrap();
    }

    async fn dark(&mut self, dark: bool) {
        self.call("Emulation.setEmulatedMedia", json!({ "features": [{ "name": "prefers-color-scheme", "value": if dark { "dark" } else { "light" } }] })).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a browser: see the file comment"]
async fn the_page_in_a_real_browser() {
    let Ok(exe) = std::env::var("FOLIO_TEST_BROWSER") else { panic!("set FOLIO_TEST_BROWSER") };
    let mut c = Chrome::start(&exe).await;
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "browser@example.test", "a").await;
    let (tx, mut urls) = mpsc::unbounded_channel::<String>();
    let open = move |u: &str| {
        tx.send(u.to_string())?;
        Ok(())
    };
    let es = Browser { open: &open, lang: "es" };
    let en = Browser { open: &open, lang: "en" };
    println!("browser: {}", c.call("Browser.getVersion", json!({})).await["product"]);

    // A new passkey with PRF.
    let auth = c.authenticator(true).await;
    let (added, again) = tokio::join!(a.acct.add_passkey_in_browser(&es, "Navegador"), async {
        c.go(&urls.recv().await.unwrap()).await;
        c.dark(true).await;
        c.shot("register-es-dark").await;
        c.click("go").await;
        c.until("document.body.dataset.view !== 'start' || !location.pathname.endsWith('desktop')").await;
        let again = c.eval("document.body.dataset.view").await == "again";
        if again {
            c.shot("again-es-dark").await;
            c.click("again").await;
        }
        c.until("location.pathname === '/auth/desktop/done' && document.body.dataset.view === 'done'").await;
        c.shot("done-es-dark").await;
        again
    });
    assert!(added.unwrap().1, "the page sealed the PRF output and the app opened it");
    println!("the PRF output needed a second use after creating the passkey: {again}");
    let kept = c.call("WebAuthn.getCredentials", json!({ "authenticatorId": auth })).await;
    assert_eq!((kept["credentials"].as_array().unwrap().len(), &kept["credentials"][0]["isResidentCredential"]), (1, &json!(true)));

    // Signing in with it on a new device: open.
    let (_d, p) = place();
    let (r, ()) = tokio::join!(account::sign_in_in_browser(&srv.base, &en, &p, "b"), async {
        c.go(&urls.recv().await.unwrap()).await;
        c.dark(false).await;
        c.shot("login-en-light").await;
        c.click("go").await;
        c.until("location.pathname === '/auth/desktop/done'").await;
        assert_eq!(c.eval("location.search").await, "?lang=en", "no code left in the address");
    });
    let SignIn::Open(b) = r.unwrap() else { panic!("the passkey did not open the keys") };
    assert_eq!(b.identity_public(), a.acct.identity_public());

    // The same authenticator again: it says so, and the page can be cancelled.
    let (r, ()) = tokio::join!(a.acct.add_passkey_in_browser(&es, "Otra"), async {
        c.go(&urls.recv().await.unwrap()).await;
        c.click("go").await;
        c.until("!document.querySelector('[data-error=already]').hidden").await;
        c.shot("already-es-light").await;
        c.until("!document.getElementById('cancel').disabled").await;
        c.click("cancel").await;
        c.until("document.body.dataset.view === 'stopped' && location.pathname === '/auth/desktop/done'").await;
    });
    assert_eq!(r.unwrap_err().downcast::<AccountError>().unwrap(), AccountError::PasskeyCancelled);

    // An authenticator that gives the PRF output only when used (many do; the virtual one does not, so the
    // page is shown a creation without it): the second step, then the same declined.
    let hide = "const f = PublicKeyCredential.prototype.getClientExtensionResults;
        PublicKeyCredential.prototype.getClientExtensionResults = function () {
          const r = f.call(this);
          if (this.response instanceof AuthenticatorAttestationResponse && r.prf) delete r.prf.results;
          return r;
        };";
    let script = c.call("Page.addScriptToEvaluateOnNewDocument", json!({ "source": hide })).await["identifier"].clone();
    for (button, opens) in [("again", true), ("skip", false)] {
        c.authenticator(true).await;
        let (r, ()) = tokio::join!(a.acct.add_passkey_in_browser(&es, button), async {
            c.go(&urls.recv().await.unwrap()).await;
            c.click("go").await;
            c.until("document.body.dataset.view === 'again' && !document.getElementById('again').disabled").await;
            c.shot("again-es-light").await;
            c.click(button).await;
            c.until("location.pathname === '/auth/desktop/done'").await;
        });
        assert_eq!(r.unwrap().1, opens, "{button}");
    }
    c.call("Page.removeScriptToEvaluateOnNewDocument", json!({ "identifier": script })).await;

    // Without PRF: it signs in and opens nothing.
    c.authenticator(false).await;
    let (r, ()) = tokio::join!(a.acct.add_passkey_in_browser(&es, "Sin PRF"), async {
        c.go(&urls.recv().await.unwrap()).await;
        c.click("go").await;
        c.until("location.pathname === '/auth/desktop/done'").await;
    });
    assert!(!r.unwrap().1);
    let (_d2, p2) = place();
    let (r, ()) = tokio::join!(account::sign_in_in_browser(&srv.base, &es, &p2, "c"), async {
        c.go(&urls.recv().await.unwrap()).await;
        c.click("go").await;
        c.until("location.pathname === '/auth/desktop/done'").await;
    });
    assert!(matches!(r.unwrap(), SignIn::Locked(_)));

    // A page whose request is gone.
    c.go(&format!("{}/auth/desktop?flow={}", srv.base.replace("127.0.0.1", "localhost"), folio_cloud_proto::Uuid::new_v4())).await;
    assert_eq!(c.eval("document.body.dataset.view").await, "expired");
    c.shot("expired").await;
    let problems: Vec<_> = c.problems.iter().filter(|p| !p.contains("favicon.ico")).collect();
    assert!(problems.is_empty(), "{problems:#?}");
}

/// The sign-in page of the website (`oauth/`): with a mail code, without an account, and with a passkey.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a browser: see the file comment"]
async fn signing_in_to_the_website_in_a_real_browser() {
    let Ok(exe) = std::env::var("FOLIO_TEST_BROWSER") else { panic!("set FOLIO_TEST_BROWSER") };
    let mut c = Chrome::start(&exe).await;
    let srv = Server::start(&[]);
    let origin = srv.base.replace("127.0.0.1", "localhost");
    // The website: it says «ok» to whatever comes.
    let web = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let back = format!("http://localhost:{}/cb", web.local_addr().unwrap().port());
    tokio::spawn(async move {
        while let Ok((mut s, _)) = web.accept().await {
            use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
            let _ = s.read(&mut [0; 4096]).await;
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").await;
        }
    });
    let (id, _) = srv.db().put_web_client("web", &[&back]).unwrap();
    let page = |lang: &str| {
        let e = |s: &str| s.replace(':', "%3A").replace('/', "%2F");
        let challenge = folio_cloud_proto::crypto::b64url(&[7; 32]);
        format!("{origin}/oauth/authorize?client_id={id}&redirect_uri={}&response_type=code&scope=openid&state=st&code_challenge={challenge}&code_challenge_method=S256&ui_locales={lang}", e(&back))
    };
    let shown = |v: &str| format!("document.body?.dataset.view === '{v}' && [...document.querySelectorAll('button')].some((b) => !b.disabled)");
    let open = async |c: &mut Chrome, lang: &str| {
        c.call("Page.navigate", json!({ "url": page(lang) })).await;
        c.until(&format!("location.pathname === '/oauth/authorize' && document.readyState === 'complete' && {}", shown("start"))).await;
    };
    // As if typed: the page's own events run.
    let write = async |c: &mut Chrome, id: &str, t: &str| {
        c.eval(&format!("document.getElementById('{id}').focus(); document.getElementById('{id}').select()")).await;
        c.call("Input.insertText", json!({ "text": t })).await;
    };
    let enter = async |c: &mut Chrome| {
        for kind in ["keyDown", "keyUp"] {
            c.call("Input.dispatchKeyEvent", json!({ "type": kind, "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "text": if kind == "keyDown" { "\r" } else { "" } })).await;
        }
    };
    let last_code = async |mail: &str| folio_sync::dev::last_code(&srv.base, mail).await.unwrap();
    let returned = "location.pathname === '/cb' && location.search.includes('state=st') && location.search.includes('code=')";

    // Its first time, in Spanish.
    c.authenticator(true).await;
    c.dark(false).await;
    open(&mut c, "es").await;
    assert_eq!(c.eval("document.activeElement.id").await, "email");
    c.shot("web-start-es-light").await;
    write(&mut c, "email", "persona@example.org").await;
    enter(&mut c).await;
    c.until(&shown("code")).await;
    assert_eq!(c.eval("document.activeElement.id + document.getElementById('verify').disabled").await, "codetrue");
    let right = last_code("persona@example.org").await;
    let wrong = if right.ends_with('0') { right[..7].to_string() + "1" } else { right[..7].to_string() + "0" };
    write(&mut c, "code", &wrong).await;
    assert_eq!(c.eval("document.getElementById('code').value").await, format!("{} {}", &wrong[..4], &wrong[4..]));
    enter(&mut c).await;
    c.until("!document.querySelector('[data-error=wrong_code]').hidden && !document.getElementById('resend').disabled").await;
    c.shot("web-wrong-es-light").await;
    c.click("resend").await;
    c.until("!document.querySelector('[data-error=sent]').hidden && !document.getElementById('resend').disabled").await;
    c.shot("web-resent-es-light").await;
    write(&mut c, "code", &last_code("persona@example.org").await).await;
    c.click("verify").await;
    c.until(&shown("new")).await;
    c.dark(true).await;
    c.shot("web-new-es-dark").await;
    // Another address after all, and back.
    c.eval("document.querySelector('[data-is=new] .change').click()").await;
    c.until(&shown("start")).await;
    enter(&mut c).await;
    c.until(&shown("code")).await;
    write(&mut c, "code", &last_code("persona@example.org").await).await;
    enter(&mut c).await;
    c.until(&shown("new")).await;
    c.click("create").await;
    c.until(returned).await;
    let account = srv.db().account_by_email("persona@example.org").unwrap().unwrap();

    // Suspended; and the way back.
    srv.db().set_suspended(account, true).unwrap();
    open(&mut c, "en").await;
    c.shot("web-start-en-dark").await;
    write(&mut c, "email", "persona@example.org").await;
    enter(&mut c).await;
    c.until(&shown("code")).await;
    write(&mut c, "code", &last_code("persona@example.org").await).await;
    enter(&mut c).await;
    c.until(&shown("suspended")).await;
    c.shot("web-suspended-en-dark").await;
    c.click("back").await;
    c.until("location.pathname === '/cb' && location.search.includes('error=access_denied')").await;

    // A passkey made in the app's page signs in here. Without one, the page says so.
    let a = Client::signup(&srv, "browser@example.test", "a").await;
    open(&mut c, "es").await;
    c.click("passkey").await;
    c.until("!document.querySelector('[data-error=no_passkey]').hidden && !document.getElementById('passkey').disabled").await;
    c.shot("web-no-passkey-es-dark").await;
    let (tx, mut urls) = mpsc::unbounded_channel::<String>();
    let tell = move |u: &str| Ok(tx.send(u.to_string())?);
    let app = Browser { open: &tell, lang: "es" };
    let (added, ()) = tokio::join!(a.acct.add_passkey_in_browser(&app, "PC"), async {
        c.go(&urls.recv().await.unwrap()).await;
        c.click("go").await;
        c.until("location.pathname === '/auth/desktop/done'").await;
    });
    added.unwrap();
    open(&mut c, "es").await;
    c.click("passkey").await;
    c.until(returned).await;

    // A request that names no website.
    c.call("Page.navigate", json!({ "url": format!("{origin}/oauth/authorize") })).await;
    c.until("location.search === '' && document.body?.dataset.view === 'expired'").await;
    c.shot("web-expired").await;
    // (the answers that are not 200 are the ones asked for above)
    let problems: Vec<_> = c.problems.iter().filter(|p| !p.contains("favicon.ico") && !p.contains("/oauth/page/code") && !p.contains("/oauth/authorize")).collect();
    assert!(problems.is_empty(), "{problems:#?}");
}
