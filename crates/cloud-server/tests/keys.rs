//! Notebook keys end to end (C3a), against the real `folio-cloud --dev`: signed rosters, epochs and
//! HPKE envelopes; notebooks with their own password; what a client does with a roster or a batch the
//! server should not have handed it.

mod common;

use std::time::Duration;

use common::*;
use folio_cloud_proto::account::Identity;
use folio_cloud_proto::roster::{NotebookKey, Roster};
use folio_cloud_proto::wire::{self, ClientMsg, Reject, Role, ServerMsg};
use folio_cloud_proto::{Kind, seal};
use folio_sync::account::Unlock;
use folio_sync::{AccountError, Transport as _};

const T: Duration = Duration::from_secs(60);

fn has_block(c: &Client, page: &str, id: &str) -> bool {
    c.read(|s| s.load_blocks(page).unwrap().iter().any(|b| b.id == id))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn removing_a_member_starts_an_epoch_and_its_later_batches_are_refused() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "owner@example.test", "a").await;
    let mut b = Client::signup(&srv, "leaver@example.test", "b").await;
    a.create_local();
    let page = a.edit(|s| s.create_page(None, "Shared").unwrap().id);
    let nb = a.publish().await;
    a.add_member(nb, &b, Role::Editor).await;
    b.join(nb).await;
    a.start(nb).await;
    b.start(nb).await;
    b.edit(|s| s.insert_block(&page, None, None, &block("before", "paragraph", "b, while a member")).unwrap());
    converge(&[&a, &b], nb, T).await;
    let k1 = notebook_keys(&b, nb, 1).await;
    b.engine.take().unwrap().stop().await;

    // A removes B: epoch 2, its key sealed to A only.
    let epoch = a.acct.remove_member(nb, a.store.as_ref(), b.account).await.unwrap();
    assert_eq!(epoch, 2);
    a.edit(|s| s.insert_block(&page, None, None, &block("after", "paragraph", "a, epoch 2")).unwrap());
    wait_until(T, "A's batch out", || a.read(|s| s.sync_outbox_pending().unwrap().entries) == 0).await;
    assert!(b.t.roster(nb).await.is_err(), "B is no longer let in");

    // B (a modified client) writes on with the epoch-1 key. The server refuses it...
    b.edit(|s| s.insert_block(&page, None, None, &block("late", "paragraph", "b, after removal")).unwrap());
    let ob = b.read(|s| s.sync_outbox_batch(1 << 20).unwrap().unwrap());
    let counter = b.device.next_counter().unwrap();
    let sealed = seal::seal(Kind::Batch, &k1, b.device.signer(), counter, &[], &ob.envelope).unwrap();
    let ch = b.t.connect().await.unwrap();
    let (tx, mut rx) = (ch.tx, ch.rx);
    tx.send(ClientMsg::Hello { minor: wire::PROTO_MINOR, device: b.device.id(), session: b.session.clone(), subs: vec![] }).await.unwrap();
    assert!(matches!(rx.recv().await, Some(ServerMsg::Welcome { .. })));
    tx.send(ClientMsg::Push { notebook: nb, batch: sealed.clone() }).await.unwrap();
    match tokio::time::timeout(T, rx.recv()).await.unwrap() {
        Some(ServerMsg::Rejected { reason, .. }) => assert!(matches!(reason, Reject::NotMember | Reject::WrongEpoch { .. } | Reject::ReadOnly), "{reason:?}"),
        other => panic!("expected a refusal, got {other:?}"),
    }
    // ...and when a server stores it anyway, every client refuses it: it is an epoch-1 batch stored
    // after epoch 2 started.
    srv.db().push(nb, b.device.id(), 1, counter, &sealed).unwrap();

    // C joins after: it reads the history (B's batch from epoch 1 included), not B's late batch.
    let mut c = Client::signup(&srv, "newcomer@example.test", "c").await;
    a.add_member(nb, &c, Role::Editor).await;
    c.join(nb).await;
    c.start(nb).await;
    converge(&[&a, &c], nb, T).await;
    for cl in [&a, &c] {
        assert!(has_block(cl, &page, "before"), "{}: B's change from when it was a member", cl.name);
        assert!(has_block(cl, &page, "after"), "{}", cl.name);
        assert!(!has_block(cl, &page, "late"), "{}: B's batch after its removal is refused", cl.name);
    }
    // New batches use epoch 2.
    c.edit(|s| s.insert_block(&page, None, None, &block("c1", "paragraph", "c")).unwrap());
    converge(&[&a, &c], nb, T).await;
    let head = a.t.batches_after(nb, 0).await.unwrap();
    let last = head.batches.last().unwrap();
    assert_eq!(seal::parse(&last.sealed).unwrap().header.epoch, 2);
    for cl in [a, c] {
        cl.engine.unwrap().stop().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_notebook_with_its_own_password_opens_on_another_device() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "private@example.test", "a").await;
    a.create_local();
    let page = a.edit(|s| {
        let p = s.create_page(None, "Private").unwrap().id;
        s.insert_block(&p, None, None, &block("x", "paragraph", "only with the notebook password")).unwrap();
        p
    });
    let nb_password = new_password("notebook");
    let (nb, rk) = a.publish_with_password(&nb_password).await;

    // Another device of the same account: the account key is not enough.
    let mut a2 = Client::another_device(&srv, &a, "a2").await;
    let e = a2.acct.join(nb, None, &a2.store_path(), a2.opts()).await.err().unwrap();
    assert_eq!(e.downcast_ref::<AccountError>(), Some(&AccountError::NeedsNotebookPassword));
    let wrong = new_password("wrong");
    let e = a2.acct.join(nb, Some(Unlock::Password(wrong.as_bytes())), &a2.store_path(), a2.opts()).await.err().unwrap();
    assert_eq!(e.downcast_ref::<AccountError>(), Some(&AccountError::WrongPassword { left: Some(9) }));
    a2.join_with(nb, Some(Unlock::Password(nb_password.as_bytes()))).await;
    assert!(has_block(&a2, &page, "x"));

    // A third device with the notebook's recovery key instead.
    let mut a3 = Client::another_device(&srv, &a, "a3").await;
    a3.join_with(nb, Some(Unlock::Recovery(&rk))).await;
    assert!(has_block(&a3, &page, "x"));

    // They sync (the member key stays in each device's keychain).
    a.start(nb).await;
    a2.start(nb).await;
    a2.edit(|s| s.insert_block(&page, None, None, &block("y", "paragraph", "from a2")).unwrap());
    converge(&[&a, &a2], nb, T).await;
    assert!(has_block(&a, &page, "y"));
    for cl in [a, a2] {
        cl.engine.unwrap().stop().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_roster_tampered_by_the_server_is_refused() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "owner@example.test", "a").await;
    let mut b = Client::signup(&srv, "member@example.test", "b").await;
    let mut c = Client::signup(&srv, "late@example.test", "c").await;
    a.create_local();
    a.edit(|s| s.create_page(None, "Page").unwrap());
    let nb = a.publish().await;
    a.add_member(nb, &b, Role::Editor).await;
    a.add_member(nb, &c, Role::Editor).await;
    b.join(nb).await;
    b.start(nb).await;
    a.start(nb).await;
    converge(&[&a, &b], nb, T).await;
    b.engine.take().unwrap().stop().await;
    let db = srv.db();
    let good: Vec<u8> = db.conn().query_row("SELECT roster FROM notebooks WHERE id = ?1", [nb.to_string()], |r| r.get(0)).unwrap();

    // One flipped byte: a fresh joiner refuses it.
    let mut bad = good.clone();
    let i = bad.len() / 2;
    bad[i] ^= 1;
    db.conn().execute("UPDATE notebooks SET roster = ?1 WHERE id = ?2", (bad, nb.to_string())).unwrap();
    assert!(c.acct.join(nb, None, &c.store_path(), c.opts()).await.is_err(), "an altered roster is refused");

    // A whole new roster signed by a key the server made, naming itself the owner of A's account:
    // B, which pinned A's key, refuses it; so does A.
    let fake = Identity::generate();
    let r = Roster::verify(&good, nb, None, &[]).unwrap().0;
    let mut forged = Roster::new(nb, a.account, fake.public(), None, &NotebookKey::generate());
    forged.version = r.version + 1;
    let forged = forged.sign(a.account, &fake.ed25519);
    db.conn().execute("UPDATE notebooks SET roster = ?1 WHERE id = ?2", (forged, nb.to_string())).unwrap();
    let engine = folio_sync::Engine::start(b.t.clone(), b.device.clone(), b.cfg.clone());
    let attached = b.acct.attach(&engine, b.store(), None).await;
    if attached.is_ok() {
        wait_until(T, "B refusing the forged roster", || engine.status().borrow().notebooks.get(&nb).is_some_and(|n| n.error.is_some())).await;
    }
    engine.stop().await;
    assert!(a.acct.rotate_epoch(nb, a.store.as_ref(), &[]).await.is_err(), "the owner refuses a roster that is not its own");
    let _ = c.store.take();
    a.engine.take().unwrap().stop().await;
}
