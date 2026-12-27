//! A device taken out of the account: the account key and the identity change (docs/FOLIO_CLOUD_CRIPTO.md «Clave nueva
//! al quitar un equipo»). Whoever kept that device, with everything the server has too, reads nothing written later, and
//! the person's other devices go on with nothing asked.

mod common;
mod soft;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::*;
use folio_cloud::plans::{Plan, Text};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::account::{self as acct, AccountKey, CredId, DeviceList, Identity, IdentityPublic, Purpose, SlotKind};
use folio_cloud_proto::api::{KeyBox, MemberKeys, RotateAccount, Slot};
use folio_cloud_proto::opaque;
use folio_cloud_proto::renew::{self, Lines, Succession};
use folio_cloud_proto::roster::{self, Recipient, Roster};
use folio_cloud_proto::settings::{Doc, Item, Said};
use folio_cloud_proto::wire::{self, Role};
use folio_sync::account::{self, SignIn, Unlock};
use folio_sync::secrets;
use folio_sync::{Access, Account, AccountError, Place, TeamRole, Transport as _};
use rusqlite::OptionalExtension as _;
use soft::{Prf, Soft};

const T: std::time::Duration = std::time::Duration::from_secs(20);

fn doc(v: &str) -> Doc {
    Doc { items: [("app.accent".to_string(), Item { now: Said { v: v.into(), at_ms: 1, device: Default::default(), name: String::new() }, other: None })].into() }
}

fn has_block(c: &Client, page: &str, id: &str) -> bool {
    c.read(|s| s.load_blocks(page).unwrap().iter().any(|b| b.id == id))
}

fn write(c: &Client, page: &str, id: &str) {
    c.edit(|s| s.insert_block(page, None, None, &block(id, "paragraph", id)).unwrap());
}

/// The account key as a folder keeps it: what who has the device has.
fn key_in(p: &Place, account: Uuid) -> AccountKey {
    let b = p.secrets.get(&secrets::account_key(account)).unwrap().unwrap();
    AccountKey::from_bytes(b.as_slice().try_into().unwrap())
}

/// What the server's database has of an account.
struct Row {
    identity: IdentityPublic,
    sealed: Vec<u8>,
    former: Option<Vec<u8>>,
}

fn row(srv: &Server, account: Uuid) -> Row {
    let db = srv.db();
    let q = "SELECT identity_x25519, identity_ed25519, sealed_identity, former_keys FROM accounts WHERE id = ?1";
    db.conn()
        .query_row(q, [account.to_string()], |r| {
            Ok(Row { identity: IdentityPublic { x25519: r.get::<_, Vec<u8>>(0)?.try_into().unwrap(), ed25519: r.get::<_, Vec<u8>>(1)?.try_into().unwrap() }, sealed: r.get(2)?, former: r.get(3)? })
        })
        .unwrap()
}

fn slot(srv: &Server, account: Uuid, kind: &str) -> Option<Vec<u8>> {
    srv.db().conn().query_row("SELECT wrapped FROM account_slots WHERE account_id = ?1 AND kind = ?2", [&account.to_string(), kind], |r| r.get(0)).optional().unwrap()
}

/// Give `who` a plan that pays for a team.
fn pays(srv: &Server, who: &Client) {
    let t = |t: &str| Text { es: t.into(), en: t.into() };
    let db = srv.db();
    db.set_draft("team", Some(&Plan { name: t("Team"), space: Some(1 << 30), history_days: 30, team: true, ..Default::default() })).unwrap();
    db.publish_plans().unwrap();
    db.set_grant(who.account, Some(("team", None))).unwrap();
}

/// With the device's folder, start its engine as Folio does.
async fn runs(c: &mut Client) {
    let mut cfg = c.acct.engine_config();
    let fast = fast_cfg(c.account, &c.session);
    (cfg.batch_delay, cfg.tick, cfg.backoff_min, cfg.backoff_max, cfg.maintenance_every, cfg.retry_refused) = (fast.batch_delay, fast.tick, fast.backoff_min, fast.backoff_max, fast.maintenance_every, fast.retry_refused);
    let e = c.acct.start_engine(cfg);
    c.acct.attach(&e, c.store(), None).await.unwrap();
    c.engine = Some(e);
}

async fn stop(c: &mut Client) {
    if let Some(e) = c.engine.take() {
        e.stop().await;
    }
}

async fn takes_out(a: &Client, b: &Client) {
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    a.acct.remove_device(b.device.id()).await.unwrap();
}

fn epoch(srv: &Server, nb: Uuid) -> u32 {
    srv.db().notebook(nb).unwrap().unwrap().epoch
}

/// Whether an identity from before opens `account`'s envelope of `epoch`.
fn opens(srv: &Server, nb: Uuid, account: Uuid, epoch: u32, with: &Identity) -> bool {
    let db = srv.db();
    let (r, ..) = db.roster(nb).unwrap().unwrap();
    let (_, r) = Roster::peek(&r).unwrap();
    let sealed: Vec<u8> = db
        .conn()
        .query_row("SELECT sealed FROM notebook_key_envelopes WHERE notebook_id = ?1 AND account_id = ?2 AND epoch = ?3", (nb.to_string(), account.to_string(), epoch), |r| r.get(0))
        .unwrap();
    roster::open_envelope(&sealed, &with.x25519, nb, epoch, account, Recipient::Identity, &r.epoch_info(epoch).unwrap().key_check).is_ok()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stolen_computer_with_the_servers_copy_reads_nothing_new() {
    let srv = Server::start(&[]);
    let (dir, p) = place();
    let (email, pw) = ("ana@example.test", new_password("a"));
    let c0 = code(&srv, email).await;
    let (acct_a, rk) = account::create_account(&srv.base, email, &c0, pw.as_bytes(), true, &p, "a").await.unwrap();
    let rk = rk.unwrap();
    let mut a = Client::signup(&srv, "x@example.test", "a").await;
    (a.email, a.password, a.t, a.device, a.account, a.session, a.dir, a.acct) = (email.into(), pw.clone(), acct_a.transport(), acct_a.device.clone(), acct_a.account, acct_a.session.clone(), dir, acct_a);
    a.create_local();
    let page = a.edit(|s| s.create_page(None, "Casa").unwrap().id);
    let chat = a.edit(|s| s.quill_create_conversation("one", "chat", None, &Default::default()).unwrap().id);
    let nb = a.publish().await;
    a.acct.name_notebook(nb, "Before").await.unwrap();
    a.acct.put_settings(0, &doc("\"blue\"")).await.unwrap();
    runs(&mut a).await;
    let mut b = Client::another_device(&srv, &a, "b").await;
    let mut c = Client::another_device(&srv, &a, "c").await;
    for x in [&mut b, &mut c] {
        x.join(nb).await;
        runs(x).await;
    }
    write(&a, &page, "one");
    converge(&[&a, &b, &c], nb, T).await;
    assert!(c.read(|s| s.quill_messages(&chat).is_ok()));
    // The thief copies the folder, and it has the key and the identity.
    let stolen = key_in(&b.place(), a.account);
    let before = row(&srv, a.account);
    let thief = Identity::open(&stolen, a.account, &before.sealed, &before.identity).unwrap();
    assert!(opens(&srv, nb, a.account, 1, &thief));
    let made = a.acct.info().await.unwrap().recovery_ms;

    takes_out(&a, &b).await;
    let now = row(&srv, a.account);
    assert_ne!(now.identity, before.identity);
    assert_eq!(epoch(&srv, nb), 2);
    // C follows by itself.
    write(&a, &page, "two");
    converge(&[&a, &c], nb, T).await;
    assert!(has_block(&c, &page, "two"));
    assert_eq!(c.acct.identity_public(), now.identity);
    assert_eq!(key_in(&c.place(), a.account).bytes(), key_in(&a.place(), a.account).bytes());
    write(&c, &page, "three");
    let second = c.edit(|s| s.quill_create_conversation("two", "chat", None, &Default::default()).unwrap().id);
    converge(&[&a, &c], nb, T).await;
    wait_until(T, "a conversation sealed with the new key", || a.read(|s| s.quill_list_conversations(None, 50).unwrap().iter().any(|c| c.id == second))).await;
    let (rev, d) = c.acct.settings().await.unwrap().unwrap();
    assert_eq!(d, doc("\"blue\""));
    c.acct.put_settings(rev, &doc("\"red\"")).await.unwrap().unwrap();
    assert_eq!(a.acct.settings().await.unwrap().unwrap().1, doc("\"red\""));
    assert_eq!(c.acct.notebooks().await.unwrap()[0].name.as_deref(), Some("Before"));
    a.acct.name_notebook(nb, "After").await.unwrap();

    // What was stolen, against everything the server keeps.
    assert_ne!(stolen.bytes(), key_in(&a.place(), a.account).bytes());
    assert!(Identity::open(&stolen, a.account, &now.sealed, &now.identity).is_err());
    assert!(renew::open_former(&stolen, a.account, &now.former.unwrap()).is_err());
    assert!(!opens(&srv, nb, a.account, 2, &thief) && opens(&srv, nb, a.account, 1, &thief));
    let sealed: Vec<u8> = srv.db().conn().query_row("SELECT sealed FROM account_settings WHERE account_id = ?1", [a.account.to_string()], |r| r.get(0)).unwrap();
    assert!(Doc::open(&stolen, a.account, &sealed).is_err());
    let name: Vec<u8> = srv.db().conn().query_row("SELECT sealed FROM notebook_names WHERE account_id = ?1", [a.account.to_string()], |r| r.get(0)).unwrap();
    assert!(folio_cloud_proto::names::open(&stolen, a.account, nb, &name).is_err());
    let boxes: Vec<String> = srv.db().conn().prepare("SELECT device_id FROM key_boxes").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert!(!boxes.contains(&b.device.id().to_string()) && boxes.len() == 2);

    // The password and the recovery key are the same, and what each opens reads all of it, old and new.
    assert_eq!(a.acct.info().await.unwrap().recovery_ms, made);
    for unlock in [Unlock::Password(pw.as_bytes()), Unlock::Recovery(&rk)] {
        let (_d, p) = place();
        let co = code(&srv, email).await;
        let d = account::sign_in(&srv.base, email, &co, unlock, &p, "d").await.unwrap();
        assert_eq!(d.identity_public(), now.identity);
        assert_eq!(d.settings().await.unwrap().unwrap().1, doc("\"red\""));
        let s = d.join(nb, None, &p.data_dir.join("n.db"), Default::default()).await.unwrap();
        let s = s.lock().unwrap();
        let ids: Vec<String> = s.load_blocks(&page).unwrap().into_iter().map(|b| b.id).collect();
        assert!(["one", "two", "three"].iter().all(|i| ids.iter().any(|b| b == i)), "{ids:?}");
        assert_eq!(s.quill_list_conversations(None, 50).unwrap().len(), 2);
    }

    // And again: the keys of two times ago still open what is from then.
    let e = Client::another_device(&srv, &a, "e").await;
    takes_out(&c, &e).await;
    write(&c, &page, "four");
    converge(&[&a, &c], nb, T).await;
    for x in [&mut a, &mut c] {
        stop(x).await;
        // With no server at hand, from what the folder keeps.
        let again = Account::resume_local(&x.place()).await.unwrap().unwrap();
        assert_eq!(again.identity_public(), row(&srv, x.account).identity);
        assert_eq!(again.settings().await.unwrap().unwrap().1, doc("\"red\""));
    }
}

/// The answer to the change is lost, or Folio closes before it keeps the keys: its own are waiting for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_folder_with_the_keys_from_before_finds_the_new_ones() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "ana@example.test", "a").await;
    let b = Client::another_device(&srv, &a, "b").await;
    let twin = Account::resume_local(&a.place()).await.unwrap().unwrap();
    let old = key_in(&a.place(), a.account);
    let file = a.dir.path().join("cloud").join("account.json");
    let saved = std::fs::read(&file).unwrap();
    takes_out(&a, &b).await;
    let new = a.acct.identity_public();
    // One that was open.
    assert_ne!(twin.identity_public(), new);
    twin.settle_teams().await.unwrap();
    assert_eq!(twin.identity_public(), new);
    // The keychain with the new key and the file from before: it asks the server, and is whole again.
    std::fs::write(&file, &saved).unwrap();
    assert_eq!(Account::resume_local(&a.place()).await.unwrap().unwrap().identity_public(), new);
    // Both from before.
    std::fs::write(&file, &saved).unwrap();
    a.place().secrets.put(&secrets::account_key(a.account), old.bytes()).unwrap();
    let again = Account::resume(&a.place(), &srv.base).await.unwrap().unwrap();
    assert_eq!(again.identity_public(), new);
    assert_ne!(key_in(&a.place(), a.account).bytes(), old.bytes());

    // The server cannot put another identity in: it has to come from the one that was.
    let other = Identity::generate();
    let line: Vec<u8> = srv.db().conn().query_row("SELECT signed FROM identity_line", [], |r| r.get(0)).unwrap();
    srv.db().conn().execute("DELETE FROM identity_line", []).unwrap();
    std::fs::write(&file, &saved).unwrap();
    assert!(Account::resume(&a.place(), &srv.base).await.is_err());
    let ak = AccountKey::generate();
    let q = "UPDATE accounts SET identity_x25519 = ?1, identity_ed25519 = ?2, sealed_identity = ?3";
    srv.db().conn().execute(q, (other.public().x25519.to_vec(), other.public().ed25519.to_vec(), other.seal(&ak, a.account))).unwrap();
    srv.db().conn().execute("INSERT INTO identity_line VALUES (?1, 1, 1, ?2, x'00', x'00')", (a.account.to_string(), line)).unwrap();
    assert!(Account::resume(&a.place(), &srv.base).await.is_err());
}

/// Cut short before the change: it is finished later, with nothing asked again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cut_short_it_is_finished_later() {
    let mut srv = Server::start(&[]);
    let off = Arc::new(AtomicUsize::new(0));
    let off2 = off.clone();
    let base = failing(&srv, Arc::new(move |_, p| p == "/account/rotate" && off2.load(Ordering::Relaxed) == 0)).await;
    let (_dir, p) = place();
    let (email, pw) = ("cut@example.test", new_password("a"));
    let c = code(&srv, email).await;
    let (a, _) = account::create_account(&base, email, &c, pw.as_bytes(), false, &p, "a").await.unwrap();
    let (_d2, p2) = place();
    let c = code(&srv, email).await;
    let b = account::sign_in(&srv.base, email, &c, Unlock::Password(pw.as_bytes()), &p2, "b").await.unwrap();
    let first = row(&srv, a.account).identity;
    drop(a);
    // That Folio is closed, and what it does in the background ends with it: on a runtime of its own. If it went on, it
    // could finish the removal itself, and the one opened afterwards would still have the keys from before.
    let (p1, gone) = (p.clone(), b.device.id());
    tokio::task::spawn_blocking(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async { Account::resume_local(&p1).await.unwrap().unwrap().remove_device(gone).await.unwrap_err() });
        rt.shutdown_timeout(std::time::Duration::from_secs(5));
    })
    .await
    .unwrap();
    assert_eq!(row(&srv, b.account).identity, first);
    srv.restart();
    off.store(1, Ordering::Relaxed);
    let a = Account::resume_local(&p).await.unwrap().unwrap();
    let _engine = a.start_engine(a.engine_config());
    wait_until(T, "it is finished", || !a.removals_pending()).await;
    assert_ne!(row(&srv, a.account).identity, first);
    assert_eq!(a.identity_public(), row(&srv, a.account).identity);
}

/// An account from before: its password opens a slot that cannot be renewed until it is given again; its recovery key,
/// if it is not used meanwhile, ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_account_from_before_asks_for_the_password_once() {
    let mut srv = Server::start(&[]);
    // The first try of each is refused, as an older server does with slots it does not know.
    let n = Arc::new(AtomicUsize::new(0));
    let base = refusing(&srv, Arc::new(move |_, p| p == "/account/setup" && n.fetch_add(1, Ordering::Relaxed) == 0), 400).await;
    let (dir, p) = place();
    let (email, pw) = ("old@example.test", new_password("a"));
    let c = code(&srv, email).await;
    let (a, rk) = account::create_account(&base, email, &c, pw.as_bytes(), true, &p, "a").await.unwrap();
    let rk = rk.unwrap();
    assert!(["opaque", "recovery"].iter().all(|k| slot(&srv, a.account, k).unwrap().len() == renew::PLAIN_SLOT_LEN));
    let (_d2, p2) = place();
    let c = code(&srv, email).await;
    let b = account::sign_in_code(&srv.base, email, &c, &p2, "b").await.unwrap();
    // (By the recovery key, that slot is one of the new ones.)
    let b = b.unlock(Unlock::Recovery(&rk)).await.unwrap();
    assert_eq!(slot(&srv, a.account, "recovery").unwrap().len(), renew::SLOT_LEN);
    assert_eq!(folio_sync::dev::mails(&srv.base, email).await.unwrap().iter().filter(|m| m.0 == "new_recovery_key").count(), 0);
    let ak = key_in(&p, a.account);
    let plain = acct::seal_recovery_slot(&rk, Purpose::AccountKey, &opaque::owner_account(a.account), ak.bytes());
    srv.db().conn().execute("UPDATE account_slots SET wrapped = ?1 WHERE kind = 'recovery'", [plain]).unwrap();

    // Even if it was proved a moment ago: the device stays until it can be done whole.
    let e = a.remove_device(b.device.id()).await.unwrap_err();
    assert_eq!(e.downcast_ref(), Some(&AccountError::ConfirmPassword));
    assert_eq!(a.devices().await.unwrap().len(), 2);
    srv.restart();
    a.confirm_password(pw.as_bytes()).await.unwrap();
    assert_eq!(slot(&srv, a.account, "opaque").unwrap().len(), renew::SLOT_LEN);
    a.remove_device(b.device.id()).await.unwrap();
    assert_eq!((slot(&srv, a.account, "recovery"), a.info().await.unwrap().recovery_ms), (None, None));
    let new = a.new_recovery_key().await.unwrap();
    for (k, good) in [(&rk, false), (&new, true)] {
        let (_d, p) = place();
        let c = code(&srv, email).await;
        assert_eq!(account::sign_in(&srv.base, email, &c, Unlock::Recovery(k), &p, "d").await.is_ok(), good);
    }
    drop(dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_passkeys_go_on_opening() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "pk@example.test", "a").await;
    let soft = Soft::new(Prf::OnUse);
    assert!(a.acct.add_passkey(&soft.provider(), 0, "PC").await.unwrap().1);
    let b = Client::another_device(&srv, &a, "b").await;
    takes_out(&a, &b).await;
    let (_d, p) = place();
    let SignIn::Open(c) = account::sign_in_with_passkey(&srv.base, &soft.provider(), 0, &p, "c").await.unwrap() else { panic!("it does not open") };
    assert_eq!(c.identity_public(), a.acct.identity_public());
    // A new password goes over the new key.
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    let new = new_password("new");
    a.acct.reset_password(new.as_bytes()).await.unwrap();
    let (_d, p) = place();
    let co = code(&srv, &a.email).await;
    let d = account::sign_in(&srv.base, &a.email, &co, Unlock::Password(new.as_bytes()), &p, "d").await.unwrap();
    assert_eq!(d.identity_public(), a.acct.identity_public());
    assert!(matches!(srv.db().account_slots(a.account).unwrap().iter().filter(|s| matches!(s.kind, SlotKind::Prf(_))).count(), 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shared_notebook_goes_on_and_leaves_the_stolen_one_out() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "ana@example.test", "a").await;
    let mut b = Client::signup(&srv, "bea@example.test", "b").await;
    a.create_local();
    let page = a.edit(|s| s.create_page(None, "Casa").unwrap().id);
    let nb = a.publish().await;
    a.add_member(nb, &b, Role::Editor).await;
    b.join(nb).await;
    for x in [&mut a, &mut b] {
        runs(x).await;
    }
    let mut b2 = Client::another_device(&srv, &b, "b2").await;
    b2.join(nb).await;
    runs(&mut b2).await;
    let lost = Client::another_device(&srv, &b, "lost").await;
    // An invitation the stolen device could know of is taken back.
    let a_lost = Client::another_device(&srv, &a, "a lost").await;
    let link = a.acct.invite(nb, "Casa", None, Role::Editor).await.unwrap();
    write(&a, &page, "one");
    converge(&[&a, &b, &b2], nb, T).await;

    // The member's: its notebook is somebody else's, who gives it new keys on hearing of it.
    let r = row(&srv, b.account);
    let thief = Identity::open(&key_in(&lost.place(), b.account), b.account, &r.sealed, &r.identity).unwrap();
    takes_out(&b, &lost).await;
    assert_eq!(epoch(&srv, nb), 1);
    write(&b, &page, "two");
    converge(&[&a, &b, &b2], nb, T).await;
    a.acct.settle_sharing(nb, a.store.as_ref()).await.unwrap();
    assert_eq!(epoch(&srv, nb), 2);
    assert!(!opens(&srv, nb, b.account, 2, &thief));
    a.acct.settle_sharing(nb, a.store.as_ref()).await.unwrap();
    assert_eq!(epoch(&srv, nb), 2, "once");
    write(&a, &page, "three");
    converge(&[&a, &b, &b2], nb, T).await;
    assert!(a.acct.sharing(nb, None).await.unwrap().people.iter().any(|p| p.account == b.account && p.fingerprint == b.acct.fingerprint()));

    // The owner's: the member's Folio knew it by the identity before.
    assert!(b.acct.invitation_of(&link).await.is_ok());
    takes_out(&a, &a_lost).await;
    assert_eq!(b.acct.invitation_of(&link).await.unwrap_err().downcast_ref(), Some(&AccountError::InvitationGone));
    assert_eq!(epoch(&srv, nb), 3);
    write(&b2, &page, "four");
    converge(&[&a, &b, &b2], nb, T).await;
    // Handed over by one with new keys to another.
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    a.acct.transfer_ownership(nb, a.store.as_ref(), b.account).await.unwrap();
    write(&a, &page, "five");
    converge(&[&a, &b, &b2], nb, T).await;
    assert_eq!(b.acct.rotate_epoch(nb, b.store.as_ref(), &[]).await.unwrap(), 4);
    // Who comes later reads all of it.
    let mut c = Client::another_device(&srv, &a, "c").await;
    c.join(nb).await;
    assert!(["one", "two", "three", "four", "five"].iter().all(|i| has_block(&c, &page, i)));
    for x in [&mut a, &mut b, &mut b2] {
        stop(x).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_team_changes_its_keys_too() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "ana@example.test", "a").await;
    let b = Client::signup(&srv, "bea@example.test", "b").await;
    let mut c = Client::signup(&srv, "carlos@example.test", "c").await;
    pays(&srv, &a);
    let team = a.acct.create_team("Casa", "🏠").await.unwrap();
    for (who, role) in [(&b, TeamRole::Admin), (&c, TeamRole::Editor)] {
        a.acct.invite_to_team(team, Some(&who.email), role).await.unwrap();
        who.acct.accept_team(&who.acct.team_invitations().await.unwrap()[0]).await.unwrap();
        a.acct.settle_teams().await.unwrap();
    }
    a.create_local();
    let page = a.edit(|s| s.create_page(None, "Obra").unwrap().id);
    let nb = a.publish().await;
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    a.acct.move_to_team(nb, a.store.as_ref(), team, "Obra", Access::Team, &[]).await.unwrap();
    c.join(nb).await;
    for x in [&mut a, &mut c] {
        runs(x).await;
    }
    write(&a, &page, "one");
    converge(&[&a, &c], nb, T).await;
    let doc = || folio_cloud_proto::team::TeamDoc::peek(&srv.db().conn().query_row("SELECT doc FROM teams", [], |r| r.get::<_, Vec<u8>>(0)).unwrap()).unwrap().1;

    // Somebody who edits: the team's key changes and its identity does not.
    let was = doc();
    let lost = Client::another_device(&srv, &c, "lost").await;
    let e0 = epoch(&srv, nb);
    takes_out(&c, &lost).await;
    assert!(b.acct.settle_teams().await.unwrap(), "any admin's Folio");
    let now = doc();
    assert_eq!(now.owner, was.owner);
    assert_eq!(now.member(&c.account).unwrap().identity, c.acct.identity_public());
    assert_eq!(epoch(&srv, nb), e0 + 1);
    assert!(!a.acct.settle_teams().await.unwrap(), "nothing left");
    write(&c, &page, "two");
    converge(&[&a, &c], nb, T).await;

    // An admin: the stolen device could sign for the team, so it is another one.
    let lost = Client::another_device(&srv, &b, "lost").await;
    let old = key_in(&lost.place(), b.account);
    let r = row(&srv, b.account);
    let thief = Identity::open(&old, b.account, &r.sealed, &r.identity).unwrap();
    takes_out(&b, &lost).await;
    b.acct.settle_teams().await.unwrap();
    let last = doc();
    assert_ne!(last.owner, now.owner);
    assert!(last.open(&b.account, &thief.x25519).is_err() && now.open(&b.account, &thief.x25519).is_ok());
    assert_eq!(srv.db().owner_of(nb).unwrap(), Some(last.owner));
    write(&a, &page, "three");
    converge(&[&a, &c], nb, T).await;
    for x in [&a, &b, &c] {
        let t = x.acct.teams().await.unwrap();
        assert_eq!((t[0].name.as_str(), t[0].notebooks[0].name.as_deref()), ("Casa", Some("Obra")));
    }
    for x in [&mut a, &mut c] {
        stop(x).await;
    }
}

/// The server says what it keeps of others as it is asked: the chain is public, the rest is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn others_see_the_chain_and_nothing_else() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "ana@example.test", "a").await;
    let b = Client::signup(&srv, "bea@example.test", "b").await;
    a.create_local();
    let nb = a.publish().await;
    a.add_member(nb, &b, Role::Reader).await;
    let first = a.acct.identity_public();
    let lost = Client::another_device(&srv, &a, "lost").await;
    takes_out(&a, &lost).await;
    let lines = Lines::open(&b.t.roster(nb).await.unwrap().lines).unwrap();
    assert_eq!(lines.now(&a.account, &first), a.acct.identity_public());
    let mk: MemberKeys = b.t.member_keys(nb).await.unwrap();
    assert!(mk.envelopes.iter().all(|e| e.epoch <= 2));
}

/// `POST /account/rotate` made by hand: its status.
async fn post(srv: &Server, session: &str, req: &RotateAccount) -> u16 {
    let (url, auth, body) = (format!("{}/account/rotate", srv.base), format!("Bearer {session}"), wire::encode(req));
    tokio::task::spawn_blocking(move || {
        let agent = ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build().new_agent();
        agent.post(&url).header("Authorization", &auth).send(&body[..]).unwrap().status().as_u16()
    })
    .await
    .unwrap()
}

/// Who has a computer of the account, still in it, cannot leave the others out with it; and nothing comes in this way.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_the_server_does_not_take() {
    let mut srv = Server::start(&[]);
    let a = Client::signup(&srv, "ana@example.test", "a").await;
    let b = Client::another_device(&srv, &a, "b").await;
    let bare = bare_session(&srv, &a.email, &b.device).await;
    srv.restart(); // the password was given a while ago

    let ak = key_in(&a.place(), a.account);
    let r = row(&srv, a.account);
    let old = Identity::open(&ak, a.account, &r.sealed, &r.identity).unwrap();
    let list: Vec<u8> = srv.db().conn().query_row("SELECT device_list FROM accounts WHERE id = ?1", [a.account.to_string()], |r| r.get(0)).unwrap();
    let list = DeviceList::verify(&list, a.account, &r.identity.ed25519).unwrap();
    let owner = opaque::owner_account(a.account);
    let make = |list: &DeviceList| {
        let (next, new) = (AccountKey::generate(), Identity::generate());
        let slots = srv.db().account_slots(a.account).unwrap().into_iter().map(|s| Slot { wrapped: renew::renew(&s.wrapped, &s.kind, &owner, &ak, &next).unwrap(), kind: s.kind }).collect();
        RotateAccount {
            succession: Succession::sign(a.account, &old, &new, 1),
            identity: new.public(),
            sealed_identity: new.seal(&next, a.account),
            former: renew::seal_former(&next, a.account, &[(AccountKey::from_bytes(ak.bytes()), old.again())]),
            slots,
            boxes: Vec::new(),
            device_list: list.sign(&new.ed25519),
        }
    };
    let without_b = list.without_device(&b.device.id(), 0, 2);
    let good = make(&without_b);
    // A session of the code alone, one that has to give the password again, and none.
    assert_eq!(post(&srv, &bare, &good).await, 403);
    assert_eq!(post(&srv, &a.session, &good).await, 403);
    assert_eq!(post(&srv, "nothing", &good).await, 401);
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();

    let with = |f: &dyn Fn(&mut RotateAccount)| {
        let mut r = good.clone();
        f(&mut r);
        r
    };
    let stranger = Identity::generate();
    let more = |id, key| make(&without_b.with_device(id, key, None, 3));
    let bad = [
        ("signed by another identity", 400, with(&|r| r.succession = Succession::sign(a.account, &stranger, &old, 1))),
        ("from another identity", 409, {
            let mut r = make(&without_b);
            let to = Identity::generate();
            r.succession = Succession::sign(a.account, &stranger, &to, 1);
            r.identity = to.public();
            r.device_list = without_b.sign(&to.ed25519);
            r
        }),
        ("no password slot", 400, with(&|r| r.slots.clear())),
        ("a passkey it did not have", 400, with(&|r| r.slots.push(Slot { kind: SlotKind::Prf(CredId::from_bytes(b"another passkey 1").unwrap()), wrapped: r.slots[0].wrapped.clone() }))),
        ("a slot of an older Folio", 400, with(&|r| r.slots[0].wrapped.truncate(renew::PLAIN_SLOT_LEN))),
        ("a list signed by another", 400, with(&|r| r.device_list = without_b.sign(&stranger.ed25519))),
        ("a device nobody let in", 400, more(Uuid::new_v4(), [7; 32])),
        ("without the one that asks", 400, make(&without_b.without_device(&a.device.id(), 0, 3))),
        ("a box for who goes", 400, with(&|r| r.boxes.push(KeyBox { device: b.device.id(), sealed: vec![0; renew::BOX_LEN] }))),
        ("no list of before", 409, make(&list)),
    ];
    for (what, status, req) in bad {
        // (The old list again has the version the server already has.)
        assert_eq!(post(&srv, &a.session, &req).await, status, "{what}");
        assert_eq!(row(&srv, a.account).identity, r.identity, "{what}");
    }
    assert_eq!(post(&srv, &a.session, &good).await, 200);
    assert_eq!(row(&srv, a.account).identity, good.identity);
    assert_eq!(post(&srv, &a.session, &good).await, 409, "once");
}
