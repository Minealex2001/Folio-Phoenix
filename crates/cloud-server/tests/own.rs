//! What people do with their own account, against the real server: move it to another address, take what the
//! server knows, delete it and change their mind; and the notices they get by mail.

mod common;
mod soft;

use std::time::Duration;

use common::*;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::wire::{Reject, Role};
use folio_sync::account::{self, SignIn, Unlock};
use folio_sync::{Account, AccountError, Rejected, http_status};
use rusqlite::Connection;
use soft::{Prf, Soft};

fn why(e: &anyhow::Error) -> Option<&AccountError> {
    e.downcast_ref()
}

fn refused(e: &anyhow::Error) -> Option<&Reject> {
    e.downcast_ref::<Rejected>().map(|r| &r.0)
}

fn db(srv: &Server) -> Connection {
    let c = Connection::open(srv.dir.path().join("folio-cloud.db")).unwrap();
    c.busy_timeout(Duration::from_secs(5)).unwrap();
    c
}

async fn kinds(srv: &Server, email: &str) -> Vec<String> {
    folio_sync::dev::mails(&srv.base, email).await.unwrap().into_iter().map(|m| m.0).filter(|k| k != "code").collect()
}

/// The notices to `email` (codes aside) once there are `n`: they go out after the answer.
async fn notices(srv: &Server, email: &str, n: usize) -> Vec<String> {
    for _ in 0..200 {
        let k = kinds(srv, email).await;
        if k.len() >= n {
            return k;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("only {:?} came", kinds(srv, email).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_moves_to_another_address() {
    let mut srv = Server::start(&[]);
    let a = Client::signup(&srv, "old@example.test", "a").await;
    let other = Client::signup(&srv, "taken@example.test", "b").await;

    // Creating the account proved the password a moment ago: a session that did not has to.
    let late = Client::another_device(&srv, &a, "a2").await;
    srv.restart();
    assert_eq!(why(&a.acct.change_email_start("new@example.test").await.unwrap_err()), Some(&AccountError::ConfirmPassword));
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    assert_eq!(why(&a.acct.change_email_start("Taken@example.test").await.unwrap_err()), Some(&AccountError::AddressTaken));
    a.acct.change_email_start(" New@Example.test ").await.unwrap();
    let c = folio_sync::dev::last_code(&srv.base, "new@example.test").await.unwrap();
    assert_eq!(kinds(&srv, "new@example.test").await, ["change_code"]);

    // The code is this account's, for this address, and no sign-in code.
    let wrong = if c == "00000000" { "11111111" } else { "00000000" };
    assert_eq!(why(&a.acct.change_email_finish("new@example.test", wrong).await.unwrap_err()), Some(&AccountError::WrongCode));
    assert_eq!(why(&a.acct.change_email_finish("else@example.test", &c).await.unwrap_err()), Some(&AccountError::CodeGone));
    assert_eq!(why(&other.acct.change_email_finish("new@example.test", &c).await.unwrap_err()), Some(&AccountError::CodeGone));
    let (_d, p) = place();
    assert_eq!(why(&account::sign_in(&srv.base, "new@example.test", &c, Unlock::Password(a.password.as_bytes()), &p, "x").await.unwrap_err()), Some(&AccountError::CodeGone));
    a.acct.change_email_finish("new@example.test", &c).await.unwrap();
    assert_eq!(why(&a.acct.change_email_finish("new@example.test", &c).await.unwrap_err()), Some(&AccountError::CodeGone), "used once");

    assert_eq!(notices(&srv, "old@example.test", 1).await, ["address_changed"]);
    assert_eq!(a.acct.info().await.unwrap().email, "new@example.test");
    assert_eq!(account::saved_account(&a.place().data_dir).unwrap().unwrap().1, "new@example.test");
    // The other device keeps its session and learns the address.
    let i = late.acct.info().await.unwrap();
    late.acct.remember_email(&i.email).unwrap();
    assert_eq!(account::saved_account(&late.place().data_dir).unwrap().unwrap().1, "new@example.test");

    let c = code(&srv, "new@example.test").await;
    let (_d, p) = place();
    let again = account::sign_in(&srv.base, "new@example.test", &c, Unlock::Password(a.password.as_bytes()), &p, "x").await.unwrap();
    assert_eq!(again.account, a.account);
    // The old address is anybody's again.
    let fresh = Client::signup(&srv, "old@example.test", "n").await;
    assert_ne!(fresh.account, a.account);
}

/// While it was asked for, somebody else made an account with the address.
#[tokio::test(flavor = "multi_thread")]
async fn an_address_taken_meanwhile_is_refused() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "a@example.test", "a").await;
    a.acct.change_email_start("b@example.test").await.unwrap();
    let c = folio_sync::dev::last_code(&srv.base, "b@example.test").await.unwrap();
    let _b = Client::signup(&srv, "b@example.test", "b").await;
    assert_eq!(why(&a.acct.change_email_finish("b@example.test", &c).await.unwrap_err()), Some(&AccountError::AddressTaken));
    assert_eq!(a.acct.info().await.unwrap().email, "a@example.test");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_is_deleted_and_kept_by_its_owner() {
    let mut srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "a@example.test", "a").await;
    let b = Client::another_device(&srv, &a, "b").await;
    a.create_local();
    let nb = a.publish().await;
    srv.restart();

    assert_eq!(why(&a.acct.delete().await.unwrap_err()), Some(&AccountError::ConfirmPassword), "not with a session alone");
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    let at = a.acct.delete().await.unwrap();
    let days = (at - now_ms()) as f64 / 86_400_000.0;
    assert!((29.9..30.1).contains(&days), "{days}");
    assert_eq!(notices(&srv, "a@example.test", 1).await, ["deleting"]);
    for s in [&a, &b] {
        assert_eq!(http_status(&s.acct.info().await.unwrap_err()), Some(401), "every session ended");
    }

    // A session with only the code gets nowhere near it.
    let (_d, p) = place();
    let c = code(&srv, "a@example.test").await;
    let s = account::sign_in_code(&srv.base, "a@example.test", &c, &p, "x").await.unwrap();
    assert_eq!(refused(&s.keep().await.unwrap_err()), Some(&Reject::Unproven));
    assert!(matches!(why(&s.unlock(Unlock::Password(new_password("no").as_bytes())).await.unwrap_err()), Some(AccountError::WrongPassword { .. })));
    // With the password it learns when, and can do nothing else.
    let e = s.unlock(Unlock::Password(a.password.as_bytes())).await.unwrap_err();
    assert_eq!(why(&e), Some(&AccountError::Deleting { at_ms: at }), "{e:#}");
    s.keep().await.unwrap();
    let back = s.unlock(Unlock::Password(a.password.as_bytes())).await.unwrap();
    assert_eq!(back.notebooks().await.unwrap().iter().map(|n| n.id).collect::<Vec<_>>(), [nb], "nothing was lost");
    s.keep().await.unwrap();

    // Again, and this time it goes.
    back.confirm_password(a.password.as_bytes()).await.unwrap();
    back.delete().await.unwrap();
    db(&srv).execute("UPDATE accounts SET delete_after = 1 WHERE id = ?1", [a.account.to_string()]).unwrap();
    srv.restart();
    for _ in 0..200 {
        if db(&srv).query_row("SELECT deleted_at IS NOT NULL FROM accounts WHERE id = ?1", [a.account.to_string()], |r| r.get(0)).unwrap() {
            let n = Client::signup(&srv, "a@example.test", "n").await;
            assert_ne!(n.account, a.account);
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the account was not deleted");
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

/// What an administrator deletes or suspends is not its owner's to keep.
#[tokio::test(flavor = "multi_thread")]
async fn an_administrators_deletion_stays() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "a@example.test", "a").await;
    let set = |sql: &str| assert_eq!(db(&srv).execute(&format!("UPDATE accounts SET {sql} WHERE id = ?1"), [a.account.to_string()]).unwrap(), 1);
    for sql in ["delete_after = 9999999999999", "delete_after = NULL, suspended_at = 5", "delete_after = 9999999999999, delete_own = 1"] {
        set(sql);
        assert!(matches!(refused(&a.acct.info().await.unwrap_err()), Some(Reject::Suspended)), "{sql}");
        assert!(matches!(refused(&a.acct.delete().await.unwrap_err()), Some(Reject::Suspended)), "{sql}");
        let c = code(&srv, "a@example.test").await;
        let (_d, p) = place();
        assert!(matches!(refused(&account::sign_in_code(&srv.base, "a@example.test", &c, &p, "x").await.unwrap_err()), Some(Reject::Suspended)), "{sql}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_others_use_is_handed_over_before_deleting() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "a@example.test", "a").await;
    let b = Client::signup(&srv, "b@example.test", "b").await;
    a.create_local();
    let nb = a.publish().await;
    a.add_member(nb, &b, Role::Editor).await;
    assert_eq!(why(&a.acct.delete().await.unwrap_err()), Some(&AccountError::SharesNotebooks));
    assert_eq!(a.acct.shared_notebooks().await.unwrap(), [nb]);
    assert!(b.acct.shared_notebooks().await.unwrap().is_empty(), "it is not theirs");
    a.acct.transfer_ownership(nb, a.store.as_ref(), b.account).await.unwrap();
    assert!(a.acct.shared_notebooks().await.unwrap().is_empty());
    a.acct.delete().await.unwrap();
}

/// A passkey says the account is going too, and opens it once it is kept, without being asked for again.
#[tokio::test(flavor = "multi_thread")]
async fn a_passkey_keeps_an_account_being_deleted() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "pk@example.test", "a").await;
    let soft = Soft::new(Prf::OnUse);
    a.acct.add_passkey(&soft.provider(), 0, "Key").await.unwrap();
    let at = a.acct.delete().await.unwrap();
    let (_d, p) = place();
    let SignIn::Deleting(l) = account::sign_in_with_passkey(&srv.base, &soft.provider(), 0, &p, "b").await.unwrap() else { panic!("it is going") };
    assert_eq!(l.at_ms, at);
    let SignIn::Open(back) = l.keep().await.unwrap() else { panic!("the passkey opens the keys") };
    assert_eq!(back.account, a.account);
    assert_eq!(notices(&srv, "pk@example.test", 3).await, ["new_passkey", "deleting", "new_device"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn notices_come_once_and_in_the_accounts_language() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "a@example.test", "a").await;
    assert!(kinds(&srv, "a@example.test").await.is_empty(), "the first device is no news");
    let b = Client::another_device(&srv, &a, "Portátil\nLínea").await;
    assert_eq!(notices(&srv, "a@example.test", 1).await, ["new_device"]);
    let (_, text) = folio_sync::dev::mails(&srv.base, "a@example.test").await.unwrap().into_iter().find(|m| m.0 == "new_device").unwrap();
    // Folio's tests speak Spanish.
    assert!(text.starts_with("Un equipo nuevo") && !text.contains("If it was not you") && text.contains("PortátilLínea"), "{text}");

    // The same device again is no news; one removed that comes back is.
    let (srv2, pw) = (&srv, a.password.as_bytes());
    let again = |place| async move {
        let c = code(srv2, "a@example.test").await;
        account::sign_in(&srv2.base, "a@example.test", &c, Unlock::Password(pw), &place, "b").await.unwrap()
    };
    let _b: Account = again(b.place()).await;
    a.acct.remove_device(b.device.id()).await.unwrap();
    let _b: Account = again(b.place()).await;
    a.acct.reset_password(new_password("other").as_bytes()).await.unwrap();
    assert_eq!(notices(&srv, "a@example.test", 3).await, ["new_device", "new_device", "new_password"]);

    // Another language, from the next request on.
    db(&srv).execute("UPDATE accounts SET lang = 'en'", []).unwrap();
    assert_eq!(db(&srv).query_row("SELECT lang FROM accounts", [], |r| r.get::<_, String>(0)).unwrap(), "en");
    a.acct.info().await.unwrap();
    assert_eq!(db(&srv).query_row("SELECT lang FROM accounts", [], |r| r.get::<_, String>(0)).unwrap(), "es");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_export_says_what_the_server_knows_and_nothing_secret() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "a@example.test", "Mi PC").await;
    let b = Client::signup(&srv, "b@example.test", "b").await;
    a.create_local();
    let nb: Uuid = a.publish().await;
    a.add_member(nb, &b, Role::Editor).await;
    let raw = a.acct.export().await.unwrap();
    let v: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(v["account"]["email"], "a@example.test");
    assert_eq!(v["account"]["language"], "es");
    assert_eq!(v["devices"][0]["name"], "Mi PC");
    assert_eq!((v["notebooks"][0]["id"].as_str().unwrap(), v["notebooks"][0]["owner"].as_bool(), v["notebooks"][0]["other_members"].as_i64()), (nb.to_string().as_str(), Some(true), Some(1)));
    let text = String::from_utf8(raw).unwrap();
    assert!(!text.contains("b@example.test") && !text.contains(&a.session), "others' addresses and secrets stay out");
}
