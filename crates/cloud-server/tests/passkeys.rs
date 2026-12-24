//! Passkeys against the real `folio-cloud --dev` (C3b), with an authenticator in software (`soft`): the
//! app's own ceremonies and the browser page's calls. The page itself runs in a real browser in
//! `page_browser.rs`.

mod common;
mod soft;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::*;
use folio_cloud_proto::crypto::{X25519Pair, b64url, random};
use folio_cloud_proto::wire;
use folio_sync::account::{self, Unlock};
use folio_sync::{Account, AccountError, Browser, Place, SignIn, SyncEvent};
use serde_json::json;
use sha2::Digest as _;
use soft::*;

fn why(e: anyhow::Error) -> AccountError {
    e.downcast::<AccountError>().unwrap_or_else(|e| panic!("untyped: {e:#}"))
}

fn open(s: SignIn) -> Account {
    match s {
        SignIn::Open(a) => a,
        s => panic!("the passkey did not open the keys: {s:?}"),
    }
}

fn account_key(p: &Place, account: Uuid) -> Vec<u8> {
    p.secrets.get(&folio_sync::secrets::account_key(account)).unwrap().expect("the account key").to_vec()
}

/// An account that has just confirmed its password.
async fn ready(srv: &Server, email: &str) -> Client {
    let a = Client::signup(srv, email, "a").await;
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    a
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_passkey_with_prf_opens_the_account_on_a_new_device() {
    for prf in [Prf::OnUse, Prf::OnCreate] {
        let srv = Server::start(&[]);
        let a = Client::signup(&srv, "pk@example.test", "a").await;
        let soft = Soft::new(prf);
        let (cred, opens) = a.acct.add_passkey(&soft.provider(), 0, "  My\u{7} PC ").await.unwrap();
        assert!(opens);
        assert_eq!(*soft.uses.lock().unwrap(), if prf == Prf::OnUse { 2 } else { 1 });
        let l = a.acct.passkeys().await.unwrap();
        assert_eq!((l.len(), &l[0].credential, l[0].label.as_str(), l[0].opens_keys, l[0].last_used_ms), (1, &cred, "My PC", true, None));

        // Another device: nothing but the passkey.
        let (_d, p) = place();
        let b = open(account::sign_in_with_passkey(&srv.base, &soft.provider(), 0, &p, "b").await.unwrap());
        assert_eq!((b.account, b.email.as_str()), (a.account, "pk@example.test"));
        assert_eq!(b.identity_public(), a.acct.identity_public());
        assert_ne!(b.device.id(), a.device.id());
        assert!(b.passkeys().await.unwrap()[0].last_used_ms.is_some());
        // This session has not given the password: it adds nothing until it does.
        let another = Soft::new(prf);
        assert_eq!(why(b.add_passkey(&another.provider(), 0, "x").await.unwrap_err()), AccountError::ConfirmPassword);
        b.confirm_password(a.password.as_bytes()).await.unwrap();
        assert!(b.add_passkey(&another.provider(), 0, "x").await.unwrap().1);
        // The same authenticator cannot make a second one.
        assert_eq!(why(a.acct.add_passkey(&soft.provider(), 0, "again").await.unwrap_err()), AccountError::PasskeyAlreadyThere);

        tokio::time::sleep(Duration::from_millis(2500)).await; // the log is written every now and then
        let outputs = soft.outputs.lock().unwrap().clone();
        assert!(!outputs.is_empty());
        let mut secrets: Vec<_> = outputs.into_iter().map(|o| ("the PRF output", o)).collect();
        secrets.push(("the account key", account_key(&p, a.account)));
        assert_not_stored(srv.dir.path(), &secrets);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_passkey_without_prf_only_signs_in() {
    let srv = Server::start(&[]);
    let a = ready(&srv, "noprf@example.test").await;
    let soft = Soft::new(Prf::No);
    let (_, opens) = a.acct.add_passkey(&soft.provider(), 0, "key").await.unwrap();
    assert!(!opens && !a.acct.passkeys().await.unwrap()[0].opens_keys);
    let (_d, p) = place();
    let SignIn::Locked(s) = account::sign_in_with_passkey(&srv.base, &soft.provider(), 0, &p, "b").await.unwrap() else { panic!("opened without PRF") };
    assert_eq!(why(s.unlock(Unlock::Password(new_password("wrong").as_bytes())).await.unwrap_err()), AccountError::WrongPassword { left: Some(9) });
    assert_eq!(s.unlock(Unlock::Password(a.password.as_bytes())).await.unwrap().account, a.account);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn removing_and_whose_it_is() {
    let srv = Server::start(&[]);
    let (a, other) = (ready(&srv, "rm@example.test").await, ready(&srv, "other@example.test").await);
    let engine = a.acct.start_engine(fast_cfg(a.account, &a.session));
    let mut events = engine.events();
    wait_until(Duration::from_secs(10), "connected without notebooks", || engine.status().borrow().state == folio_sync::SyncState::UpToDate).await;
    let soft = Soft::new(Prf::OnUse);
    let (cred, _) = a.acct.add_passkey(&soft.provider(), 0, "PC").await.unwrap();
    let ev = next_event(&mut events).await;
    assert_eq!(ev, SyncEvent::PasskeysChanged);
    // Nobody else's session touches it, or stores a slot for it.
    assert!(other.acct.remove_passkey(&cred).await.is_err());
    assert!(other.acct.passkeys().await.unwrap().is_empty());
    let slot = Slot { kind: folio_cloud_proto::account::SlotKind::Prf(cred.clone()), wrapped: vec![0; folio_cloud_proto::crypto::WRAP_OVERHEAD + 32] };
    let put = wire::encode(&PutSlots { slots: vec![slot] });
    let url = format!("{}/account/slots", srv.base);
    let s = other.session.clone();
    let st = tokio::task::spawn_blocking(move || agent().put(&url).header("Authorization", &format!("Bearer {s}")).send(&put[..]).unwrap().status().as_u16()).await.unwrap();
    assert_eq!(st, 400);
    // A session of the account that has not confirmed the password.
    let b = {
        let (_d, p) = place();
        open(account::sign_in_with_passkey(&srv.base, &soft.provider(), 0, &p, "b").await.unwrap())
    };
    assert_eq!(why(b.remove_passkey(&cred).await.unwrap_err()), AccountError::ConfirmPassword);
    a.acct.remove_passkey(&cred).await.unwrap();
    assert_eq!(next_event(&mut events).await, SyncEvent::PasskeysChanged);
    assert!(a.acct.passkeys().await.unwrap().is_empty());
    let kinds: Vec<_> = srv.db().account_slots(a.account).unwrap().iter().map(|s| s.kind.text()).collect();
    assert_eq!(kinds, ["opaque"], "its slot went with it");
    let (_d, p) = place();
    assert_eq!(why(account::sign_in_with_passkey(&srv.base, &soft.provider(), 0, &p, "c").await.unwrap_err()), AccountError::PasskeyRefused);
    engine.stop().await;
}

/// The finish of a sign-in with `cred` for `challenge`.
fn finish(challenge: Uuid, credential: String) -> Vec<u8> {
    let key = *random::<32>();
    wire::encode(&PasskeyLoginFinish { challenge, credential, device: Uuid::new_v4(), label: "x".into(), device_key: key })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn challenges_work_once_and_failures_look_the_same() {
    let srv = Server::start(&["--passkey-ttl-secs", "2"]);
    let a = ready(&srv, "once@example.test").await;
    let soft = Soft::new(Prf::OnUse);
    a.acct.add_passkey(&soft.provider(), 0, "PC").await.unwrap();
    let start = || async {
        let (s, b) = post(&srv.base, "/auth/passkey/login/start", None, vec![]).await;
        assert_eq!(s, 200);
        wire::decode::<PasskeyOptions>(&b).unwrap()
    };
    let sign = |o: &PasskeyOptions| {
        let (soft, req) = (soft.clone(), folio_sync::PasskeyRequest { options: o.options.clone(), origin: o.origin.clone(), window: 0 });
        async move { tokio::task::spawn_blocking(move || soft.provider().get(&req).map(|a| a.credential)).await.unwrap().unwrap() }
    };
    // Good once; the same answer again finds no challenge.
    let o = start().await;
    let c = sign(&o).await;
    assert_eq!(post(&srv.base, "/auth/passkey/login/finish", None, finish(o.challenge, c.clone())).await.0, 200);
    assert_eq!(post(&srv.base, "/auth/passkey/login/finish", None, finish(o.challenge, c.clone())).await.0, 410);
    // The old answer for a new challenge, an unknown passkey, and a broken signature: the same refusal.
    let o = start().await;
    let old = post(&srv.base, "/auth/passkey/login/finish", None, finish(o.challenge, c.clone())).await;
    assert_eq!(old.0, 401);
    // … and that try used the challenge up.
    let good = sign(&o).await;
    assert_eq!(post(&srv.base, "/auth/passkey/login/finish", None, finish(o.challenge, good)).await.0, 410);
    let mut refusals = vec![old];
    for change in ["unknown", "signature", "user"] {
        let o = start().await;
        let mut v: serde_json::Value = serde_json::from_str(&sign(&o).await).unwrap();
        match change {
            "unknown" => {
                let id = b64url(&random::<16>()[..]);
                v["id"] = id.clone().into();
                v["rawId"] = id.into();
            }
            "signature" => v["response"]["signature"] = b64url(&[1; 70]).into(),
            _ => v["response"]["userHandle"] = b64url(Uuid::new_v4().as_bytes()).into(),
        }
        refusals.push(post(&srv.base, "/auth/passkey/login/finish", None, finish(o.challenge, v.to_string())).await);
    }
    assert!(refusals.windows(2).all(|w| w[0] == w[1]), "{refusals:?}");
    // Two starts differ only in the challenge.
    let strip = |o: PasskeyOptions| {
        let mut v: serde_json::Value = serde_json::from_str(&o.options).unwrap();
        v["publicKey"]["challenge"] = serde_json::Value::Null;
        v
    };
    assert_eq!(strip(start().await), strip(start().await));
    // A client that sends the PRF output is refused.
    let o = start().await;
    let mut v: serde_json::Value = serde_json::from_str(&sign(&o).await).unwrap();
    v["clientExtensionResults"] = json!({ "prf": { "results": { "first": "AAAA" } } });
    assert_eq!(post(&srv.base, "/auth/passkey/login/finish", None, finish(o.challenge, v.to_string())).await.0, 400);
    // Too late.
    let o = start().await;
    let c = sign(&o).await;
    tokio::time::sleep(Duration::from_millis(2200)).await;
    assert_eq!(post(&srv.base, "/auth/passkey/login/finish", None, finish(o.challenge, c)).await.0, 410);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn registrations_belong_to_their_session_and_starts_are_limited() {
    let srv = Server::start(&["--passkeys-per-ip", "3"]);
    let (a, other) = (ready(&srv, "own@example.test").await, ready(&srv, "own2@example.test").await);
    let (s, b) = post(&srv.base, "/auth/passkey/register/start", Some(&a.session), vec![]).await;
    assert_eq!(s, 200);
    let o: PasskeyOptions = wire::decode(&b).unwrap();
    let soft = Soft::new(Prf::No);
    let req = folio_sync::PasskeyRequest { options: o.options, origin: o.origin, window: 0 };
    let c = tokio::task::spawn_blocking(move || soft.provider().create(&req).map(|a| a.credential)).await.unwrap().unwrap();
    let body = wire::encode(&PasskeyRegisterFinish { challenge: o.challenge, credential: c, label: "x".into() });
    assert_eq!(post(&srv.base, "/auth/passkey/register/finish", Some(&other.session), body.clone()).await.0, 410);
    assert_eq!(post(&srv.base, "/auth/passkey/register/finish", Some(&a.session), body).await.0, 410, "the challenge is used up");
    assert_eq!(post(&srv.base, "/auth/passkey/register/start", None, vec![]).await.0, 401);
    for want in [200, 200, 429] {
        assert_eq!(post(&srv.base, "/auth/passkey/login/start", None, vec![]).await.0, want);
    }
}

// ------------------------------------------------------------------ the page

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_page_registers_and_signs_in() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "page@example.test", "a").await;
    let soft = Soft::new(Prf::OnUse);
    let go = browser(&soft);
    let b = Browser { open: &go, lang: "es" };
    let (cred, opens) = a.acct.add_passkey_in_browser(&b, "Chrome").await.unwrap();
    assert!(opens);
    let l = a.acct.passkeys().await.unwrap();
    assert_eq!((&l[0].credential, l[0].label.as_str(), l[0].opens_keys), (&cred, "Chrome", true));
    let (_d, p) = place();
    let c = open(account::sign_in_in_browser(&srv.base, &b, &p, "c").await.unwrap());
    assert_eq!(c.identity_public(), a.acct.identity_public());
    assert_eq!(why(c.add_passkey_in_browser(&b, "x").await.unwrap_err()), AccountError::ConfirmPassword);

    // Without PRF: signed in, keys closed.
    let plain = Soft::new(Prf::No);
    let go = browser(&plain);
    let b = Browser { open: &go, lang: "en" };
    assert!(!a.acct.add_passkey_in_browser(&b, "Old key").await.unwrap().1);
    let (_d, p2) = place();
    assert!(matches!(account::sign_in_in_browser(&srv.base, &b, &p2, "d").await.unwrap(), SignIn::Locked(_)));

    // Cancelled on the page.
    let cancel = |url: &str| {
        let (origin, flow) = split(url);
        std::thread::spawn(move || {
            let (s, r) = page_call(&origin, "cancel", json!({ "flow": flow }));
            assert_eq!(s, 200);
            assert!(go_back(r["redirect"].as_str().unwrap()).contains("data-view=\"stopped\""));
        });
        Ok(())
    };
    let b = Browser { open: &cancel, lang: "es" };
    assert_eq!(why(account::sign_in_in_browser(&srv.base, &b, &p2, "d").await.unwrap_err()), AccountError::PasskeyCancelled);
    let b = Browser { open: &|_| anyhow::bail!("no browser"), lang: "es" };
    assert_eq!(why(account::sign_in_in_browser(&srv.base, &b, &p2, "d").await.unwrap_err()), AccountError::BrowserFailed);

    tokio::time::sleep(Duration::from_millis(2500)).await;
    let outputs = soft.outputs.lock().unwrap().clone();
    let mut secrets: Vec<_> = outputs.into_iter().map(|o| ("the PRF output", o)).collect();
    assert!(!secrets.is_empty());
    secrets.push(("the account key", account_key(&p, a.account)));
    assert_not_stored(srv.dir.path(), &secrets);
}

struct Started {
    s: DesktopStarted,
    verifier: String,
    state: String,
}

async fn start_page(srv: &Server, session: Option<&str>, purpose: DesktopPurpose) -> (u16, Option<Started>) {
    let (verifier, state) = (b64url(&random::<32>()[..]), b64url(&random::<32>()[..]));
    let req = DesktopStart { purpose, code_challenge: sha2::Sha256::digest(verifier.as_bytes()).into(), state: state.clone(), port: 50_000, recipient: X25519Pair::generate().public(), lang: "es".into() };
    let (s, b) = post(&srv.base, "/auth/desktop/start", session, wire::encode(&req)).await;
    (s, (s == 200).then(|| Started { s: wire::decode(&b).unwrap(), verifier, state }))
}

async fn exchange(srv: &Server, session: Option<&str>, st: &Started, code: &str, verifier: &str) -> u16 {
    let req = DesktopExchange { flow: st.s.flow, code: code.into(), verifier: verifier.into(), device: Uuid::new_v4(), label: "x".into(), device_key: *random::<32>() };
    post(&srv.base, "/auth/desktop/exchange", session, wire::encode(&req)).await.0
}

/// Use the page and take the code out of the redirect (checked: address, state).
async fn code_of(soft: &Arc<Soft>, st: &Started) -> String {
    let (soft, url) = (soft.clone(), st.s.url.clone());
    let r = tokio::task::spawn_blocking(move || play_page(&soft, &url)).await.unwrap().unwrap();
    let q = r.strip_prefix("http://127.0.0.1:50000/?code=").expect("a loopback address");
    let (code, state) = q.split_once("&state=").unwrap();
    assert_eq!(state, st.state);
    code.to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn page_codes_need_the_verifier_the_session_and_work_once() {
    let srv = Server::start(&[]);
    let a = ready(&srv, "code@example.test").await;
    let other = ready(&srv, "code2@example.test").await;
    let soft = Soft::new(Prf::OnUse);
    // Registering: only with a session, and only that session gets it stored.
    let reg = || DesktopPurpose::Register { label: "x".into() };
    assert_eq!(start_page(&srv, None, reg()).await.0, 401);
    let st = start_page(&srv, Some(&a.session), reg()).await.1.unwrap();
    let code = code_of(&soft, &st).await;
    assert!(a.acct.passkeys().await.unwrap().is_empty(), "nothing before the exchange");
    assert_eq!(exchange(&srv, Some(&other.session), &st, &code, &st.verifier).await, 403);
    assert_eq!(exchange(&srv, Some(&a.session), &st, &code, &st.verifier).await, 410, "one try");
    assert!(a.acct.passkeys().await.unwrap().is_empty() && other.acct.passkeys().await.unwrap().is_empty());
    let soft = Soft::new(Prf::OnUse);
    let st = start_page(&srv, Some(&a.session), reg()).await.1.unwrap();
    let code = code_of(&soft, &st).await;
    assert_eq!(exchange(&srv, Some(&a.session), &st, &code, &st.verifier).await, 200);
    assert_eq!(a.acct.passkeys().await.unwrap().len(), 1);

    // Signing in: a wrong verifier or code ends it.
    for (wrong_code, wrong_verifier) in [(true, false), (false, true)] {
        let st = start_page(&srv, None, DesktopPurpose::Login).await.1.unwrap();
        let code = code_of(&soft, &st).await;
        let other = b64url(&random::<32>()[..]);
        assert_eq!(exchange(&srv, None, &st, if wrong_code { &other } else { &code }, if wrong_verifier { &other } else { &st.verifier }).await, 401);
        assert_eq!(exchange(&srv, None, &st, &code, &st.verifier).await, 410);
    }
    let st = start_page(&srv, None, DesktopPurpose::Login).await.1.unwrap();
    assert_eq!(exchange(&srv, None, &st, "x", &st.verifier).await, 410, "before the page finished");
    let st = start_page(&srv, None, DesktopPurpose::Login).await.1.unwrap();
    let code = code_of(&soft, &st).await;
    assert_eq!(exchange(&srv, None, &st, &code, &st.verifier).await, 200);
    assert_eq!(exchange(&srv, None, &st, &code, &st.verifier).await, 410, "the code works once");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_page_is_closed_to_others() {
    let srv = Server::start(&[]);
    let st = start_page(&srv, None, DesktopPurpose::Login).await.1.unwrap();
    let url = st.s.url.clone();
    assert!(!url.contains(&st.state) && !url.contains(&st.verifier), "nothing but the flow in the address");
    let base = srv.base.clone();
    tokio::task::spawn_blocking(move || {
        let (origin, flow) = split(&url);
        let r = agent().get(&url).call().unwrap();
        let h = |k: &str| r.headers().get(k).map(|v| v.to_str().unwrap().to_string()).unwrap_or_default();
        let csp = h("content-security-policy");
        assert!(csp.contains("default-src 'none'") && csp.contains("frame-ancestors 'none'") && !csp.contains("unsafe") && !csp.contains("http"), "{csp}");
        assert_eq!((h("cache-control").as_str(), h("referrer-policy").as_str(), h("x-frame-options").as_str()), ("no-store", "no-referrer", "DENY"));
        let body = r.into_body().read_to_string().unwrap();
        assert!(body.contains("Entrar en Folio") && body.contains("lang=\"es\""));
        // Another site, and a form post (no preflight): refused without using the flow.
        assert_eq!(page_call_from(&origin, "https://evil.test", "options", json!({ "flow": flow })).0, 403);
        let form = agent().post(&format!("{origin}/auth/desktop/options")).header("Origin", &origin).header("Content-Type", "text/plain").send(json!({ "flow": flow }).to_string()).unwrap();
        assert_eq!(form.status().as_u16(), 415);
        // Five tries at the passkey, no more.
        for i in 0..6 {
            assert_eq!(page_call(&origin, "options", json!({ "flow": flow })).0, if i < 5 { 200 } else { 429 });
        }
        // An unknown flow.
        let r = agent().get(&format!("{base}/auth/desktop?flow={}", Uuid::new_v4())).header("Accept-Language", "en-GB,en;q=0.9").call().unwrap();
        assert!(r.into_body().read_to_string().unwrap().contains("data-view=\"expired\""));
        assert_eq!(page_call(&origin, "options", json!({ "flow": Uuid::new_v4() })).0, 410);
    })
    .await
    .unwrap();
}

/// The app refuses what does not belong to its server.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_cannot_send_the_passkey_elsewhere() {
    // A server that says it is another domain.
    let srv = Server::start(&["--public-url", "https://bank.example"]);
    let (_d, p) = place();
    let soft = Soft::new(Prf::No);
    assert!(account::sign_in_with_passkey(&srv.base, &soft.provider(), 0, &p, "x").await.is_err());
    assert_eq!(*soft.uses.lock().unwrap(), 0, "the dialog never opened");
    let opened = Mutex::new(false);
    let open = |_: &str| {
        *opened.lock().unwrap() = true;
        Ok(())
    };
    assert!(account::sign_in_in_browser(&srv.base, &Browser { open: &open, lang: "es" }, &p, "x").await.is_err());
    assert!(!*opened.lock().unwrap());
}

/// One Folio, used by one account and then by another: each comes in as a device of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_account_can_sign_in_on_the_same_computer() {
    let srv = Server::start(&[]);
    let one = Client::signup(&srv, "one@example.test", "a").await;
    let two = Client::signup(&srv, "two@example.test", "a").await;
    let soft = Soft::new(Prf::OnCreate);
    one.acct.add_passkey(&soft.provider(), 0, "PC").await.unwrap();
    let go = browser(&soft);
    let b = Browser { open: &go, lang: "en" };

    let (_d, p) = place();
    let mut seen = Vec::new();
    for step in 0..6 {
        let (who, a) = match step {
            0 | 2 | 4 => {
                let c = code(&srv, &two.email).await;
                (&two, account::sign_in(&srv.base, &two.email, &c, account::Unlock::Password(two.password.as_bytes()), &p, "pc").await.unwrap())
            }
            1 => {
                let c = code(&srv, &one.email).await;
                (&one, account::sign_in(&srv.base, &one.email, &c, account::Unlock::Password(one.password.as_bytes()), &p, "pc").await.unwrap())
            }
            3 => (&one, open(account::sign_in_with_passkey(&srv.base, &soft.provider(), 0, &p, "pc").await.unwrap())),
            _ => (&one, open(account::sign_in_in_browser(&srv.base, &b, &p, "pc").await.unwrap())),
        };
        assert_eq!(a.account, who.account);
        assert!(!seen.contains(&a.device.id()));
        // It is the one kept, with its session.
        let kept = Account::resume(&p, &srv.base).await.unwrap().expect("signed in");
        assert_eq!((kept.account, kept.device.id()), (a.account, a.device.id()));
        seen.push(a.device.id());
        // The same account again is the same device.
        if step == 0 {
            let id = a.device.id();
            a.sign_out().await.unwrap();
            let c = code(&srv, &two.email).await;
            let a = account::sign_in(&srv.base, &two.email, &c, account::Unlock::Password(two.password.as_bytes()), &p, "pc").await.unwrap();
            assert_eq!(a.device.id(), id);
            a.sign_out().await.unwrap();
        } else {
            a.sign_out().await.unwrap();
        }
    }
    let kept = std::fs::read_to_string(p.data_dir.join("cloud").join("secrets.json")).unwrap();
    assert_eq!(seen.iter().filter(|d| kept.contains(&d.to_string())).count(), 1, "the keys of the others are gone");
}

/// Folio for Android: the system says it was the app who asked, by its certificate.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_app_signed_by_folio_uses_the_passkeys() {
    struct App(Arc<Soft>, String);
    impl App {
        /// Android writes who asked: what a page would say, with another origin, signed again.
        fn as_app(&self, req: &folio_sync::PasskeyRequest) -> folio_sync::PasskeyRequest {
            folio_sync::PasskeyRequest { origin: self.1.clone(), ..req.clone() }
        }
    }
    impl folio_sync::PasskeyProvider for App {
        fn create(&self, req: &folio_sync::PasskeyRequest) -> Result<folio_sync::PasskeyAnswer, folio_sync::PasskeyError> {
            self.0.provider().create(&self.as_app(req))
        }
        fn get(&self, req: &folio_sync::PasskeyRequest) -> Result<folio_sync::PasskeyAnswer, folio_sync::PasskeyError> {
            self.0.provider().get(&self.as_app(req))
        }
    }
    let (ours, other) = ([0xAB; 32], [0xCD; 32]);
    let srv = Server::start(&["--android-cert", &["AB"; 32].join(":")]);
    let origin = |c: &[u8]| format!("android:apk-key-hash:{}", b64url(c));

    // What Android and the app ask before.
    let base = srv.base.clone();
    let (links, status) = tokio::task::spawn_blocking(move || {
        let get = |p: &str| agent().get(&format!("{base}{p}")).call().unwrap().into_body().read_to_string().unwrap();
        (get("/.well-known/assetlinks.json"), get("/status"))
    })
    .await
    .unwrap();
    let links: serde_json::Value = serde_json::from_str(&links).unwrap();
    assert_eq!(links[1]["target"]["package_name"], "app.folio.nightly");
    assert!(links[0]["target"]["sha256_cert_fingerprints"].as_array().unwrap().contains(&json!(["AB"; 32].join(":"))));
    assert!(status.contains(&b64url(&ours)));
    assert!(folio_sync::passkey::for_android(&srv.base, "app.folio", &ours).await);
    assert!(!folio_sync::passkey::for_android(&srv.base, "app.folio", &other).await);

    let a = ready(&srv, "android@example.test").await;
    let soft = Soft::new(Prf::OnCreate);
    let app = |c: &[u8]| Arc::new(App(soft.clone(), origin(c))) as Arc<dyn folio_sync::PasskeyProvider>;
    // Another app, even one a person installed, does not.
    assert!(a.acct.add_passkey(&app(&other), 0, "x").await.is_err());
    assert!(a.acct.add_passkey(&app(&ours), 0, "Phone").await.unwrap().1);
    let (_d, p) = place();
    assert!(account::sign_in_with_passkey(&srv.base, &app(&other), 0, &p, "b").await.is_err());
    assert_eq!(open(account::sign_in_with_passkey(&srv.base, &app(&ours), 0, &p, "b").await.unwrap()).account, a.account);
}
