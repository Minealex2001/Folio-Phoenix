//! A notebook gets a password of its own after it was published, or loses it (`Account::set_own_password`),
//! against the real server: what opens it, on each device; everything sealed again; what is cut short.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::{PURGE_CTX, Purge, SignedPurge};
use folio_cloud_proto::crypto::random;
use folio_cloud_proto::recovery::RecoveryKey;
use folio_cloud_proto::wire::{self, Reject, Role};
use folio_store::Store;
use folio_sync::account::Unlock;
use folio_sync::{AccountError, Rejected, SyncProblem, Transport as _, http_status};

const T: Duration = Duration::from_secs(30);
const RESEAL: &str = "local.sync.reseal";

fn why(e: &anyhow::Error) -> Option<&AccountError> {
    e.downcast_ref()
}

fn problem(c: &Client, nb: Uuid) -> Option<SyncProblem> {
    c.engine().status().borrow().notebooks.get(&nb).and_then(|n| n.problem.clone())
}

/// A block with an attachment of `n` random bytes; its hash.
fn picture(c: &Client, page: &str, n: usize) -> String {
    let content: Vec<u8> = (0..n / 32 + 1).flat_map(|_| *random::<32>()).take(n).collect();
    c.edit(|s| {
        let i = s.add_attachment_bytes(&content, Some("p.png"), Some("image/png")).unwrap();
        let mut b = block(&format!("img-{}", &i.hash[..8]), "image", "");
        b.extra.insert("src".into(), i.v1_relative_path().into());
        s.insert_block(page, None, None, &b).unwrap();
        i.hash
    })
}

fn say(c: &Client, page: &str, id: &str, text: &str) {
    c.edit(|s| s.insert_block(page, None, None, &block(id, "paragraph", text)).unwrap());
}

/// A picture in a conversation with Quill; its hash.
fn chat_picture(c: &Client) -> String {
    use folio_store::{QUILL_MSG_DONE, QuillNewMessage};
    c.edit(|s| {
        let conv = s.quill_create_conversation("Chat", "chat", None, &Default::default()).unwrap().id;
        let hash = s.quill_add_chat_image(&conv, &random::<32>()[..], "image/png").unwrap().hash;
        let mut m = QuillNewMessage { role: "user".into(), text: "look".into(), status: QUILL_MSG_DONE.into(), ..Default::default() };
        m.extra.insert("images".into(), serde_json::json!([{ "hash": hash, "mime": "image/png" }]));
        s.quill_append_message(&conv, &m).unwrap();
        hash
    })
}

/// Stop the engine, change the password, and attach again as the app does.
async fn change(c: &mut Client, nb: Uuid, password: Option<&str>, rk: Option<&RecoveryKey>, reseal: bool) {
    c.engine.take().unwrap().stop().await;
    c.acct.set_own_password(&c.store(), password.map(str::as_bytes), rk, reseal).await.unwrap();
    c.start(nb).await;
}

/// The epochs of everything sealed the server has of the notebook: files and batches.
fn epochs(srv: &Server, nb: Uuid) -> Vec<u32> {
    let epoch = |b: &[u8]| folio_cloud_proto::seal::parse(b).unwrap().header.epoch;
    fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if f.path().is_dir() { files(&f.path(), out) } else { out.push(f.path()) }
        }
    }
    let mut v = Vec::new();
    files(srv.dir.path(), &mut v);
    let v = v.into_iter().filter(|p| p.to_string_lossy().contains(&nb.to_string()));
    let mut e: Vec<u32> = v.filter_map(|p| std::fs::read(p).ok()).map(|b| epoch(&b)).collect();
    assert!(e.len() >= 2, "the files are looked for in the wrong place");
    e.extend(srv.db().batches_after(nb, 0, 10_000).unwrap().into_iter().map(|b| epoch(&b.sealed)));
    e.sort_unstable();
    e.dedup();
    e
}

async fn published(srv: &Server, email: &str) -> (Client, Uuid, String, Vec<String>) {
    let mut a = Client::signup(srv, email, "a").await;
    a.cfg.part_bytes = 50_000;
    a.create_local();
    let page = a.edit(|s| s.create_page(None, "Page").unwrap().id);
    let nb = a.publish().await;
    a.start(nb).await;
    say(&a, &page, "first", "before");
    let pictures = vec![picture(&a, &page, 3000), picture(&a, &page, 180_000)];
    converge(&[&a], nb, T).await;
    wait_until(T, "the pictures went", || pictures.iter().all(|h| a.read(|s| s.kv_get(&format!("local.sync.blob.{h}")).unwrap().is_some()))).await;
    (a, nb, page, pictures)
}

fn has(c: &Client, hashes: &[String]) -> bool {
    hashes.iter().all(|h| c.read(|s| s.attachment_info(h).unwrap().is_some()))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_published_notebook_gets_a_password_and_loses_it() {
    let srv = Server::start(&["--rate", "100000", "--burst", "100000"]);
    let (mut a, nb, page, mut pictures) = published(&srv, "later@example.test").await;
    let mut b = Client::another_device(&srv, &a, "b").await;
    b.join(nb).await;
    b.start(nb).await;
    wait_until(T, "the pictures on b", || has(&b, &pictures)).await;
    assert_eq!(epochs(&srv, nb), [1]);

    let (pw, rk) = (new_password("nb"), RecoveryKey::generate());
    change(&mut a, nb, Some(&pw), Some(&rk), true).await;
    say(&a, &page, "second", "after");
    // The account alone opens nothing of it any more.
    wait_until(T, "b to notice", || problem(&b, nb) == Some(SyncProblem::OpensAnotherWay)).await;
    assert_eq!(why(&b.acct.access(nb, None).await.unwrap_err()), Some(&AccountError::NeedsNotebookPassword));
    let wrong = b.acct.access(nb, Some(Unlock::Password(new_password("x").as_bytes()))).await.unwrap_err();
    assert!(matches!(why(&wrong), Some(AccountError::WrongPassword { .. })));
    // What was written meanwhile there goes, once it is opened.
    say(&b, &page, "third", "on b, without the password");
    b.engine.take().unwrap().stop().await;
    b.acct.access(nb, Some(Unlock::Password(pw.as_bytes()))).await.unwrap();
    b.start(nb).await;
    converge(&[&a, &b], nb, T).await;
    wait_until(T, "everything sealed again", || a.read(|s| s.kv_get(RESEAL).unwrap().is_none())).await;
    assert_eq!(epochs(&srv, nb), [2]);

    // A new device: with the recovery key, all of it, the pictures too.
    pictures.push(picture(&a, &page, 2000));
    let mut c = Client::another_device(&srv, &a, "c").await;
    c.join_with(nb, Some(Unlock::Recovery(&rk))).await;
    c.start(nb).await;
    converge(&[&a, &b, &c], nb, T).await;
    wait_until(T, "the pictures on c", || has(&c, &pictures)).await;

    // Without it again, and with nothing sent twice. The others go on by themselves.
    c.engine.take().unwrap().stop().await;
    change(&mut a, nb, None, None, false).await;
    wait_until(T, "b to notice again", || problem(&b, nb) == Some(SyncProblem::OpensAnotherWay)).await;
    b.engine.take().unwrap().stop().await;
    b.start(nb).await;
    say(&b, &page, "fourth", "without a password");
    converge(&[&a, &b], nb, T).await;
    let mut d = Client::another_device(&srv, &a, "d").await;
    d.join(nb).await;
    d.start(nb).await;
    converge(&[&a, &b, &d], nb, T).await;
    wait_until(T, "the pictures on d", || has(&d, &pictures)).await;
    assert!(srv.db().opaque_record(&folio_cloud_proto::opaque::owner_notebook(nb, a.account)).unwrap().is_none());

    // And with another. c, that saw none of it, keeps the key of the first: it is no use.
    let pw2 = new_password("nb2");
    change(&mut a, nb, Some(&pw2), None, true).await;
    c.start(nb).await;
    wait_until(T, "c to notice", || problem(&c, nb) == Some(SyncProblem::OpensAnotherWay)).await;
    assert_eq!(why(&c.acct.access(nb, None).await.unwrap_err()), Some(&AccountError::NeedsNotebookPassword));
    assert!(c.acct.access(nb, Some(Unlock::Recovery(&rk))).await.is_err());
    c.engine.take().unwrap().stop().await;
    c.acct.access(nb, Some(Unlock::Password(pw2.as_bytes()))).await.unwrap();
    c.start(nb).await;
    converge(&[&a, &c], nb, T).await;
    wait_until(T, "everything sealed again, twice", || a.read(|s| s.kv_get(RESEAL).unwrap().is_none())).await;
    assert_eq!(epochs(&srv, nb), [4]);
    for x in [&a, &c] {
        assert_eq!(x.read(|s| s.check_crdt_consistency().unwrap()), Vec::<String>::new());
    }
}

/// Folio closes again and again while everything is sealed again: nothing is lost, and it ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sealing_again_goes_on_after_being_cut_short() {
    let srv = Server::start(&["--rate", "100000", "--burst", "100000"]);
    let (mut a, nb, page, mut pictures) = published(&srv, "cut@example.test").await;
    pictures.extend((0..12).map(|i| picture(&a, &page, 20_000 + i)));
    wait_until(T, "the pictures went", || pictures.iter().all(|h| a.read(|s| s.kv_get(&format!("local.sync.blob.{h}")).unwrap().is_some()))).await;
    converge(&[&a], nb, T).await;
    let pw = new_password("nb");
    a.engine.take().unwrap().stop().await;
    a.acct.set_own_password(&a.store(), Some(pw.as_bytes()), None, true).await.unwrap();
    // The answer was lost: asked again, it is the same change.
    a.acct.set_own_password(&a.store(), Some(pw.as_bytes()), None, true).await.unwrap();
    assert_eq!(srv.db().notebook(nb).unwrap().unwrap().epoch, 2);
    let mut times = 0;
    for i in 0..40u64 {
        a.start(nb).await;
        tokio::time::sleep(Duration::from_millis(5 + i * 11)).await;
        a.engine.take().unwrap().stop().await;
        a.store = None;
        a.store = Some(Arc::new(Mutex::new(Store::open(a.store_path(), a.opts()).unwrap())));
        times += 1;
        if a.read(|s| s.kv_get(RESEAL).unwrap().is_none()) {
            break;
        }
    }
    assert!(times > 1, "it was not cut short");
    a.start(nb).await;
    wait_until(T, "everything sealed again", || a.read(|s| s.kv_get(RESEAL).unwrap().is_none())).await;
    assert_eq!(epochs(&srv, nb), [2]);
    let mut b = Client::another_device(&srv, &a, "b").await;
    b.join_with(nb, Some(Unlock::Password(pw.as_bytes()))).await;
    b.start(nb).await;
    converge(&[&a, &b], nb, T).await;
    wait_until(T, "the pictures on b", || has(&b, &pictures)).await;
}

/// The pictures of the conversations with Quill keep their id: they are sent again too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_conversations_pictures_are_sealed_again() {
    let srv = Server::start(&["--rate", "100000", "--burst", "100000"]);
    let mut a = Client::signup(&srv, "own@example.test", "a").await;
    a.create_local();
    a.edit(|s| s.create_page(None, "Page").unwrap());
    let nb = a.publish().await;
    a.start(nb).await;
    let hash = chat_picture(&a);
    let up = |a: &Client| a.read(|s| s.kv_get(&format!("local.sync.blob.own/{hash}")).unwrap().is_some());
    wait_until(T, "it went", || up(&a)).await;
    converge(&[&a], nb, T).await;
    let pw = new_password("nb");
    change(&mut a, nb, Some(&pw), None, true).await;
    wait_until(T, "everything sealed again", || a.read(|s| s.kv_get(RESEAL).unwrap().is_none())).await;
    assert_eq!(epochs(&srv, nb), [2]);
    let mut b = Client::another_device(&srv, &a, "b").await;
    b.join_with(nb, Some(Unlock::Password(pw.as_bytes()))).await;
    b.start(nb).await;
    wait_until(T, "the picture on b", || has(&b, std::slice::from_ref(&hash))).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_the_server_refuses() {
    let srv = Server::start(&["--rate", "100000", "--burst", "100000"]);
    let (mut a, nb, _, _) = published(&srv, "owner@example.test").await;
    let m = Client::signup(&srv, "member@example.test", "m").await;
    let purge = |c: &Client, epoch: u32, upto: u64| {
        let body = wire::encode(&Purge { notebook: nb, epoch, upto, blobs: vec![] });
        let sig = c.device.signer().sign(&[PURGE_CTX, &body].concat()).to_vec();
        SignedPurge { body, sig }
    };
    let head = srv.db().notebook(nb).unwrap().unwrap().head;
    assert!(head > 0);
    // Batches no snapshot covers stay; so does everything for a session that is not the device's, or not the owner's.
    assert_eq!(http_status(&a.t.purge(nb, purge(&a, 1, head)).await.unwrap_err()), Some(409));
    let old = a.t.purge(nb, purge(&a, 7, 0)).await.unwrap_err();
    assert!(matches!(old.downcast_ref::<Rejected>(), Some(Rejected(Reject::WrongEpoch { expected: 1 }))), "{old:#}");
    let forged = a.t.purge(nb, purge(&m, 1, 0)).await.unwrap_err();
    assert!(matches!(forged.downcast_ref::<Rejected>(), Some(Rejected(Reject::BadSignature))), "{forged:#}");
    assert_eq!(http_status(&m.t.purge(nb, purge(&m, 1, 0)).await.unwrap_err()), Some(403));
    assert_eq!(srv.db().batches_after(nb, 0, 1000).unwrap().len() as u64, head);

    // With other members it keeps opening as it does.
    a.add_member(nb, &m, Role::Editor).await;
    a.engine.take().unwrap().stop().await;
    let pw = new_password("nb");
    a.acct.set_own_password(&a.store(), Some(pw.as_bytes()), None, true).await.unwrap_err();
    assert!(!srv.db().own_password(nb).unwrap());
    a.acct.access(nb, None).await.unwrap();
}
