//! «Usar un equipo con sesión» against the real `folio-cloud --dev` (C3b): the right code, wrong ones, used
//! up, expired, used again, cancelled from either side, and a server that changes the messages.

mod common;
mod soft;

use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use common::*;
use folio_cloud_proto::api::*;
use folio_cloud_proto::crypto::random;
use folio_cloud_proto::wire;
use folio_sync::account::{self, SignedIn, Unlock};
use folio_sync::{AccountError, LinkGuest, LinkHost, SyncEvent};
use soft::{agent, assert_not_stored, post};

fn why(e: anyhow::Error) -> AccountError {
    e.downcast::<AccountError>().unwrap_or_else(|e| panic!("untyped: {e:#}"))
}

/// A new device of `a` that only has a session, talking to `base`.
async fn new_device(srv: &Server, base: &str, a: &Client) -> (tempfile::TempDir, folio_sync::Place, SignedIn) {
    let (d, p) = place();
    let c = code(srv, &a.email).await;
    let s = account::sign_in_code(base, &a.email, &c, &p, "new").await.unwrap();
    (d, p, s)
}

/// The guest asked and the host shows a code.
async fn started(a: &Client, s: &SignedIn) -> (LinkGuest, LinkHost) {
    let g = s.start_link().await.unwrap();
    let reqs = a.acct.pending_links().await.unwrap();
    let r = reqs.iter().find(|r| r.link == g.link()).expect("the request is listed");
    (g, a.acct.show_link_code(r).await.unwrap())
}

/// The same code with its last character changed: right locator, wrong secret.
fn almost(code: &str) -> String {
    let last = if code.ends_with('A') { 'B' } else { 'A' };
    format!("{}{last}", &code[..code.len() - 1])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_right_code_opens_the_account() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "link@example.test", "a").await;
    let engine = a.acct.start_engine(fast_cfg(a.account, &a.session));
    let mut events = engine.events();
    wait_until(Duration::from_secs(10), "connected", || engine.status().borrow().state == folio_sync::SyncState::UpToDate).await;
    let (_d, p, s) = new_device(&srv, &srv.base, &a).await;
    let mut g = s.start_link().await.unwrap();
    let SyncEvent::LinkRequested(r) = tokio::time::timeout(Duration::from_secs(5), events.recv()).await.unwrap().unwrap() else { panic!("another event") };
    assert_eq!((r.link, r.label.as_str(), r.device), (g.link(), "new", p.device().unwrap().id()));
    assert!((200_000..=300_000).contains(&r.expires_in_ms));
    // Nothing to type yet.
    assert!(tokio::time::timeout(Duration::from_millis(300), g.wait_code()).await.is_err());
    let mut h = a.acct.show_link_code(&r).await.unwrap();
    let code = h.code().to_string();
    assert_eq!(code.len(), 14, "LLLL-SSSS-SSSS");
    g.wait_code().await.unwrap();
    // Not a code: no try used.
    assert_eq!(why(g.enter("1234").await.unwrap_err()), AccountError::BadLinkCode);
    let host = tokio::spawn(async move { h.wait().await });
    let b = g.enter(&code.to_lowercase().replace('-', " ")).await.unwrap();
    host.await.unwrap().unwrap();
    assert_eq!(b.identity_public(), a.acct.identity_public());
    let ak = p.secrets.get(&folio_sync::secrets::account_key(a.account)).unwrap().unwrap().to_vec();
    assert_eq!(ak, a.place().secrets.get(&folio_sync::secrets::account_key(a.account)).unwrap().unwrap().to_vec());
    assert_eq!(tokio::time::timeout(Duration::from_secs(5), events.recv()).await.unwrap().unwrap(), SyncEvent::LinkEnded { link: r.link });
    // It is over: nothing pending, and the same code does nothing.
    assert!(a.acct.pending_links().await.unwrap().is_empty());
    assert_eq!(why(g.enter(&code).await.unwrap_err()), AccountError::LinkCancelled);
    // The new device is in the signed list, so it can help too.
    let (_d2, _p2, s2) = new_device(&srv, &srv.base, &a).await;
    let mut g2 = s2.start_link().await.unwrap();
    let mut h2 = b.show_link_code(&b.pending_links().await.unwrap()[0]).await.unwrap();
    let c2 = h2.code().to_string();
    let host = tokio::spawn(async move { h2.wait().await });
    g2.enter(&c2).await.unwrap();
    host.await.unwrap().unwrap();

    tokio::time::sleep(Duration::from_millis(2500)).await;
    let secret = |c: &str| {
        let c = c.replace('-', "");
        vec![("the code", c.clone().into_bytes()), ("the code's secret", c[4..].as_bytes().to_vec()), ("the code as shown", format!("{}-{}", &c[4..8], &c[8..]).into_bytes())]
    };
    let mut secrets = vec![("the account key", ak)];
    secrets.extend(secret(&code));
    secrets.extend(secret(&c2));
    assert_not_stored(srv.dir.path(), &secrets);
    engine.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn wrong_codes_run_out() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "wrong@example.test", "a").await;
    let (_d, _p, s) = new_device(&srv, &srv.base, &a).await;
    // Twice wrong, then right.
    let (mut g, mut h) = started(&a, &s).await;
    let code = h.code().to_string();
    let host = tokio::spawn(async move { h.wait().await });
    for _ in 0..2 {
        assert_eq!(why(g.enter(&almost(&code)).await.unwrap_err()), AccountError::WrongLinkCode);
    }
    g.enter(&code).await.unwrap();
    host.await.unwrap().unwrap();
    // Three times wrong: over, for both, and the right code comes too late.
    let (_d, _p, s) = new_device(&srv, &srv.base, &a).await;
    let (mut g, mut h) = started(&a, &s).await;
    let code = h.code().to_string();
    let host = tokio::spawn(async move { h.wait().await });
    let mut last = None;
    for _ in 0..3 {
        last = Some(why(g.enter(&almost(&code)).await.unwrap_err()));
    }
    assert_eq!(last, Some(AccountError::LinkExhausted));
    assert_eq!(why(host.await.unwrap().unwrap_err()), AccountError::LinkExhausted);
    assert!(g.enter(&code).await.is_err());
    // A wrong first group: the server counts those itself.
    let (mut g, h) = started(&a, &s).await;
    let code = h.code().to_string();
    let other = format!("{}{}", if code.starts_with("AAAA") { "BBBB" } else { "AAAA" }, &code[4..]);
    for i in 0..5 {
        let e = why(g.enter(&other).await.unwrap_err());
        assert_eq!(e, if i < 4 { AccountError::WrongLinkCode } else { AccountError::LinkExhausted });
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn expired_and_cancelled() {
    let srv = Server::start(&["--link-ttl-secs", "2"]);
    let a = Client::signup(&srv, "late@example.test", "a").await;
    let (_d, _p, s) = new_device(&srv, &srv.base, &a).await;
    // Expired while both wait.
    let (mut g, mut h) = started(&a, &s).await;
    let code = h.code().to_string();
    assert_eq!(why(h.wait().await.unwrap_err()), AccountError::LinkExpired);
    assert_eq!(why(g.enter(&code).await.unwrap_err()), AccountError::LinkExpired);
    // The new device cancels.
    let (g, mut h) = started(&a, &s).await;
    g.cancel().await.unwrap();
    assert_eq!(why(h.wait().await.unwrap_err()), AccountError::LinkCancelled);
    // The one that shows the code cancels.
    let (mut g, h) = started(&a, &s).await;
    let code = h.code().to_string();
    h.cancel().await.unwrap();
    assert_eq!(why(g.enter(&code).await.unwrap_err()), AccountError::LinkCancelled);
    // Turned down before any code.
    let mut g = s.start_link().await.unwrap();
    a.acct.refuse_link(g.link()).await.unwrap();
    assert_eq!(why(g.wait_code().await.unwrap_err()), AccountError::LinkCancelled);
    // Asking again drops the earlier request.
    let mut g1 = s.start_link().await.unwrap();
    let g2 = s.start_link().await.unwrap();
    assert_eq!(why(g1.wait_code().await.unwrap_err()), AccountError::LinkCancelled);
    let l = a.acct.pending_links().await.unwrap();
    assert_eq!(l.iter().map(|r| r.link).collect::<Vec<_>>(), [g2.link()]);
}

/// Only the account's devices, and only those with the keys, can show a code.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn others_cannot_help_or_look() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "who@example.test", "a").await;
    let stranger = Client::signup(&srv, "stranger@example.test", "x").await;
    let b = Client::another_device(&srv, &a, "b").await;
    let (_d, _p, s) = new_device(&srv, &srv.base, &a).await;
    let mut g = s.start_link().await.unwrap();
    let r = a.acct.pending_links().await.unwrap().remove(0);
    assert!(stranger.acct.pending_links().await.unwrap().is_empty());
    assert_eq!(why(stranger.acct.show_link_code(&r).await.unwrap_err()), AccountError::LinkExpired, "to others it does not exist");
    assert_eq!(why(stranger.acct.refuse_link(r.link).await.unwrap_err()), AccountError::LinkExpired);
    // A device with a session but without the keys (another new one): it is not in the signed list.
    let bare = folio_sync::Device::load_or_create(Box::new(folio_sync::FileKeyStore::in_data_dir(tempfile::tempdir().unwrap().path()))).unwrap();
    let session = bare_session(&srv, &a.email, &bare).await;
    let offer = wire::encode(&LinkOffer { run: 1, locator: "AAAA".into(), message: vec![0; 33] });
    assert_eq!(post(&srv.base, &format!("/link/{}/offer", r.link), Some(&session), offer).await.0, 403);
    assert_eq!(post(&srv.base, &format!("/link/{}/cancel", r.link), Some(&session), vec![]).await.0, 403);
    // The first to show a code has it; a second one is told so.
    let mut h = a.acct.show_link_code(&r).await.unwrap();
    assert!(matches!(why(b.acct.show_link_code(&r).await.unwrap_err()), AccountError::LinkTaken));
    let code = h.code().to_string();
    let host = tokio::spawn(async move { h.wait().await });
    g.enter(&code).await.unwrap();
    host.await.unwrap().unwrap();
}

/// A request with a session whose email code alone was stolen gets nothing without a code from a device.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn requests_are_limited() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "many@example.test", "a").await;
    let (_d, _p, s) = new_device(&srv, &srv.base, &a).await;
    let mut n = 0;
    let e = loop {
        match s.start_link().await {
            Ok(_) => n += 1,
            Err(e) => break why(e),
        }
        assert!(n < 100);
    };
    assert!(matches!(e, AccountError::Locked { .. }) && n == 20, "{n} {e:?}");
    // The password still works meanwhile.
    s.unlock(Unlock::Password(a.password.as_bytes())).await.unwrap();
}

// ------------------------------------------------------------------ a server that changes messages

type Change = Arc<dyn Fn(&str, bool, Vec<u8>) -> Vec<u8> + Send + Sync>;

/// A proxy in front of the server that passes every `/link` message through `change` (path, whether it is
/// an answer of the server, body).
async fn tampering(srv: &Server, change: Change) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let app = axum::Router::new().fallback(forward).with_state((srv.base.clone(), change));
    tokio::spawn(async move { axum::serve(l, app).await });
    base
}

async fn forward(State((base, change)): State<(String, Change)>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> (StatusCode, Vec<u8>) {
    let path = uri.path().to_string();
    let url = format!("{base}{uri}");
    tokio::task::spawn_blocking(move || {
        let link = path.starts_with("/link/");
        let auth = headers.get("authorization").map(|v| v.to_str().unwrap().to_string()).unwrap_or_default();
        let body = if link && !body.is_empty() { change(&path, false, body.to_vec()) } else { body.to_vec() };
        let r = match method.as_str() {
            "GET" => agent().get(&url).header("authorization", &auth).call(),
            m => (if m == "PUT" { agent().put(&url) } else { agent().post(&url) }).header("authorization", &auth).header("content-type", "application/cbor").send(&body[..]),
        }
        .unwrap();
        let status = StatusCode::from_u16(r.status().as_u16()).unwrap();
        let out = r.into_body().read_to_vec().unwrap();
        let out = if link && status == 200 && !out.is_empty() { change(&path, true, out) } else { out };
        (status, out)
    })
    .await
    .unwrap()
}

fn edit<T: serde::Serialize + serde::de::DeserializeOwned>(b: &[u8], f: impl FnOnce(&mut T)) -> Vec<u8> {
    let mut v: T = wire::decode(b).unwrap();
    f(&mut v);
    wire::encode(&v)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_that_changes_the_messages_gets_nothing_through() {
    let srv = Server::start(&["--codes-per-email", "1000"]);
    let a = Client::signup(&srv, "mitm@example.test", "a").await;
    let grant = |f: fn(&mut Vec<u8>, &mut Vec<u8>)| -> Change {
        Arc::new(move |p, answer, b| {
            // The long poll: `/link/<id>`.
            if !answer || p.matches('/').count() != 2 {
                return b;
            }
            edit::<LinkView>(&b, |v| {
                if let LinkPhase::Granted { confirm, wrapped, .. } = &mut v.phase {
                    f(confirm, wrapped);
                }
            })
        })
    };
    let claim = |f: fn(&mut LinkClaimed)| -> Change { Arc::new(move |p, answer, b| if answer && p.ends_with("/claim") { edit(&b, f) } else { b }) };
    let reply = |f: fn(&mut LinkAnswer)| -> Change { Arc::new(move |p, answer, b| if !answer && p.ends_with("/answer") { edit(&b, f) } else { b }) };
    let cases: Vec<(&str, Change)> = vec![
        ("the host's first message", claim(|c| c.message[7] ^= 1)),
        ("a first message of the server's own", claim(|c| c.message[1..].copy_from_slice(&random::<32>()[..]))),
        ("the host's device", claim(|c| c.host = folio_cloud_proto::Uuid::new_v4())),
        ("the host's key", claim(|c| c.host_key[0] ^= 1)),
        ("the run", claim(|c| c.run += 1)),
        ("the guest's message", reply(|r| r.message[7] ^= 1)),
        ("the guest's confirmation", reply(|r| r.confirm[0] ^= 1)),
        ("the host's confirmation", grant(|c, _| c[0] ^= 1)),
        ("the wrapped key", grant(|_, w| w[40] ^= 1)),
        ("a key of the server's own", grant(|_, w| *w = [&random::<32>()[..], &w[32..]].concat())),
    ];
    for (what, change) in cases {
        let base = tampering(&srv, change).await;
        let (_d, p, s) = new_device(&srv, &base, &a).await;
        let (mut g, mut h) = started(&a, &s).await;
        let code = h.code().to_string();
        let host = tokio::spawn(async move { h.wait().await });
        // Three tries with the right code: none works.
        let mut e = None;
        for _ in 0..3 {
            let r = tokio::time::timeout(Duration::from_secs(20), g.enter(&code)).await.expect(what);
            let err = r.map(|_| ()).expect_err(what);
            let err = err.downcast::<AccountError>().map_or_else(|e| format!("{e:#}"), |e| format!("{e:?}"));
            let again = err == "WrongLinkCode";
            e = Some(err);
            if !again {
                break;
            }
        }
        println!("{what}: {}", e.unwrap());
        assert!(p.secrets.get(&folio_sync::secrets::account_key(a.account)).unwrap().is_none(), "{what}: no key arrived");
        let _ = g.cancel().await;
        assert!(host.await.unwrap().is_err(), "{what}");
    }
}
