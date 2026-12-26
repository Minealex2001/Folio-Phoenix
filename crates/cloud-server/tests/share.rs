//! Sharing a notebook (C7) end to end, against the real `folio-cloud --dev`: three accounts; invitations by address
//! and by link, with and without a password; a reader that cannot write even with a modified client.

mod common;

use std::time::Duration;

use common::*;
use folio_cloud_proto::presence::Here;
use folio_cloud_proto::wire::{self, ClientMsg, Reject, Role, ServerMsg};
use folio_cloud_proto::{Kind, Uuid, seal};
use folio_sync::account::Unlock;
use folio_sync::{AccountError, SyncEvent, Transport as _};

const T: Duration = Duration::from_secs(60);

fn has_block(c: &Client, page: &str, id: &str) -> bool {
    c.read(|s| s.load_blocks(page).unwrap().iter().any(|b| b.id == id))
}

fn why(e: anyhow::Error) -> AccountError {
    e.downcast_ref::<AccountError>().cloned().unwrap_or_else(|| panic!("{e:#}"))
}

async fn owner(srv: &Server) -> (Client, String) {
    let mut a = Client::signup(srv, "ana@example.test", "a").await;
    a.create_local();
    let page = a.edit(|s| s.create_page(None, "Shared").unwrap().id);
    (a, page)
}

/// What `c` pushes with its own hands, whatever its Folio would do.
async fn push_by_hand(c: &Client, nb: Uuid, epoch: u32) -> (Reject, Vec<u8>, u64) {
    let keys = notebook_keys(c, nb, epoch).await;
    let ob = c.read(|s| s.sync_outbox_batch(1 << 20).unwrap()).map(|o| o.envelope).unwrap_or_else(|| b"anything".to_vec());
    let counter = c.device.next_counter().unwrap();
    let sealed = seal::seal(Kind::Batch, &keys, c.device.signer(), counter, &[], &ob).unwrap();
    let mut ch = c.t.connect().await.unwrap();
    ch.tx.send(ClientMsg::Hello { minor: wire::PROTO_MINOR, device: c.device.id(), session: c.session.clone(), subs: vec![] }).await.unwrap();
    assert!(matches!(ch.rx.recv().await, Some(ServerMsg::Welcome { .. })));
    ch.tx.send(ClientMsg::Push { notebook: nb, batch: sealed.clone() }).await.unwrap();
    loop {
        match tokio::time::timeout(T, ch.rx.recv()).await.unwrap() {
            Some(ServerMsg::Rejected { reason, .. }) => return (reason, sealed, counter),
            Some(ServerMsg::Ack { .. }) => panic!("the server took it"),
            Some(_) => {}
            None => panic!("closed"),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn three_accounts_an_editor_by_address_and_a_reader_by_link() {
    let srv = Server::start(&[]);
    let (mut a, page) = owner(&srv).await;
    let mut b = Client::signup(&srv, "bea@example.test", "b").await;
    let mut c = Client::signup(&srv, "carlos@example.test", "c").await;
    let nb = a.publish().await;
    a.start(nb).await;

    // By address: the invitation is there for B, and for nobody else.
    a.acct.invite(nb, "Casa", Some(" Bea@Example.test "), Role::Editor).await.unwrap();
    let got = b.acct.invitations().await.unwrap();
    assert_eq!(got.len(), 1);
    let i = &got[0];
    assert_eq!((i.name.as_str(), i.from.as_str(), i.role, i.own_password, i.waiting), ("Casa", "ana@example.test", Role::Editor, false, false));
    assert_eq!(i.fingerprint, a.acct.fingerprint());
    assert!(c.acct.invitations().await.unwrap().is_empty());
    // Not in until the owner's Folio says so.
    b.acct.accept(i, None, false).await.unwrap();
    assert!(b.acct.invitations().await.unwrap()[0].waiting);
    assert!(b.t.roster(nb).await.is_err());
    assert!(a.acct.sharing(nb, None).await.unwrap().pending[0].accepted);
    let done = a.acct.settle_sharing(nb, a.store.as_ref()).await.unwrap();
    assert_eq!(done.came, [b.account]);
    assert_eq!(a.acct.settle_sharing(nb, a.store.as_ref()).await.unwrap(), Default::default(), "nothing left to do");
    b.join(nb).await;
    b.start(nb).await;

    // By link: read by whoever has it, used once.
    let link = a.acct.invite(nb, "Casa", None, Role::Reader).await.unwrap();
    assert!(link.starts_with(&format!("{}/i#", srv.base)));
    let i = c.acct.invitation_of(&link).await.unwrap();
    assert_eq!((i.role, i.members), (Role::Reader, 2));
    let twin = Client::signup(&srv, "dani@example.test", "d").await;
    let other = twin.acct.invitation_of(&link).await.unwrap();
    c.acct.accept(&i, None, false).await.unwrap();
    assert_eq!(why(twin.acct.accept(&other, None, false).await.unwrap_err()), AccountError::InvitationGone);
    a.acct.settle_sharing(nb, a.store.as_ref()).await.unwrap();
    assert_eq!(why(twin.acct.invitation_of(&link).await.unwrap_err()), AccountError::InvitationGone);
    c.join(nb).await;
    c.start(nb).await;

    b.edit(|s| s.insert_block(&page, None, None, &block("b1", "paragraph", "from B")).unwrap());
    converge(&[&a, &b, &c], nb, T).await;
    assert!(has_block(&c, &page, "b1"));
    let s = b.acct.sharing(nb, b.store.as_ref()).await.unwrap();
    let who: Vec<_> = s.people.iter().map(|p| (p.email.as_deref().unwrap(), p.role)).collect();
    assert_eq!(who, [("ana@example.test", Role::Owner), ("bea@example.test", Role::Editor), ("carlos@example.test", Role::Reader)]);
    assert!(!s.owned && s.pending.is_empty());

    // Somebody says how they want to be called: the others see it, in one line and without what is not seen.
    assert_eq!(b.acct.info().await.unwrap().name.as_deref(), Some(""));
    assert!(s.people.iter().all(|p| p.name.is_none()));
    b.acct.set_name("  Bea\n\u{202e}López ").await.unwrap();
    assert_eq!(b.acct.info().await.unwrap().name.as_deref(), Some("Bea López"));
    let s = c.acct.sharing(nb, None).await.unwrap();
    assert_eq!(s.people.iter().map(|p| p.name.as_deref()).collect::<Vec<_>>(), [None, Some("Bea López"), None]);
    assert!(b.acct.set_name(&"a".repeat(61)).await.is_err());
    b.acct.set_name(" ").await.unwrap();
    assert_eq!(b.acct.info().await.unwrap().name.as_deref(), Some(""));

    // The reader: its own Folio refuses; the server refuses a modified one; and if a server took it, the others would not.
    assert!(c.store().lock().unwrap().insert_block(&page, None, None, &block("c1", "paragraph", "from C")).is_err());
    let (reason, sealed, counter) = push_by_hand(&c, nb, 1).await;
    assert!(matches!(reason, Reject::ReadOnly), "{reason:?}");
    let before = a.read(|s| s.load_blocks(&page).unwrap().len());
    srv.db().push(nb, c.device.id(), 1, counter, &sealed).unwrap();
    a.edit(|s| s.insert_block(&page, None, None, &block("a1", "paragraph", "from A")).unwrap());
    wait_until(T, "A's block at B", || has_block(&b, &page, "a1")).await;
    assert_eq!(b.read(|s| s.load_blocks(&page).unwrap().len()), before + 1);
    // Only the owner invites, withdraws and settles.
    assert!(b.acct.invite(nb, "Casa", None, Role::Reader).await.is_err());
    assert!(b.acct.settle_sharing(nb, b.store.as_ref()).await.unwrap() == Default::default());
    for x in [a, b, c] {
        x.engine.unwrap().stop().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_editor_becomes_a_reader_and_what_it_wrote_stays() {
    let srv = Server::start(&[]);
    let (mut a, page) = owner(&srv).await;
    let mut b = Client::signup(&srv, "bea@example.test", "b").await;
    let nb = a.publish().await;
    a.add_member(nb, &b, Role::Editor).await;
    a.start(nb).await;
    b.join(nb).await;
    b.start(nb).await;
    b.edit(|s| s.insert_block(&page, None, None, &block("b1", "paragraph", "as an editor")).unwrap());
    converge(&[&a, &b], nb, T).await;
    a.acct.set_member_role(nb, a.store.as_ref(), b.account, Role::Reader).await.unwrap();
    wait_until(T, "B to know", || b.store().lock().unwrap().insert_block(&page, None, None, &block("no", "paragraph", "x")).is_err()).await;
    // Its old key does not help it either.
    assert!(!matches!(push_by_hand(&b, nb, 1).await.0, Reject::QuotaExceeded { .. }));
    // Who comes later reads what it wrote then.
    let mut c = Client::signup(&srv, "carlos@example.test", "c").await;
    a.add_member(nb, &c, Role::Reader).await;
    c.join(nb).await;
    assert!(has_block(&c, &page, "b1"));
    // And back.
    a.acct.set_member_role(nb, a.store.as_ref(), b.account, Role::Editor).await.unwrap();
    wait_until(T, "B to write again", || b.store().lock().unwrap().insert_block(&page, None, None, &block("b2", "paragraph", "again")).is_ok()).await;
    b.engine().nudge();
    wait_until(T, "B's block at A", || has_block(&a, &page, "b2")).await;
    for x in [a, b] {
        x.engine.unwrap().stop().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_leaves_and_comes_back() {
    let srv = Server::start(&[]);
    let (mut a, page) = owner(&srv).await;
    let mut b = Client::signup(&srv, "bea@example.test", "b").await;
    let nb = a.publish().await;
    a.add_member(nb, &b, Role::Editor).await;
    b.join(nb).await;
    a.start(nb).await;
    assert!(a.acct.leave_notebook(nb).await.is_err(), "the owner does not leave");
    b.acct.leave_notebook(nb).await.unwrap();
    assert!(b.t.roster(nb).await.is_err());
    // A roster from before the owner knew does not bring it back.
    let c = Client::signup(&srv, "carlos@example.test", "c").await;
    a.add_member(nb, &c, Role::Reader).await;
    assert!(b.t.roster(nb).await.is_err());
    assert_eq!(a.acct.sharing(nb, None).await.unwrap().people.len(), 2);
    let done = a.acct.settle_sharing(nb, a.store.as_ref()).await.unwrap();
    assert_eq!(done.left, [b.account]);
    a.edit(|s| s.insert_block(&page, None, None, &block("a2", "paragraph", "without B")).unwrap());
    wait_until(T, "A's batch out", || a.read(|s| s.sync_outbox_pending().unwrap().entries) == 0).await;

    a.acct.invite(nb, "Casa", Some("bea@example.test"), Role::Reader).await.unwrap();
    let i = b.acct.invitations().await.unwrap().remove(0);
    b.acct.accept(&i, None, false).await.unwrap();
    assert_eq!(a.acct.settle_sharing(nb, a.store.as_ref()).await.unwrap().came, [b.account]);
    b.store = None;
    std::fs::remove_file(b.store_path()).unwrap();
    b.join(nb).await;
    assert!(has_block(&b, &page, "a2"));
    a.engine.unwrap().stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_notebook_with_a_password_each_member_with_its_own() {
    let srv = Server::start(&[]);
    let (a, page) = owner(&srv).await;
    a.edit(|s| s.insert_block(&page, None, None, &block("a1", "paragraph", "locked")).unwrap());
    let (nb, _) = a.publish_with_password(&new_password("ana")).await;
    let mut b = Client::signup(&srv, "bea@example.test", "b").await;
    a.acct.invite(nb, "Casa", Some("bea@example.test"), Role::Editor).await.unwrap();
    let i = b.acct.invitations().await.unwrap().remove(0);
    assert!(i.own_password);
    assert_eq!(why(b.acct.accept(&i, None, false).await.unwrap_err()), AccountError::NeedsNotebookPassword);
    // Cut short and started again: the last one counts.
    b.acct.accept(&i, Some(new_password("first").as_bytes()), false).await.unwrap();
    let pw = new_password("bea");
    let rk = b.acct.accept(&i, Some(pw.as_bytes()), true).await.unwrap().unwrap();
    a.acct.settle_sharing(nb, a.store.as_ref()).await.unwrap();
    b.join(nb).await;
    assert!(has_block(&b, &page, "a1"));
    for unlock in [Unlock::Password(pw.as_bytes()), Unlock::Recovery(&rk)] {
        let mut b2 = Client::another_device(&srv, &b, "b2").await;
        assert_eq!(why(b2.acct.join(nb, None, &b2.store_path(), b2.opts()).await.err().unwrap()), AccountError::NeedsNotebookPassword);
        b2.join_with(nb, Some(unlock)).await;
        assert!(has_block(&b2, &page, "a1"));
    }
    // Out: its password opens nothing.
    a.acct.remove_member(nb, a.store.as_ref(), b.account).await.unwrap();
    assert!(b.t.roster(nb).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn invited_before_having_an_account() {
    let srv = Server::start(&[]);
    let (a, _) = owner(&srv).await;
    let nb = a.publish().await;
    a.acct.invite(nb, "Casa", Some("new@example.test"), Role::Reader).await.unwrap();
    let mut events = {
        let e = a.acct.start_engine(a.cfg.clone());
        let r = e.first_events();
        std::mem::forget(e);
        r
    };
    let next = async |r: &mut tokio::sync::broadcast::Receiver<SyncEvent>| {
        tokio::time::timeout(T, async {
            while !matches!(r.recv().await.unwrap(), SyncEvent::InvitesChanged) {}
        })
        .await
        .unwrap()
    };
    next(&mut events).await; // connected
    let b = Client::signup(&srv, "new@example.test", "b").await;
    next(&mut events).await;
    assert!(b.acct.invitations().await.unwrap().is_empty(), "its secret is not sealed yet");
    a.acct.settle_sharing(nb, None).await.unwrap();
    let i = b.acct.invitations().await.unwrap().remove(0);
    // Said no: it goes, on both sides.
    b.acct.decline(&i).await.unwrap();
    assert_eq!(why(b.acct.accept(&i, None, false).await.unwrap_err()), AccountError::InvitationGone);
    assert!(a.acct.sharing(nb, None).await.unwrap().pending.is_empty());
    // Withdrawn after a yes: it does not come in.
    let link = a.acct.invite(nb, "Casa", None, Role::Editor).await.unwrap();
    let i = b.acct.invitation_of(&link).await.unwrap();
    b.acct.accept(&i, None, false).await.unwrap();
    a.acct.withdraw_invite(nb, i.id).await.unwrap();
    assert_eq!(a.acct.settle_sharing(nb, None).await.unwrap(), Default::default());
    assert!(b.t.roster(nb).await.is_err());
    // A link with another secret says nothing.
    let link = a.acct.invite(nb, "Casa", None, Role::Editor).await.unwrap();
    let forged = format!("{}{}", &link[..link.len() - 6], "AAAAAA");
    assert!(b.acct.invitation_of(&forged).await.is_err());
}

/// The next place `c` hears of `device`, or that it is gone.
async fn heard(r: &mut tokio::sync::broadcast::Receiver<SyncEvent>, device: Uuid) -> Option<Here> {
    tokio::time::timeout(T, async {
        loop {
            if let SyncEvent::Presence { device: d, here, .. } = r.recv().await.unwrap()
                && d == device
            {
                return here;
            }
        }
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn who_is_there_and_who_went() {
    let srv = Server::start(&[]);
    let (mut a, page) = owner(&srv).await;
    let mut b = Client::signup(&srv, "bea@example.test", "b").await;
    let nb = a.publish().await;
    a.add_member(nb, &b, Role::Reader).await;
    b.join(nb).await;
    a.start(nb).await;
    let (da, db) = (a.device.id(), b.device.id());
    let at = |head| Here { page: Some(page.clone()), block: Some("b1".into()), anchor: head, head };
    a.engine().set_here(nb, Some(at(3)));
    // B comes later: A is told there is somebody new and says where it is.
    b.start(nb).await;
    let (mut ea, mut eb) = (a.engine().events(), b.engine().events());
    b.engine().set_here(nb, Some(Here::default()));
    assert_eq!(heard(&mut ea, db).await, Some(Here::default()));
    assert_eq!(heard(&mut eb, da).await, Some(at(3)));
    a.engine().set_here(nb, Some(at(9)));
    assert_eq!(heard(&mut eb, da).await, Some(at(9)));
    // Something that does not check says nothing: another device's words, or old ones.
    let keys = notebook_keys(&b, nb, 1).await;
    let old = seal::seal(Kind::Presence, &keys, b.device.signer(), 1, &[], &wire::encode(&Some(at(77)))).unwrap();
    let ghost = seal::seal(Kind::Presence, &keys, &seal::SigningKeyPair::generate(db), u64::MAX, &[], &wire::encode(&Some(at(78)))).unwrap();
    let mut ch = b.t.connect().await.unwrap();
    let sub = wire::Sub { notebook: nb, cursor: b.t.batches_after(nb, 0).await.unwrap().head };
    ch.tx.send(ClientMsg::Hello { minor: wire::PROTO_MINOR, device: db, session: b.session.clone(), subs: vec![sub] }).await.unwrap();
    while !matches!(ch.rx.recv().await.unwrap(), ServerMsg::CaughtUp { .. }) {}
    for sealed in [old, ghost, vec![1; 40], vec![0; 100_000]] {
        ch.tx.send(ClientMsg::Presence { notebook: nb, sealed }).await.unwrap();
    }
    b.engine().set_here(nb, Some(at(5)));
    // It may say again where it was, to the connection that just came.
    let mut said = heard(&mut ea, db).await;
    while said == Some(Here::default()) {
        said = heard(&mut ea, db).await;
    }
    assert_eq!(said, Some(at(5)));
    // Goodbye, said or not.
    b.engine().set_here(nb, None);
    assert_eq!(heard(&mut ea, db).await, None);
    drop(ch);
    a.engine.take().unwrap().stop().await;
    assert_eq!(heard(&mut eb, da).await, None);
    b.engine.unwrap().stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn everyone_talks_and_a_reader_only_that() {
    use folio_store::About;
    let srv = Server::start(&[]);
    let (mut a, page) = owner(&srv).await;
    let mut b = Client::signup(&srv, "bea@example.test", "b").await;
    let mut c = Client::signup(&srv, "carlos@example.test", "c").await;
    let nb = a.publish().await;
    a.add_member(nb, &b, Role::Editor).await;
    a.add_member(nb, &c, Role::Reader).await;
    a.start(nb).await;
    for x in [&mut b, &mut c] {
        x.join(nb).await;
        x.start(nb).await;
    }
    let said = |x: &Client| x.read(|s| s.talk_chat(50).unwrap().into_iter().map(|m| m.text).collect::<Vec<_>>());
    a.edit(|s| s.talk_say(About::Chat, "one").unwrap());
    wait_until(T, "A's words at C", || said(&c) == ["one"]).await;
    assert_eq!(c.read(|s| s.talk_unread().unwrap().chat), 1);
    // The reader says something, and answers a comment.
    let t = b.edit(|s| s.talk_say(About::Page { page: page.clone(), block: "b".into(), quote: "words".into() }, "Sure?").unwrap());
    wait_until(T, "B's comment at C", || c.read(|s| s.talk_threads(&page).unwrap().len()) == 1).await;
    c.edit(|s| s.talk_say(About::Chat, "two").unwrap());
    c.edit(|s| s.talk_say(About::Answer { to: t.clone() }, "Yes").unwrap());
    c.edit(|s| s.talk_settle(&t, true).unwrap());
    for x in [&a, &b] {
        wait_until(T, "C's words", || said(x) == ["one", "two"] && x.read(|s| s.talk_threads(&page).unwrap()[0].done)).await;
    }
    assert_eq!(a.read(|s| s.talk_threads(&page).unwrap()[0].answers[0].member.clone()), c.account.to_string());
    // Sent once.
    let n = srv.db().notebook(nb).unwrap().unwrap().head;
    c.engine().nudge();
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(srv.db().notebook(nb).unwrap().unwrap().head, n);

    // A modified reader puts changes of the notebook in one: the server cannot tell, the others leave them out.
    let keys = notebook_keys(&c, nb, 1).await;
    let forged = c.store().lock().unwrap().crdt_export_all().unwrap();
    let counter = c.device.next_counter().unwrap();
    let sealed = seal::seal(Kind::Talk, &keys, c.device.signer(), counter, &[], &forged).unwrap();
    srv.db().push(nb, c.device.id(), 1, counter, &sealed).unwrap();
    let rows = a.read(|s| s.load_blocks(&page).unwrap().len());
    a.edit(|s| s.talk_say(About::Chat, "three").unwrap());
    wait_until(T, "A's words after it", || said(&b) == ["one", "two", "three"]).await;
    assert_eq!(b.read(|s| s.load_blocks(&page).unwrap().len()), rows);

    // Who comes later reads it all, and none of it is news.
    let mut d = Client::signup(&srv, "dani@example.test", "d").await;
    a.add_member(nb, &d, Role::Reader).await;
    d.join(nb).await;
    d.start(nb).await;
    wait_until(T, "all of it at D", || said(&d) == ["one", "two", "three"] && d.read(|s| s.talk_threads(&page).unwrap().len()) == 1).await;
    for x in [a, b, c, d] {
        assert!(x.read(|s| s.check_crdt_consistency().unwrap()).is_empty());
        x.engine.unwrap().stop().await;
    }
}
