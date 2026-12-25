//! What a session may do before it proves itself, against the real `folio-cloud --dev`: the thief of a removed
//! computer who also reads the owner's email, every route of the server, and each way of proving it.

mod common;
mod soft;

use std::time::Duration;

use common::*;
use folio_cloud::{Access, ROUTES};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::account::SlotKind;
use folio_cloud_proto::api::*;
use folio_cloud_proto::crypto::random;
use folio_cloud_proto::recovery::RecoveryKey;
use folio_cloud_proto::wire::{self, ApiError, ClientMsg, ErrorCode, Reject, ServerMsg, Sub};
use folio_sync::account::{self, SignedIn, Unlock};
use folio_sync::secrets::{FileSecrets, account_key, session_key};
use folio_sync::{Account, AccountError, Place, Rejected, SignIn, SyncProblem, SyncState, Transport as _, WsTransport};
use soft::*;

fn why(e: anyhow::Error) -> AccountError {
    e.downcast::<AccountError>().unwrap_or_else(|e| panic!("untyped: {e:#}"))
}

fn reject(e: &anyhow::Error) -> Option<&Reject> {
    e.downcast_ref::<Rejected>().map(|r| &r.0)
}

fn unproven<T: std::fmt::Debug>(r: anyhow::Result<T>) {
    let e = r.unwrap_err();
    assert_eq!(reject(&e), Some(&Reject::Unproven), "{e:#}");
}

async fn call(srv: &Server, method: &str, path: &str, session: &str, body: Vec<u8>) -> (u16, Option<Reject>) {
    let (url, auth, method) = (format!("{}{path}", srv.base), format!("Bearer {session}"), method.to_string());
    tokio::task::spawn_blocking(move || {
        let r = match method.as_str() {
            "GET" => agent().get(&url).header("Authorization", &auth).call(),
            "DELETE" => agent().delete(&url).header("Authorization", &auth).call(),
            "PUT" => agent().put(&url).header("Authorization", &auth).send(&body[..]),
            _ => agent().post(&url).header("Authorization", &auth).send(&body[..]),
        }
        .unwrap();
        let status = r.status().as_u16();
        let b = r.into_body().read_to_vec().unwrap();
        (status, serde_json::from_slice::<ApiError>(&b).ok().and_then(|e| e.reject))
    })
    .await
    .unwrap()
}

/// What the server answers to a hello.
async fn hello(srv: &Server, session: &str, device: Uuid, nb: Uuid) -> ServerMsg {
    let mut ch = WsTransport::new(&srv.base, session).connect().await.unwrap();
    ch.tx.send(ClientMsg::Hello { minor: wire::PROTO_MINOR, device, session: session.into(), subs: vec![Sub { notebook: nb, cursor: 0 }] }).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), ch.rx.recv()).await.unwrap().expect("an answer")
}

/// Someone at a new device with only the code.
async fn at_the_door(srv: &Server, email: &str) -> (tempfile::TempDir, Place, SignedIn) {
    let (d, p) = place();
    let c = code(srv, email).await;
    let s = account::sign_in_code(&srv.base, email, &c, &p, "new").await.unwrap();
    (d, p, s)
}

async fn with_recovery(srv: &Server, email: &str) -> (tempfile::TempDir, Account, String, RecoveryKey) {
    let (d, p) = place();
    let pw = new_password("owner");
    let c = code(srv, email).await;
    let (a, rk) = account::create_account(&srv.base, email, &c, pw.as_bytes(), true, &p, "a").await.unwrap();
    (d, a, pw, rk.unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_route_is_closed_to_a_code_alone() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "routes@example.test", "a").await;
    a.create_local();
    a.edit(|s| s.create_page(None, "Page").unwrap());
    let nb = a.publish().await;
    let (_d, p) = place();
    let device = p.device().unwrap();
    let s = bare_session(&srv, &a.email, &device).await;
    let fill = |path: &str| {
        path.replace("/devices/{id}", &format!("/devices/{}", a.device.id()))
            .replace("{id}", &nb.to_string())
            .replace("{notebook}", &nb.to_string())
            .replace("{doc_key}", wire::WHOLE_NOTEBOOK)
            .replace("{blob}", &"a".repeat(64))
            .replace("{cred}", "AAAA")
    };
    let mut open = Vec::new();
    for (method, path, access) in ROUTES {
        match access {
            Access::Proven => {
                let (status, r) = call(&srv, method, &fill(path), &s, vec![]).await;
                assert_eq!((status, r), (403, Some(Reject::Unproven)), "{method} {path}");
            }
            Access::Any | Access::Returning | Access::Unproven => open.push(format!("{method} {path}")),
            Access::Website => assert_eq!(call(&srv, method, path, &s, vec![]).await.0, 401, "{method} {path}: not a token of the website"),
            Access::Public => {}
        }
    }
    // What is left is only for proving itself. A route added here is a decision: read `http.rs` first.
    assert_eq!(
        open,
        [
            "POST /auth/logout",
            "POST /opaque/register/start",
            "POST /opaque/register/finish",
            "POST /opaque/login/start",
            "POST /opaque/login/finish",
            "PUT /account/setup",
            "POST /account/recover",
            "POST /account/keep",
            "POST /link",
            "GET /link/{id}",
            "POST /link/{id}/claim",
            "POST /link/{id}/answer",
            "POST /link/{id}/done",
            "POST /link/{id}/cancel",
        ]
    );
    // Those do not touch an account that is already there.
    let (req, _) = folio_cloud_proto::opaque::client_register_start(&random::<16>()[..]).unwrap();
    let start = |scope| wire::encode(&OpaqueStart { scope, message: req.clone() });
    assert_eq!(call(&srv, "POST", "/opaque/register/start", &s, start(OpaqueScope::Account)).await, (403, Some(Reject::Unproven)));
    assert_eq!(call(&srv, "POST", "/opaque/register/start", &s, start(OpaqueScope::Notebook(nb))).await, (403, Some(Reject::Unproven)));
    assert_eq!(call(&srv, "POST", "/opaque/login/start", &s, start(OpaqueScope::Notebook(nb))).await, (403, Some(Reject::Unproven)));
    assert_eq!(call(&srv, "POST", "/account/keep", &s, vec![]).await, (403, Some(Reject::Unproven)));
    // The page that adds a passkey, and the WebSocket.
    let page = DesktopStart { purpose: DesktopPurpose::Register { label: "x".into() }, code_challenge: *random::<32>(), state: "A".repeat(43), port: 50_000, recipient: *random::<32>(), lang: "en".into() };
    assert_eq!(call(&srv, "POST", "/auth/desktop/start", &s, wire::encode(&page)).await, (403, Some(Reject::Unproven)));
    assert!(matches!(hello(&srv, &s, device.id(), nb).await, ServerMsg::Error { code: ErrorCode::Unauthorized, .. }));
    assert!(matches!(hello(&srv, &a.session, a.device.id(), nb).await, ServerMsg::Welcome { .. }));
    // Leaving always works.
    assert_eq!(call(&srv, "POST", "/auth/logout", &s, vec![]).await.0, 200);
    assert_eq!(call(&srv, "GET", "/account/keys", &s, vec![]).await.0, 401);
}

/// An account its owner is deleting: a session that proved itself may only keep it, prove itself again or leave.
#[tokio::test(flavor = "multi_thread")]
async fn an_account_being_deleted_only_lets_its_owner_keep_it() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "going@example.test", "a").await;
    let device = a.device.id();
    a.acct.delete().await.unwrap();
    let s = srv.db().new_session(device).unwrap();
    prove(&srv, &s);
    let mut open = Vec::new();
    for (method, path, access) in ROUTES {
        let path_ = path.replace("{id}", &Uuid::nil().to_string()).replace("{notebook}", &Uuid::nil().to_string()).replace("{doc_key}", "x").replace("{blob}", "x").replace("{cred}", "AAAA");
        match access {
            Access::Proven | Access::Unproven => {
                let r = call(&srv, method, &path_, &s, vec![]).await;
                assert!(matches!(r, (403, Some(Reject::Deleting { .. }))), "{method} {path}: {r:?}");
            }
            Access::Any | Access::Returning => open.push(format!("{method} {path}")),
            Access::Website => assert_eq!(call(&srv, method, path, &s, vec![]).await.0, 401, "{method} {path}"),
            Access::Public => {}
        }
    }
    assert_eq!(open, ["POST /auth/logout", "POST /opaque/login/start", "POST /opaque/login/finish", "POST /account/recover", "POST /account/keep"]);
    assert!(matches!(hello(&srv, &s, device, Uuid::nil()).await, ServerMsg::Error { code: ErrorCode::Suspended, .. }));
    assert_eq!(call(&srv, "POST", "/account/keep", &s, vec![]).await.0, 200);
    assert_eq!(call(&srv, "GET", "/account/keys", &s, vec![]).await.0, 200);
}

/// The stolen computer: its whole folder and its keychain, plus the owner's email. The owner removed it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stolen_computer_and_the_email_open_nothing() {
    let srv = Server::start(&[]);
    let (da, a, pw, rk) = with_recovery(&srv, "stolen@example.test").await;
    let b = {
        let (d, p) = place();
        let c = code(&srv, &a.email).await;
        let acct = account::sign_in(&srv.base, &a.email, &c, Unlock::Password(pw.as_bytes()), &p, "stolen").await.unwrap();
        (d, p, acct)
    };
    let store = {
        let d = da.path().join("notebook.db");
        let mut s = folio_store::Store::create(d, folio_store::StoreOptions { device: Some(a.device.id().to_string()), ..Default::default() }).unwrap();
        s.create_page(None, "Page").unwrap();
        std::sync::Arc::new(std::sync::Mutex::new(s))
    };
    let (nb, _, _) = a.publish(store, None, false).await.unwrap();
    b.2.notebooks().await.unwrap();
    let ak = b.1.secrets.get(&account_key(a.account)).unwrap().expect("the thief has the account key").to_vec();
    let old = b.2.session.clone();

    a.confirm_password(pw.as_bytes()).await.unwrap();
    a.remove_device(b.2.device.id()).await.unwrap();
    assert_eq!(srv.db().notebook(nb).unwrap().unwrap().epoch, 2);
    let left: i64 = srv.db().conn().query_row("SELECT COUNT(*) FROM sessions WHERE device_id = ?1", [b.2.device.id().to_string()], |r| r.get(0)).unwrap();
    assert_eq!(left, 0, "its sessions ended");
    assert_eq!(call(&srv, "GET", "/account/keys", &old, vec![]).await.0, 401);

    // The code from the email, with the removed device's own key: a session, and nothing else.
    let s = bare_session(&srv, &a.email, &b.2.device).await;
    folio_secrets::SecretStore::put(&FileSecrets::in_data_dir(b.0.path()), &session_key(b.2.device.id()), s.as_bytes()).unwrap();
    // The real client, which holds the account key, the identity and everything the computer had.
    let thief = Account::resume_local(&b.1).await.unwrap().expect("it opens on that computer");
    unproven(thief.info().await);
    unproven(thief.devices().await);
    unproven(thief.notebooks().await);
    unproven(thief.passkeys().await);
    unproven(thief.access(nb, None).await);
    unproven(thief.transport().get_snapshot(nb, wire::WHOLE_NOTEBOOK).await);
    unproven(thief.transport().batches_after(nb, 0).await);
    unproven(thief.delete_notebook(nb).await);
    unproven(thief.remove_device(a.device.id()).await);
    unproven(thief.new_recovery_key().await);
    unproven(thief.reset_password(new_password("thief").as_bytes()).await);
    unproven(thief.add_passkey(&Soft::new(Prf::OnUse).provider(), 0, "x").await);
    unproven(thief.pending_links().await);
    let e = thief.start_engine(fast_cfg(thief.account, &thief.session));
    wait_until(Duration::from_secs(10), "refused", || matches!(e.status().borrow().state, SyncState::Error { problem: SyncProblem::SessionEnded, .. })).await;
    // Nothing made from the account key proves anything.
    let mut from_ak = vec![<[u8; 32]>::try_from(&ak[..]).unwrap()];
    for info in ["folio-cloud/reauth/v1", "folio-cloud/recovery-proof/v1", "proof"] {
        from_ak.push(*folio_cloud_proto::crypto::hkdf32(&ak, info.as_bytes(), &[a.account.as_bytes()]));
    }
    for proof in from_ak {
        assert_eq!(call(&srv, "POST", "/account/recover", &s, wire::encode(&RecoveryProof { proof })).await.0, 401);
    }
    // It cannot answer its own request for help: showing the code takes a proven session.
    let second = {
        let (_d, p) = place();
        bare_session(&srv, &a.email, &p.device().unwrap()).await
    };
    let (_g, _p, asks) = at_the_door(&srv, &a.email).await;
    let link = asks.start_link().await.unwrap().link();
    let offer = wire::encode(&LinkOffer { run: 1, locator: "AAAA".into(), message: vec![0; 33] });
    for session in [&s, &second] {
        assert_eq!(call(&srv, "POST", &format!("/link/{link}/offer"), session, offer.clone()).await, (403, Some(Reject::Unproven)));
    }
    // It is still out for the others, and the account is as it was.
    let listed = async || a.devices().await.unwrap().iter().any(|d| d.id == b.2.device.id());
    assert!(!listed().await);
    let kinds: Vec<_> = srv.db().account_slots(a.account).unwrap().iter().map(|s| s.kind.text()).collect();
    assert_eq!(kinds.len(), 2, "{kinds:?}");

    // The owner still gets in every way.
    let (_d1, _p1, s1) = at_the_door(&srv, &a.email).await;
    s1.unlock(Unlock::Password(pw.as_bytes())).await.unwrap().notebooks().await.unwrap();
    let (_d2, _p2, s2) = at_the_door(&srv, &a.email).await;
    s2.unlock(Unlock::Recovery(&rk)).await.unwrap().notebooks().await.unwrap();
    // And the computer, found again, once its session proves the password.
    let c = code(&srv, &a.email).await;
    let back = account::sign_in(&srv.base, &a.email, &c, Unlock::Password(pw.as_bytes()), &b.1, "found").await.unwrap();
    assert_eq!(back.device.id(), b.2.device.id());
    back.access(nb, None).await.unwrap();
    assert!(listed().await);
}

/// The recovery key proves itself before anything is read, a limited number of times.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn wrong_recovery_keys_are_counted() {
    let srv = Server::start(&[]);
    let (_d, a, pw, rk) = with_recovery(&srv, "guess@example.test").await;
    let (_d2, _p, s) = at_the_door(&srv, &a.email).await;
    for _ in 0..10 {
        assert_eq!(why(s.unlock(Unlock::Recovery(&RecoveryKey::generate())).await.unwrap_err()), AccountError::WrongRecoveryKey);
    }
    let e = why(s.unlock(Unlock::Recovery(&rk)).await.unwrap_err());
    let AccountError::Locked { retry_after_ms } = e else { panic!("{e}") };
    assert!((14 * 60_000..=15 * 60_000).contains(&retry_after_ms));
    // Another session waits too; the password does not.
    let (_d3, _p3, s3) = at_the_door(&srv, &a.email).await;
    assert!(matches!(why(s3.unlock(Unlock::Recovery(&rk)).await.unwrap_err()), AccountError::Locked { .. }));
    s3.unlock(Unlock::Password(pw.as_bytes())).await.unwrap();
    srv.db().conn().execute("UPDATE accounts SET recovery_locked_until = 1", []).unwrap();
    s.unlock(Unlock::Recovery(&rk)).await.unwrap();

    // The server keeps neither the key nor the proof, only its hash.
    let proof = rk.proof(a.account);
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_not_stored(srv.dir.path(), &[("the recovery proof", proof.to_vec())]);

    // A new key brings its own proof; its slot without one is refused; the old key is over.
    let slot = Slot { kind: SlotKind::Recovery, wrapped: vec![0; folio_cloud_proto::crypto::WRAP_OVERHEAD + 32] };
    a.confirm_password(pw.as_bytes()).await.unwrap();
    assert_eq!(call(&srv, "PUT", "/account/slots", &a.session, wire::encode(&PutAccountSlots { slots: vec![slot], recovery_proof: None })).await.0, 400);
    let new = a.new_recovery_key().await.unwrap();
    let (_d4, _p4, s4) = at_the_door(&srv, &a.email).await;
    assert_eq!(why(s4.unlock(Unlock::Recovery(&rk)).await.unwrap_err()), AccountError::WrongRecoveryKey);
    s4.unlock(Unlock::Recovery(&new)).await.unwrap();
}

/// A new password without the old one: after the recovery key, a passkey or another device, for a while.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_forgotten_password_is_replaced_from_each_way_in() {
    let mut srv = Server::start(&[]);
    let (_d, a, pw, rk) = with_recovery(&srv, "forgot@example.test").await;
    let soft = Soft::new(Prf::OnUse);
    assert!(a.add_passkey(&soft.provider(), 0, "PC").await.unwrap().1);
    let mut last = pw;
    for way in ["recovery", "passkey", "link"] {
        let (_d, p) = place();
        let b = match way {
            "recovery" => {
                let c = code(&srv, &a.email).await;
                account::sign_in(&srv.base, &a.email, &c, Unlock::Recovery(&rk), &p, way).await.unwrap()
            }
            "passkey" => match account::sign_in_with_passkey(&srv.base, &soft.provider(), 0, &p, way).await.unwrap() {
                SignIn::Open(b) => b,
                s => panic!("closed: {s:?}"),
            },
            _ => {
                let c = code(&srv, &a.email).await;
                let s = account::sign_in_code(&srv.base, &a.email, &c, &p, way).await.unwrap();
                let mut g = s.start_link().await.unwrap();
                let r = a.pending_links().await.unwrap().remove(0);
                let mut h = a.show_link_code(&r).await.unwrap();
                let typed = h.code().to_string();
                let host = tokio::spawn(async move { h.wait().await });
                let b = g.enter(&typed).await.unwrap();
                host.await.unwrap().unwrap();
                b
            }
        };
        // It is a device like any other…
        b.notebooks().await.unwrap();
        // … that has not shown the password, for what asks for it.
        if way != "recovery" {
            assert_eq!(why(b.new_recovery_key().await.unwrap_err()), AccountError::ConfirmPassword, "{way}");
        }
        let new = new_password(way);
        b.reset_password(new.as_bytes()).await.unwrap_or_else(|e| panic!("{way}: {e:#}"));
        let (_d, _p, s) = at_the_door(&srv, &a.email).await;
        assert!(matches!(why(s.unlock(Unlock::Password(last.as_bytes())).await.unwrap_err()), AccountError::WrongPassword { .. }), "{way}");
        s.unlock(Unlock::Password(new.as_bytes())).await.unwrap();
        last = new;
    }
    // Coming in with the password gives no right to change it later without it…
    let (_d, _p, s) = at_the_door(&srv, &a.email).await;
    let b = s.unlock(Unlock::Password(last.as_bytes())).await.unwrap();
    srv.restart();
    assert_eq!(why(b.reset_password(new_password("x").as_bytes()).await.unwrap_err()), AccountError::ConfirmPassword);
    // … and who came in with the recovery key may take longer than the server remembers.
    let (_d, _p, s) = at_the_door(&srv, &a.email).await;
    let b = s.unlock(Unlock::Recovery(&rk)).await.unwrap();
    srv.restart();
    b.reset_password(new_password("slow").as_bytes()).await.unwrap();
}
