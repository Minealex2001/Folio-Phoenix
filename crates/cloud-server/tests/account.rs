//! Folio Cloud accounts end to end (C3a), against the real `folio-cloud --dev`: sign-in codes,
//! OPAQUE password, recovery key, signed device list. Passwords are made at run time; secrets go to
//! a file in each temporary folder.

mod common;

use std::time::Duration;

use common::*;
use folio_cloud_proto::account::{DeviceList, Identity, ListedDevice};
use folio_cloud_proto::wire::Reject;
use folio_sync::account::{self, Unlock};
use folio_sync::{AccountError, Rejected, Transport as _};

fn account_error(e: &anyhow::Error) -> Option<&AccountError> {
    e.downcast_ref::<AccountError>()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn create_then_sign_in_on_a_second_device() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "one@example.test", "a").await;
    let b = Client::another_device(&srv, &a, "b").await;
    assert_eq!(a.account, b.account, "one account");
    assert_ne!(a.device.id(), b.device.id(), "two devices");
    assert_eq!(a.acct.identity_public(), b.acct.identity_public(), "the second device opened the same identity with the account key");
    // Creating it again from the same address: it exists.
    let (_d, p1) = place();
    let c = code(&srv, &a.email).await;
    let e = account::create_account(&srv.base, &a.email, &c, new_password("x").as_bytes(), false, &p1, "c").await.unwrap_err();
    assert_eq!(account_error(&e), Some(&AccountError::AccountExists));
    // Signing in to an address without an account.
    let (_d2, place2) = place();
    let c = code(&srv, "nobody@example.test").await;
    let e = account::sign_in(&srv.base, "nobody@example.test", &c, Unlock::Password(new_password("any").as_bytes()), &place2, "c").await.unwrap_err();
    assert_eq!(account_error(&e), Some(&AccountError::NoAccount));
    // The same data folder later: the saved session and keys, no code.
    let again = folio_sync::Account::resume(&folio_sync::Place { data_dir: b.dir.path().to_path_buf(), secrets: std::sync::Arc::new(folio_sync::secrets::FileSecrets::in_data_dir(b.dir.path())) }, &srv.base).await.unwrap().expect("resumed");
    assert_eq!((again.account, again.device.id()), (b.account, b.device.id()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn wrong_password_is_refused_then_locked() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "locked@example.test", "a").await;
    let wrong = new_password("wrong");
    let (_d, place) = place();
    let c = code(&srv, &a.email).await;
    let s = account::sign_in_code(&srv.base, &a.email, &c, &place, "x").await.unwrap();
    // The right one in between starts the count again.
    let e = s.unlock(Unlock::Password(wrong.as_bytes())).await.unwrap_err();
    assert_eq!(account_error(&e), Some(&AccountError::WrongPassword { left: Some(9) }));
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    // Ten in a row, counting down, then minutes.
    for left in (0..10).rev() {
        let e = s.unlock(Unlock::Password(wrong.as_bytes())).await.unwrap_err();
        assert_eq!(account_error(&e), Some(&AccountError::WrongPassword { left: Some(left) }), "{e:#}");
    }
    // While locked, even the right password waits.
    let e = s.unlock(Unlock::Password(a.password.as_bytes())).await.unwrap_err();
    let Some(AccountError::Locked { retry_after_ms }) = account_error(&e) else { panic!("{e:#}") };
    assert!((14 * 60_000..=15 * 60_000).contains(retry_after_ms), "{retry_after_ms} ms");
    // Nothing was deleted: once the lock is over (its time moved back here), it opens.
    srv.db().conn().execute("UPDATE opaque_records SET locked_until = 1", []).unwrap();
    // One more wrong one locks at once, for twice as long.
    let e = s.unlock(Unlock::Password(wrong.as_bytes())).await.unwrap_err();
    assert_eq!(account_error(&e), Some(&AccountError::WrongPassword { left: Some(0) }));
    let e = s.unlock(Unlock::Password(wrong.as_bytes())).await.unwrap_err();
    let Some(AccountError::Locked { retry_after_ms }) = account_error(&e) else { panic!("{e:#}") };
    assert!((29 * 60_000..=30 * 60_000).contains(retry_after_ms), "{retry_after_ms} ms");
    srv.db().conn().execute("UPDATE opaque_records SET locked_until = 1", []).unwrap();
    assert_eq!(s.unlock(Unlock::Password(a.password.as_bytes())).await.unwrap().account, a.account);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn recovery_key_signs_in_and_sets_a_new_password() {
    let srv = Server::start(&[]);
    let email = "recover@example.test";
    let (_d1, p1) = place();
    let first = new_password("first");
    let c = code(&srv, email).await;
    let (a, rk) = account::create_account(&srv.base, email, &c, first.as_bytes(), true, &p1, "a").await.unwrap();
    let rk = rk.expect("a recovery key");
    // A wrong recovery key.
    let (_d2, p2) = place();
    let other = folio_cloud_proto::recovery::RecoveryKey::generate();
    let c = code(&srv, email).await;
    let e = account::sign_in(&srv.base, email, &c, Unlock::Recovery(&other), &p2, "b").await.unwrap_err();
    assert_eq!(account_error(&e), Some(&AccountError::WrongRecoveryKey));
    // The right one, typed back from its text.
    let typed = folio_cloud_proto::recovery::RecoveryKey::parse(&rk.to_text().to_lowercase()).unwrap();
    let c = code(&srv, email).await;
    let b = account::sign_in(&srv.base, email, &c, Unlock::Recovery(&typed), &p2, "b").await.unwrap();
    assert_eq!(b.identity_public(), a.identity_public());
    // A new password from the recovered device; the old one stops working.
    let second = new_password("second");
    b.reset_password(second.as_bytes()).await.unwrap();
    let (_d3, p3) = place();
    let c = code(&srv, email).await;
    let e = account::sign_in(&srv.base, email, &c, Unlock::Password(first.as_bytes()), &p3, "c").await.unwrap_err();
    assert!(matches!(account_error(&e), Some(AccountError::WrongPassword { .. })));
    let c = code(&srv, email).await;
    let d = account::sign_in(&srv.base, email, &c, Unlock::Password(second.as_bytes()), &p3, "c").await.unwrap();
    assert_eq!(d.identity_public(), a.identity_public());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn codes_expire_wear_out_and_are_limited() {
    let srv = Server::start(&["--code-ttl-secs", "1", "--codes-per-email", "4"]);
    let email = "codes@example.test";
    let (_d, place) = place();
    let pw = new_password("p");
    // Expired.
    let c = code(&srv, email).await;
    tokio::time::sleep(Duration::from_millis(2200)).await;
    let e = account::create_account(&srv.base, email, &c, pw.as_bytes(), false, &place, "a").await.unwrap_err();
    assert_eq!(account_error(&e), Some(&AccountError::CodeGone));
    // Five wrong tries use the code up: the right one no longer works.
    let c = code(&srv, email).await;
    let wrong = format!("{:08}", (c.parse::<u64>().unwrap() + 1) % 100_000_000);
    for _ in 0..5 {
        let e = account::create_account(&srv.base, email, &wrong, pw.as_bytes(), false, &place, "a").await.unwrap_err();
        assert_eq!(account_error(&e), Some(&AccountError::WrongCode));
    }
    let e = account::create_account(&srv.base, email, &c, pw.as_bytes(), false, &place, "a").await.unwrap_err();
    assert_eq!(account_error(&e), Some(&AccountError::CodeGone));
    // Codes per address and hour: two more go out, the fifth is refused.
    account::request_code(&srv.base, email).await.unwrap();
    account::request_code(&srv.base, email).await.unwrap();
    let e = account::request_code(&srv.base, email).await.unwrap_err();
    assert!(matches!(e.downcast_ref::<Rejected>(), Some(Rejected(Reject::RateLimited { .. }))), "{e:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_device_list_forged_by_the_server_is_refused() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "owner@example.test", "a").await;
    let c = Client::signup(&srv, "member@example.test", "c").await;
    a.create_local();
    a.edit(|s| s.create_page(None, "Page").unwrap());
    let nb = a.publish().await;
    a.add_member(nb, &c, folio_cloud_proto::wire::Role::Editor).await;
    // The server swaps A's list for one listing a device of its own, signed by a key it made.
    let fake = Identity::generate();
    let rogue = folio_cloud_proto::crypto::Ed25519Pair::generate();
    let forged = DeviceList { account: a.account, version: 9, devices: vec![ListedDevice { id: folio_cloud_proto::Uuid::new_v4(), ed25519: rogue.public(), added_ms: 0, x25519: None }], removed: vec![] }.sign(&fake.ed25519);
    srv.db().put_device_list(a.account, &forged, 9).unwrap();
    // A new device of A refuses it while signing in.
    let (_d, place) = place();
    let code_ = code(&srv, &a.email).await;
    let e = account::sign_in(&srv.base, &a.email, &code_, Unlock::Password(a.password.as_bytes()), &place, "a2").await.unwrap_err();
    assert!(format!("{e:#}").contains("device list"), "{e:#}");
    // A member joining the notebook refuses it too (it would trust the server's device).
    let r = c.acct.join(nb, None, &c.store_path(), c.opts()).await;
    assert!(r.is_err_and(|e| format!("{e:#}").contains("device list")));
    // The bundle really carries the forged list (the refusal is the client's, not a missing list).
    let b = c.t.roster(nb).await.unwrap();
    assert!(b.devices.iter().any(|d| d.account == a.account && d.signed == forged));
}
