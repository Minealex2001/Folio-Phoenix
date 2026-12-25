//! What the account screens do (`folio_sync::manage`, C3c), against the real server: space, devices, the
//! recovery key, the notebooks' names, deleting, joining with progress, opening with no connection,
//! unlinking, and letting go of a notebook.

mod common;

use std::io::{Read as _, Write as _};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::crypto::{hex, random};
use folio_cloud_proto::recovery::RecoveryKey;
use folio_cloud_proto::seal::seal;
use folio_cloud_proto::wire::{ClientMsg, Reject, Role, ServerMsg, Sub, WHOLE_NOTEBOOK};
use folio_cloud_proto::{Kind, NotebookKeys};
use folio_store::{Store, StoreOptions};
use folio_sync::account::{self, CodeChecked, Unlock};
use folio_sync::{Account, AccountError, Engine, Rejected, SyncEvent, SyncProblem, SyncState, Transport as _, Unreachable, http_status, manage};

const T: Duration = Duration::from_secs(30);

fn why(e: &anyhow::Error) -> Option<&AccountError> {
    e.downcast_ref()
}

/// Text that does not compress.
fn noise(kib: usize) -> String {
    (0..kib * 16).map(|_| hex(&random::<32>()[..])).collect()
}

fn problem(c: &Client, nb: Uuid) -> Option<SyncProblem> {
    c.engine().status().borrow().notebooks.get(&nb).and_then(|n| n.problem.clone())
}

fn pending(c: &Client) -> usize {
    c.read(|s| s.sync_outbox_pending().unwrap().entries)
}

fn texts(c: &Client) -> Vec<String> {
    c.read(|s| s.page_tree().unwrap().iter().flat_map(|p| s.load_blocks(&p.meta.id).unwrap()).map(|b| b.text).collect())
}

/// A local notebook with a page and a block, published and syncing.
async fn owner(srv: &Server, email: &str) -> (Client, Uuid, String) {
    let mut a = Client::signup(srv, email, "a").await;
    a.create_local();
    let page = a.edit(|s| s.create_page(None, "Page").unwrap().id);
    let nb = a.publish().await;
    a.start(nb).await;
    (a, nb, page)
}

/// An image block with its attachment; the attachment's hash.
fn picture(s: &mut Store, page: &str, content: &[u8]) -> String {
    let i = s.add_attachment_bytes(content, Some("picture.png"), Some("image/png")).unwrap();
    let mut b = block("img", "image", "");
    b.extra.insert("src".into(), i.v1_relative_path().into());
    s.insert_block(page, None, None, &b).unwrap();
    i.hash
}

fn write(c: &Client, page: &str, text: &str) {
    let b0 = format!("{page}_b0");
    c.edit(|s| s.update_block_text(page, &b0, text).unwrap());
}

/// Drop the store and the engine as the app does, and open the file again.
fn reopen(c: &mut Client) {
    c.store = None;
    c.store = Some(Arc::new(Mutex::new(Store::open(c.store_path(), c.opts()).unwrap())));
}

async fn session_ended(rx: &mut tokio::sync::broadcast::Receiver<SyncEvent>) {
    tokio::time::timeout(T, async { while rx.recv().await.expect("engine running") != SyncEvent::SessionEnded {} }).await.expect("the session's end");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_says_who_it_is() {
    let srv = Server::start(&[]);
    let i = manage::probe_server(&format!(" {}/ ", srv.base)).await.unwrap();
    assert!(i.passkeys && !i.version.is_empty());
    for bad in ["", "example.test", "ftp://example.test"] {
        assert_eq!(why(&manage::probe_server(bad).await.unwrap_err()), Some(&AccountError::NotFolioCloud), "{bad}");
    }
    // Something else answers there.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let other = format!("http://{}", l.local_addr().unwrap());
    let t = std::thread::spawn(move || {
        let (mut c, _) = l.accept().unwrap();
        let _ = c.read(&mut [0; 2048]);
        let _ = c.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello");
    });
    assert_eq!(why(&manage::probe_server(&other).await.unwrap_err()), Some(&AccountError::NotFolioCloud));
    t.join().unwrap();
    assert!(manage::probe_server(&other).await.unwrap_err().is::<Unreachable>(), "nobody there now");
}

/// A server of another major version of the protocol: its `/status`, and `[major, …]` in everything else.
async fn of_another_time(major: u8) -> String {
    use axum::extract::ws::{Message, WebSocketUpgrade};
    let status = format!(r#"{{"service":"folio-cloud","version":"9.0.0","proto_major":{major},"proto_minor":0,"dev":false,"passkeys":true,"connections":0,"rss_bytes":null}}"#);
    let app = axum::Router::new()
        .route("/status", axum::routing::get(move || async move { status }))
        .route(
            "/ws",
            axum::routing::any(move |up: WebSocketUpgrade| async move {
                up.on_upgrade(move |mut s| async move {
                    let _ = s.recv().await;
                    let _ = s.send(Message::Binary(vec![major, 0xf6].into())).await;
                    let _ = s.recv().await;
                })
            }),
        )
        .fallback(move || async move { vec![major, 0xf6] });
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await });
    base
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn versions_that_do_not_understand_each_other_say_who_has_to_update() {
    use folio_cloud_proto::wire::{self, ApiError, ErrorCode, ServerMsg};
    use folio_sync::WsTransport;
    // The app is behind, and then the server.
    for (major, e) in [(wire::PROTO_MAJOR + 1, AccountError::AppTooOld), (wire::PROTO_MAJOR - 1, AccountError::ServerTooOld)] {
        let base = of_another_time(major).await;
        assert_eq!(why(&manage::probe_server(&base).await.unwrap_err()), Some(&e));
        let t = WsTransport::new(&base, "s");
        assert_eq!(why(&t.batches_after(Uuid::from_bytes([1; 16]), 0).await.unwrap_err()), Some(&e));
        let mut ch = t.connect().await.unwrap();
        ch.tx.send(ClientMsg::Hello { minor: wire::PROTO_MINOR, device: Uuid::from_bytes([2; 16]), session: "s".into(), subs: vec![] }).await.unwrap();
        let said = tokio::time::timeout(Duration::from_secs(5), ch.rx.recv()).await.unwrap();
        assert!(matches!(said, Some(ServerMsg::Error { code: ErrorCode::UnsupportedVersion { supported_major }, .. }) if supported_major == major), "{said:?}");
    }
    // And this server, asked by an app of tomorrow.
    let srv = Server::start(&[]);
    let url = format!("{}/auth/email/start", srv.base);
    let (status, body) = tokio::task::spawn_blocking(move || {
        let agent = ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build().new_agent();
        let mut r = agent.post(&url).send(&[wire::PROTO_MAJOR + 1, 0xf6][..]).unwrap();
        (r.status().as_u16(), r.body_mut().read_to_vec().unwrap())
    })
    .await
    .unwrap();
    assert_eq!(status, 426);
    assert_eq!(serde_json::from_slice::<ApiError>(&body).unwrap().proto_major, Some(wire::PROTO_MAJOR));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_account_waits_and_recovers() {
    let srv = Server::start(&["--quota-bytes", "5000000"]);
    let (a, nb, page) = owner(&srv, "full@example.test").await;
    let mut b = Client::another_device(&srv, &a, "b").await;
    b.join(nb).await;
    b.start(nb).await;
    write(&a, &page, "first");
    converge(&[&a, &b], nb, T).await;
    let i = a.acct.info().await.unwrap();
    assert_eq!((i.email.as_str(), i.quota_bytes, i.recovery_ms), ("full@example.test", 5_000_000, None));
    assert!(i.used_bytes > 0 && i.used_bytes < 100_000, "{}", i.used_bytes);

    // This account gets a limit of its own, almost used up.
    let quota = i.used_bytes + 40_000;
    assert!(srv.db().set_quota(a.account, Some(quota)).unwrap());
    assert_eq!(a.acct.info().await.unwrap().quota_bytes, quota);
    let big = noise(200);
    write(&a, &page, &big);
    wait_until(T, "no space", || matches!(problem(&a, nb), Some(SyncProblem::NoSpace { quota: q, .. }) if q == quota)).await;
    assert!(matches!(&a.engine().status().borrow().state, SyncState::Error { problem: SyncProblem::NoSpace { .. }, .. }));
    assert!(pending(&a) > 0 && texts(&a).contains(&big), "nothing local is lost");
    // It goes on receiving, and says the same after trying again.
    b.edit(|s| s.insert_block(&page, None, None, &block("small", "paragraph", "fits")).unwrap());
    wait_until(T, "B's change on A", || texts(&a).iter().any(|t| t == "fits")).await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(matches!(problem(&a, nb), Some(SyncProblem::NoSpace { .. })));

    srv.db().set_quota(a.account, None).unwrap();
    converge(&[&a, &b], nb, T).await;
    assert_eq!(problem(&a, nb), None);
    assert!(texts(&b).contains(&big));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_attachment_without_space_does_not_stop_the_text() {
    let srv = Server::start(&[]);
    let (a, nb, page) = owner(&srv, "image@example.test").await;
    let mut b = Client::another_device(&srv, &a, "b").await;
    b.join(nb).await;
    b.start(nb).await;
    converge(&[&a, &b], nb, T).await;
    let used = a.acct.info().await.unwrap().used_bytes;
    srv.db().set_quota(a.account, Some(used + 100_000)).unwrap();
    let content = noise(300).into_bytes();
    let hash = a.edit(|s| {
        picture(s, &page, &content)
    });
    write(&a, &page, "the text goes");
    wait_until(T, "the text on B", || texts(&b).iter().any(|t| t == "the text goes")).await;
    assert!(matches!(problem(&a, nb), Some(SyncProblem::NoSpace { .. })));
    assert!(b.read(|s| s.attachment_info(&hash).unwrap().is_none()));
    srv.db().set_quota(a.account, None).unwrap();
    wait_until(T, "the attachment on B", || b.read(|s| s.attachment_info(&hash).unwrap().is_some())).await;
    wait_until(T, "no problem on A", || problem(&a, nb).is_none()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn publishing_without_space_leaves_nothing_behind() {
    let srv = Server::start(&["--quota-bytes", "50000"]);
    let mut a = Client::signup(&srv, "small@example.test", "a").await;
    a.create_local();
    let page = a.edit(|s| s.create_page(None, "Page").unwrap().id);
    write(&a, &page, &noise(200));
    let nb_password = new_password("notebook");
    for pw in [None, Some(nb_password.as_bytes())] {
        let e = a.acct.publish(a.store(), pw, false).await.unwrap_err();
        assert!(matches!(why(&e), Some(AccountError::NoSpace { quota: 50_000, .. })), "{e:#}");
        assert!(a.acct.notebooks().await.unwrap().is_empty());
        reopen(&mut a);
        assert_eq!(a.read(|s| (s.actor().member, account::linked_notebook(s).unwrap())), ("local".into(), None));
    }
    write(&a, &page, "still mine");
    srv.db().set_quota(a.account, Some(5_000_000)).unwrap();
    let nb = a.publish().await;
    let mut b = Client::another_device(&srv, &a, "b").await;
    b.join(nb).await;
    assert!(texts(&b).contains(&"still mine".to_string()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_device_is_taken_out() {
    let mut srv = Server::start(&[]);
    let (a, nb, page) = owner(&srv, "devices@example.test").await;
    let mut b = Client::another_device(&srv, &a, "b").await;
    b.join(nb).await;
    b.start(nb).await;
    b.edit(|s| s.insert_block(&page, None, None, &block("b1", "paragraph", "from b, before")).unwrap());
    converge(&[&a, &b], nb, T).await;

    let d = a.acct.devices().await.unwrap();
    assert_eq!(d.iter().map(|d| (d.id, d.label.as_str(), d.this_device)).collect::<Vec<_>>(), [(a.device.id(), "a", true), (b.device.id(), "b", false)]);
    assert!(d.iter().all(|d| d.last_seen_ms.is_some() && d.added_ms > 0));
    // Making the account proved the password a moment ago; that is kept in memory only.
    srv.restart();
    assert_eq!(why(&a.acct.remove_device(b.device.id()).await.unwrap_err()), Some(&AccountError::ConfirmPassword));
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    assert!(a.acct.remove_device(a.device.id()).await.is_err(), "never this one");
    assert_eq!(http_status(&a.acct.remove_device(Uuid::new_v4()).await.unwrap_err()), Some(404));

    let mut ev = b.engine().events();
    a.acct.remove_device(b.device.id()).await.unwrap();
    session_ended(&mut ev).await;
    assert!(matches!(b.engine().status().borrow().state, SyncState::Error { problem: SyncProblem::SessionEnded, .. }));
    // Once, and it stopped trying: the server sees one connection.
    b.engine().set_online(false);
    b.engine().set_online(true);
    b.edit(|s| s.insert_block(&page, None, None, &block("b2", "paragraph", "from b, after")).unwrap());
    tokio::time::sleep(Duration::from_millis(800)).await;
    while let Ok(e) = ev.try_recv() {
        assert_ne!(e, SyncEvent::SessionEnded);
    }
    assert_eq!(srv.status()["connections"], 1);
    assert!(!texts(&a).iter().any(|t| t == "from b, after"));

    assert_eq!(a.acct.devices().await.unwrap().iter().map(|d| d.id).collect::<Vec<_>>(), [a.device.id()]);
    assert_eq!(srv.db().notebook(nb).unwrap().unwrap().epoch, 2, "the notebook changed key");
    // Removed again (cut short before, say): nothing more to do, no error.
    a.acct.remove_device(b.device.id()).await.unwrap();
    // Opened with no network it does not know yet; the server's answer ends it again.
    let again = Account::resume_local(&b.place()).await.unwrap().unwrap();
    let e = again.start_engine(again.engine_config());
    // (Its event may be gone before anyone listens; the status stays.)
    wait_until(T, "its session is over", || matches!(e.status().borrow().state, SyncState::Error { problem: SyncProblem::SessionEnded, .. })).await;
    assert!(Account::resume(&b.place(), &srv.base).await.unwrap().is_none());

    // What B wrote before is still good for a device that comes later, and the rest goes on.
    let mut c = Client::another_device(&srv, &a, "c").await;
    c.join(nb).await;
    assert!(texts(&c).iter().any(|t| t == "from b, before"));
    c.start(nb).await;
    write(&a, &page, "with the new key");
    converge(&[&a, &c], nb, T).await;

    // B signs in again: a device like any other, with what it had not sent.
    let code = code(&srv, &b.email).await;
    b.engine = None;
    b.acct = account::sign_in(&srv.base, &b.email, &code, Unlock::Password(b.password.as_bytes()), &b.place(), "b again").await.unwrap();
    b.t = b.acct.transport();
    b.cfg = fast_cfg(b.account, &b.acct.session);
    b.cfg.own = b.acct.engine_config().own;
    b.start(nb).await;
    converge(&[&a, &b, &c], nb, T).await;
    assert!(texts(&a).iter().any(|t| t == "from b, after"));
    assert_eq!(a.acct.devices().await.unwrap().len(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removed_device_seals_nothing_more() {
    // A server that hands out a batch B sealed after it was removed: the others refuse it.
    let srv = Server::start(&[]);
    let (a, nb, page) = owner(&srv, "late@example.test").await;
    let mut b = Client::another_device(&srv, &a, "b").await;
    b.join(nb).await;
    b.start(nb).await;
    b.edit(|s| s.insert_block(&page, None, None, &block("ok", "paragraph", "before")).unwrap());
    converge(&[&a, &b], nb, T).await;
    // Offline, B makes another change and seals it with the key it has.
    b.engine.take().unwrap().stop().await;
    b.edit(|s| s.insert_block(&page, None, None, &block("late", "paragraph", "too late")).unwrap());
    let keys = notebook_keys(&b, nb, 1).await;
    let env = b.edit(|s| s.sync_outbox_batch(1 << 20).unwrap().unwrap().envelope);
    let sealed = folio_cloud_proto::seal::seal(folio_cloud_proto::Kind::Batch, &keys, b.device.signer(), b.device.next_counter().unwrap(), &[], &env).unwrap();
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    // The dishonest part: stored after the removal, in the window of the old key.
    let head = srv.db().notebook(nb).unwrap().unwrap().head;
    a.acct.remove_device(b.device.id()).await.unwrap();
    let mut c = Client::another_device(&srv, &a, "c").await;
    srv.db()
        .conn()
        .execute(
            "UPDATE batches SET body = ?3 WHERE notebook_id = ?1 AND seq = ?2",
            (nb.to_string(), head as i64, sealed),
        )
        .unwrap();
    c.join(nb).await;
    assert!(!texts(&c).iter().any(|t| t == "too late"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_recovery_key_replaces_the_old_one() {
    let mut srv = Server::start(&[]);
    let (dir, place) = place();
    let (email, pw) = ("recover@example.test", new_password("a"));
    let c = code(&srv, email).await;
    let (a, old) = account::create_account(&srv.base, email, &c, pw.as_bytes(), true, &place, "a").await.unwrap();
    let old = old.unwrap();
    let made = a.info().await.unwrap().recovery_ms.unwrap();
    srv.restart();
    assert_eq!(why(&a.new_recovery_key().await.unwrap_err()), Some(&AccountError::ConfirmPassword));
    a.confirm_password(pw.as_bytes()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(5)).await;
    let new = a.new_recovery_key().await.unwrap();
    assert!(a.info().await.unwrap().recovery_ms.unwrap() > made);
    let (dir2, place2) = common::place();
    let s = account::sign_in_code(&srv.base, email, &code(&srv, email).await, &place2, "b").await.unwrap();
    assert_eq!(why(&s.unlock(Unlock::Recovery(&old)).await.unwrap_err()), Some(&AccountError::WrongRecoveryKey));
    assert_eq!(s.unlock(Unlock::Recovery(&new)).await.unwrap().account, a.account);
    drop((dir, dir2));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn names_are_the_accounts_own() {
    let srv = Server::start(&[]);
    let (a, nb, _) = owner(&srv, "names@example.test").await;
    let mut m = Client::signup(&srv, "member@example.test", "m").await;
    a.add_member(nb, &m, Role::Reader).await;
    m.join(nb).await;
    let n = a.acct.notebooks().await.unwrap();
    assert_eq!((n.len(), n[0].id, n[0].name.clone(), n[0].owned, n[0].own_password), (1, nb, None, true, false));
    assert!(n[0].bytes > 0 && n[0].changed_ms.is_some());
    let (name, theirs) = (format!("Diario {}", noise(1).split_at(16).0), "Suya");
    a.acct.name_notebook(nb, &format!("  {name} ")).await.unwrap();
    m.acct.name_notebook(nb, theirs).await.unwrap();
    assert_eq!(a.acct.notebooks().await.unwrap()[0].name.as_deref(), Some(name.as_str()));
    let of_m = m.acct.notebooks().await.unwrap();
    assert_eq!((of_m[0].name.as_deref(), of_m[0].owned), (Some(theirs), false));
    // Another device of the account reads it too; the server holds only the sealed one.
    let a2 = Client::another_device(&srv, &a, "a2").await;
    assert_eq!(a2.acct.notebooks().await.unwrap()[0].name.as_deref(), Some(name.as_str()));
    for f in std::fs::read_dir(srv.dir.path()).unwrap().flatten().filter(|f| f.path().is_file()) {
        let b = std::fs::read(f.path()).unwrap_or_default();
        assert!(!b.windows(name.len()).any(|w| w == name.as_bytes()), "{:?}", f.file_name());
    }
    // A name the server moved from another notebook does not open.
    srv.db().conn().execute("UPDATE notebook_names SET sealed = (SELECT sealed FROM notebook_names WHERE account_id = ?1) WHERE account_id = ?2", [m.account.to_string(), a.account.to_string()]).unwrap();
    assert_eq!(a.acct.notebooks().await.unwrap()[0].name, None);
    let e = a.acct.name_notebook(Uuid::new_v4(), "x").await.unwrap_err();
    assert_eq!(e.downcast_ref::<Rejected>(), Some(&Rejected(Reject::UnknownNotebook)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_deleted_notebook_is_gone_from_the_server_only() {
    let mut srv = Server::start(&[]);
    let (mut a, nb, page) = owner(&srv, "delete@example.test").await;
    let mut m = Client::signup(&srv, "member@example.test", "m").await;
    a.add_member(nb, &m, Role::Editor).await;
    m.join(nb).await;
    m.start(nb).await;
    a.edit(|s| {
        picture(s, &page, noise(20).as_bytes());
    });
    write(&a, &page, "kept here");
    converge(&[&a, &m], nb, T).await;
    a.acct.name_notebook(nb, "Name").await.unwrap();
    // The password first: the proof given when making the account is kept in memory only.
    srv.restart();
    assert_eq!(why(&a.acct.delete_notebook(nb).await.unwrap_err()), Some(&AccountError::ConfirmPassword));
    assert_eq!(why(&a.acct.transfer_ownership(nb, Some(&a.store()), m.account).await.unwrap_err()), Some(&AccountError::ConfirmPassword));
    assert_eq!(a.acct.notebooks().await.unwrap().len(), 1);
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    let files = |k: &str| srv.dir.path().join("blobs").join(k).join(nb.to_string()).exists();
    assert!(files("snap") && files("blob"));
    assert_eq!(http_status(&m.acct.delete_notebook(nb).await.unwrap_err()), Some(403));
    a.acct.delete_notebook(nb).await.unwrap();
    a.acct.delete_notebook(nb).await.unwrap();
    assert!(!files("snap") && !files("blob"));
    for t in ["batches", "snapshots", "blobs", "members", "notebook_key_envelopes", "notebook_names", "device_counters"] {
        let n: i64 = srv.db().conn().query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0, "{t}");
    }
    assert_eq!(a.acct.info().await.unwrap().used_bytes, 0);
    assert!(a.acct.notebooks().await.unwrap().is_empty() && m.acct.notebooks().await.unwrap().is_empty());
    for c in [&a, &m] {
        wait_until(T, "deleted", || problem(c, nb) == Some(SyncProblem::Deleted)).await;
    }
    // Still so after connecting again, with changes waiting and nothing lost.
    write(&m, &page, "and here");
    for c in [&a, &m] {
        c.engine().set_online(false);
        c.engine().set_online(true);
    }
    tokio::time::sleep(Duration::from_millis(600)).await;
    for c in [&a, &m] {
        assert_eq!(problem(c, nb), Some(SyncProblem::Deleted));
    }
    assert!(texts(&a).contains(&"kept here".into()) && texts(&m).contains(&"and here".into()));

    // Unlinked and published again: another notebook.
    a.engine().detach(nb).await.unwrap();
    a.acct.unlink(a.store()).await.unwrap();
    reopen(&mut a);
    let nb2 = a.publish().await;
    assert_ne!(nb2, nb);
    assert_eq!(a.acct.notebooks().await.unwrap().len(), 1);
}

/// A notebook that was on another server, with another account: it is not on this one, and it can be put here whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_notebook_of_another_server_moves_to_this_one() {
    let old = Server::start(&[]);
    let add = |c: &Client, page: &str, text: &str| c.edit(|s| s.insert_block(page, None, None, &block(&text.replace(' ', "-"), "paragraph", text)).unwrap());
    let (mut a, nb, page) = owner(&old, "own@example.test").await;
    let hash = a.edit(|s| picture(s, &page, noise(20).as_bytes()));
    add(&a, &page, "from the old server");
    wait_until(T, "sent", || pending(&a) == 0).await;
    a.engine().detach(nb).await.unwrap();

    let srv = Server::start(&[]);
    let mut b = Client::signup(&srv, "own@example.test", "b").await;
    (a.engine, a.store) = (None, None);
    for f in std::fs::read_dir(a.dir.path()).unwrap().map(|f| f.unwrap()) {
        if f.file_name().to_string_lossy().starts_with("notebook.db") || f.file_name() == "attachments" {
            std::fs::rename(f.path(), b.dir.path().join(f.file_name())).unwrap();
        }
    }
    reopen(&mut b);
    b.start(nb).await;
    wait_until(T, "not here", || problem(&b, nb) == Some(SyncProblem::Deleted)).await;
    add(&b, &page, "written meanwhile");

    b.engine().detach(nb).await.unwrap();
    assert!(b.read(|s| account::is_of_another(s, b.account).unwrap() && !account::is_of_another(s, a.account).unwrap()));
    // Putting it here is enough: it leaves the other account by itself.
    let nb2 = b.publish().await;
    assert_ne!(nb2, nb);
    assert!(b.read(|s| !account::is_of_another(s, b.account).unwrap()));
    b.start(nb2).await;
    add(&b, &page, "and after");
    let mut c = Client::another_device(&srv, &b, "c").await;
    c.join(nb2).await;
    c.start(nb2).await;
    converge(&[&b, &c], nb2, T).await;
    for t in ["from the old server", "written meanwhile", "and after"] {
        assert!(texts(&c).contains(&t.into()), "{t}");
    }
    wait_until(T, "the picture", || c.read(|s| s.attachment_info(&hash).unwrap().is_some())).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_taken_out_is_told_and_can_come_back() {
    let srv = Server::start(&[]);
    let (a, nb, page) = owner(&srv, "own@example.test").await;
    let mut m = Client::signup(&srv, "member@example.test", "m").await;
    a.add_member(nb, &m, Role::Editor).await;
    m.join(nb).await;
    m.start(nb).await;
    converge(&[&a, &m], nb, T).await;
    a.acct.remove_member(nb, a.store.as_ref(), m.account).await.unwrap();
    wait_until(T, "removed", || problem(&m, nb) == Some(SyncProblem::Removed)).await;
    write(&a, &page, "while m was out");
    a.add_member(nb, &m, Role::Editor).await;
    converge(&[&a, &m], nb, T).await;
    assert_eq!(problem(&m, nb), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn joining_says_how_far_it_is() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "progress@example.test", "a").await;
    a.create_local();
    let page = a.edit(|s| s.create_page(None, "Page").unwrap().id);
    a.edit(|s| {
        for i in 0..60 {
            s.insert_block(&page, None, None, &block(&format!("n{i}"), "paragraph", &noise(10))).unwrap();
        }
    });
    let nb = a.publish().await;
    a.start(nb).await;
    a.edit(|s| {
        for i in 60..70 {
            s.insert_block(&page, None, None, &block(&format!("n{i}"), "paragraph", &noise(10))).unwrap();
        }
    });
    wait_until(T, "sent", || pending(&a) == 0).await;
    let b = Client::another_device(&srv, &a, "b").await;
    let seen: Arc<Mutex<Vec<(u64, u64)>>> = Arc::default();
    let s2 = seen.clone();
    let s = b.acct.join_with_progress(nb, None, &b.store_path(), b.opts(), Arc::new(move |d, t| s2.lock().unwrap().push((d, t)))).await.unwrap();
    assert_eq!(s.lock().unwrap().crdt_digest().unwrap(), a.read(|s| s.crdt_digest().unwrap()));
    let v = seen.lock().unwrap().clone();
    let total = v[0].1;
    assert!(total > 300_000, "{total}");
    assert_eq!((v[0], *v.last().unwrap()), ((0, total), (total, total)));
    assert!(v.len() > 5 && v.windows(2).all(|w| w[0].0 <= w[1].0 && w[1].1 == total), "{} calls", v.len());
    assert!(v[v.len() - 2].0 >= total - 1, "it counted everything: {:?}", v[v.len() - 2]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_account_opens_with_no_connection() {
    let mut srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "offline@example.test", "a").await;
    a.create_local();
    let page = a.edit(|s| s.create_page(None, "Page").unwrap().id);
    let nb_password = new_password("notebook");
    let (nb, _) = a.publish_with_password(&nb_password).await;
    let mut b = Client::another_device(&srv, &a, "b").await;
    b.join_with(nb, Some(Unlock::Password(nb_password.as_bytes()))).await;
    b.start(nb).await;
    let (_d, empty) = place();
    assert!(Account::resume_local(&empty).await.unwrap().is_none(), "never signed in");

    srv.kill();
    assert!(Account::resume(&a.place(), &srv.base).await.is_err());
    let acct = Account::resume_local(&a.place()).await.unwrap().expect("signed in");
    assert_eq!((acct.account, acct.email.as_str(), acct.device.id()), (a.account, a.email.as_str(), a.device.id()));
    let mut cfg = acct.engine_config();
    cfg.backoff_max = Duration::from_millis(400);
    cfg.batch_delay = Duration::from_millis(40);
    let e = acct.start_engine(cfg);
    assert_eq!(acct.attach(&e, a.store(), None).await.unwrap(), nb);
    a.engine = Some(e);
    write(&a, &page, "written offline");
    wait_until(T, "offline", || matches!(a.engine().status().borrow().state, SyncState::Offline { .. })).await;

    srv.restart();
    converge(&[&a, &b], nb, T).await;
    assert!(texts(&b).contains(&"written offline".into()));

    // An older version's file: one connection, and then none.
    let file = a.dir.path().join("cloud").join("account.json");
    let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(v["format"], 2);
    v["format"] = 1.into();
    v.as_object_mut().unwrap().remove("sealed_identity");
    std::fs::write(&file, v.to_string()).unwrap();
    assert!(Account::resume_local(&a.place()).await.unwrap().is_some());
    srv.kill();
    assert!(Account::resume_local(&a.place()).await.unwrap().is_some());
    std::fs::write(&file, v.to_string()).unwrap();
    assert!(Account::resume_local(&a.place()).await.unwrap_err().is::<Unreachable>());
    // An identity that is not the one this device knew does not open.
    v["format"] = 2.into();
    v["sealed_identity"] = hex(&random::<32>()[..]).into();
    std::fs::write(&file, v.to_string()).unwrap();
    assert!(Account::resume_local(&a.place()).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_engine_puts_this_device_back_in_the_list() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "list@example.test", "a").await;
    let row = || -> (Vec<u8>, u64) {
        let q = "SELECT device_list, device_list_version FROM accounts WHERE id = ?1";
        srv.db().conn().query_row(q, [a.account.to_string()], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64))).unwrap()
    };
    let before = row();
    let b = Client::another_device(&srv, &a, "b").await;
    // A list from before B, as if B's change had been lost (signed by the account: it verifies).
    let q = "UPDATE accounts SET device_list = ?2, device_list_version = ?3 WHERE id = ?1";
    srv.db().conn().execute(q, (a.account.to_string(), &before.0, before.1 as i64)).unwrap();
    let e = b.acct.start_engine(b.acct.engine_config());
    wait_until(T, "connected", || matches!(e.status().borrow().state, SyncState::UpToDate)).await;
    wait_until(T, "in the list", || row().1 == before.1 + 1).await;
    e.stop().await;

    // Taken out, and a server that lets it in all the same: it has none of the account's new keys.
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    a.acct.remove_device(b.device.id()).await.unwrap();
    let list = row().1;
    srv.db().conn().execute("UPDATE devices SET revoked_at = NULL WHERE id = ?1", [b.device.id().to_string()]).unwrap();
    let b2 = bare_session(&srv, &b.email, &b.device).await;
    prove(&srv, &b2);
    let secrets = folio_sync::secrets::FileSecrets::in_data_dir(b.dir.path());
    folio_secrets::SecretStore::put(&secrets, &folio_sync::secrets::session_key(b.device.id()), b2.as_bytes()).unwrap();
    let acct = Account::resume_local(&b.place()).await.unwrap().unwrap();
    let e = acct.start_engine(acct.engine_config());
    wait_until(T, "its session is over", || matches!(e.status().borrow().state, SyncState::Error { problem: SyncProblem::SessionEnded, .. })).await;
    assert_eq!(row().1, list);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlinked_notebook_is_local_again() {
    let srv = Server::start(&[]);
    let (mut a, nb, page) = owner(&srv, "unlink@example.test").await;
    let mut m = Client::signup(&srv, "reader@example.test", "m").await;
    a.add_member(nb, &m, Role::Reader).await;
    m.join(nb).await;
    m.start(nb).await;
    write(&a, &page, "one");
    converge(&[&a, &m], nb, T).await;
    // A reader's copy becomes its own; the owner's too.
    for c in [&mut a, &mut m] {
        c.engine().detach(nb).await.unwrap();
        c.acct.unlink(c.store()).await.unwrap();
        c.acct.unlink(c.store()).await.unwrap();
        reopen(c);
        assert_eq!(c.read(|s| (s.actor().member, account::linked_notebook(s).unwrap())), ("local".into(), None));
        write(c, &page, &format!("{}'s own", c.name));
        c.read(|s| assert!(s.kv_get("local.sync.cursor").unwrap().is_none()));
    }
    // The one in the cloud is as it was, and can be brought again into another file.
    assert_eq!(a.acct.notebooks().await.unwrap()[0].id, nb);
    let copy = a.dir.path().join("again.db");
    // As the app opens it: every file is a writer of its own.
    let s = a.acct.join(nb, None, &copy, StoreOptions { device: None, ..a.opts() }).await.unwrap();
    assert!(s.lock().unwrap().load_blocks(&page).unwrap().iter().any(|b| b.text == "one"));

    // M publishes its copy, with the history of A's changes in it: another device of M gets it all.
    let nb2 = m.publish().await;
    m.start(nb2).await;
    let mut m2 = Client::another_device(&srv, &m, "m2").await;
    m2.join(nb2).await;
    m2.start(nb2).await;
    m2.edit(|s| s.insert_block(&page, None, None, &block("z", "paragraph", "from m2")).unwrap());
    converge(&[&m, &m2], nb2, T).await;
    assert!(texts(&m2).contains(&"m's own".into()) && texts(&m).contains(&"from m2".into()));

    // And by an account other than the one it was linked to.
    m2.engine().detach(nb2).await.unwrap();
    a.acct.unlink(m2.store()).await.unwrap();
    m2.store = None;
    let s = Arc::new(Mutex::new(Store::open(m2.store_path(), StoreOptions { device: None, ..m2.opts() }).unwrap()));
    let (nb3, now, _) = a.acct.publish(s, None, false).await.unwrap();
    assert!(now);
    let mut a2 = Client::another_device(&srv, &a, "a2").await;
    a2.join(nb3).await;
    assert!(texts(&a2).contains(&"from m2".into()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_notebook_password_changes_in_the_cloud_too() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "nbpw@example.test", "a").await;
    a.create_local();
    a.edit(|s| s.create_page(None, "Page").unwrap());
    let (old, new) = (new_password("old"), new_password("new"));
    let (nb, rk): (Uuid, RecoveryKey) = a.publish_with_password(&old).await;
    // A device of the account that never opened it cannot; nor can one that asks the server directly.
    let b = Client::another_device(&srv, &a, "b").await;
    assert_eq!(why(&b.acct.set_notebook_password(nb, new.as_bytes()).await.unwrap_err()), Some(&AccountError::NeedsNotebookPassword));
    let req = folio_cloud_proto::api::OpaqueStart { scope: folio_cloud_proto::api::OpaqueScope::Notebook(nb), message: folio_cloud_proto::opaque::client_register_start(new.as_bytes()).unwrap().0 };
    let r = ureq::Agent::config_builder().http_status_as_error(false).build().new_agent().post(&format!("{}/opaque/register/start", srv.base)).header("Authorization", &format!("Bearer {}", b.session)).send(&folio_cloud_proto::wire::encode(&req)[..]).unwrap();
    assert_eq!(r.status(), 403);

    a.acct.set_notebook_password(nb, new.as_bytes()).await.unwrap();
    let j = |u| b.acct.access(nb, Some(u));
    assert!(matches!(why(&j(Unlock::Password(old.as_bytes())).await.unwrap_err()), Some(AccountError::WrongPassword { .. })));
    j(Unlock::Password(new.as_bytes())).await.unwrap();
    // Its recovery key is the same.
    let c = Client::another_device(&srv, &a, "c").await;
    c.acct.access(nb, Some(Unlock::Recovery(&rk))).await.unwrap();
    // A notebook without one has none to change.
    let (d, nb2, _) = owner(&srv, "plain@example.test").await;
    assert!(d.acct.set_notebook_password(nb2, new.as_bytes()).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn detaching_lets_go_of_the_file() {
    let srv = Server::start(&["--rate", "100000", "--burst", "100000"]);
    let (a, nb, page) = owner(&srv, "detach@example.test").await;
    let mut b = Client::another_device(&srv, &a, "b").await;
    b.join(nb).await;
    b.start(nb).await;
    for i in 0..25 {
        // Both ways busy when it is asked.
        write(&a, &page, &format!("a {i}"));
        b.edit(|s| s.insert_block(&page, None, None, &block(&format!("b{i}"), "paragraph", "x")).unwrap());
        tokio::time::sleep(Duration::from_millis(i * 7)).await;
        b.engine().detach(nb).await.unwrap();
        assert_eq!(Arc::strong_count(b.store.as_ref().unwrap()), 1, "the engine holds the store after detach ({i})");
        assert!(b.engine().status().borrow().notebooks.is_empty());
        if i % 2 == 0 {
            reopen(&mut b);
        }
        // What comes for it now is nobody's.
        write(&a, &page, &format!("a {i} again"));
        b.acct.attach(b.engine(), b.store(), None).await.unwrap();
    }
    b.engine().detach(Uuid::new_v4()).await.unwrap();
    // Attached again without letting go: the new one takes the other's place, and nothing is counted twice.
    b.acct.attach(b.engine(), b.store(), None).await.unwrap();
    assert_eq!(b.engine().status().borrow().notebooks.len(), 1);
    converge(&[&a, &b], nb, T).await;
    assert_eq!(texts(&a).iter().filter(|t| *t == "x").count(), 25);

    // With no server: at once.
    drop(srv);
    wait_until(T, "offline", || matches!(b.engine().status().borrow().state, SyncState::Offline { .. })).await;
    b.engine().detach(nb).await.unwrap();
    assert_eq!(Arc::strong_count(b.store.as_ref().unwrap()), 1);
    b.acct.attach(b.engine(), b.store(), None).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_code_leads_to_a_new_account_or_to_its_door() {
    let srv = Server::start(&[]);
    let (dir, p) = place();
    let (email, pw) = ("New@Example.test", new_password("a"));
    assert_eq!(account::saved_account(dir.path()).unwrap(), None);
    account::forget(&p).unwrap();
    code(&srv, email).await;
    let e = account::check_code(&srv.base, email, "00", &p, "a").await.unwrap_err();
    assert_eq!(why(&e), Some(&AccountError::WrongCode));
    let c = code(&srv, email).await;
    let CodeChecked::New(n) = account::check_code(&srv.base, email, &c, &p, "a").await.unwrap() else { panic!("a new address") };
    assert_eq!(n.email, "new@example.test");
    assert_eq!(why(&account::check_code(&srv.base, email, &c, &p, "a").await.unwrap_err()), Some(&AccountError::CodeGone), "used once");
    // The key is shown to the person before the account exists.
    let rk = RecoveryKey::generate();
    let a = Arc::new(n.create(pw.as_bytes(), Some(&rk)).await.unwrap());
    assert!(n.create(pw.as_bytes(), None).await.is_err(), "only once");
    assert_eq!(account::saved_account(dir.path()).unwrap(), Some((srv.base.clone(), "new@example.test".into())));
    let holder = a.clone();
    let e = holder.start_engine(holder.engine_config());
    wait_until(T, "connected", || matches!(e.status().borrow().state, SyncState::UpToDate)).await;

    // Signed out while something still holds it: nothing works with it any more.
    a.sign_out_shared().await.unwrap();
    assert_eq!(http_status(&holder.info().await.unwrap_err()), Some(401));
    assert_eq!(account::saved_account(dir.path()).unwrap(), None);
    assert!(Account::resume_local(&p).await.unwrap().is_none());
    let kept = std::fs::read_to_string(dir.path().join("cloud").join("secrets.json")).unwrap();
    assert!(!kept.contains("account-key") && !kept.contains("session"), "only the device's own key stays");

    let c = code(&srv, email).await;
    let CodeChecked::Ready(s) = account::check_code(&srv.base, email, &c, &p, "a").await.unwrap() else { panic!("it has an account") };
    let wrong = new_password("wrong");
    assert_eq!(why(&s.unlock(Unlock::Password(wrong.as_bytes())).await.unwrap_err()), Some(&AccountError::WrongPassword { left: Some(9) }));
    assert_eq!(s.unlock(Unlock::Recovery(&rk)).await.unwrap().account, holder.account);
    account::forget(&p).unwrap();
    account::forget(&p).unwrap();
    assert!(Account::resume_local(&p).await.unwrap().is_none());
}

/// Batches of `bytes` of [`noise`] (which takes about half) sealed by hand, as the server does not look inside,
/// until one is refused: how many went in.
async fn fill(a: &Client, nb: Uuid, keys: &NotebookKeys, bytes: usize, most: usize) -> usize {
    let mut ch = a.t.connect().await.unwrap();
    let cursor = a.t.batches_after(nb, 0).await.unwrap().head;
    ch.tx.send(ClientMsg::Hello { minor: folio_cloud_proto::wire::PROTO_MINOR, device: a.device.id(), session: a.session.clone(), subs: vec![Sub { notebook: nb, cursor }] }).await.unwrap();
    for n in 0..most {
        let sealed = seal(Kind::Batch, keys, a.device.signer(), a.device.next_counter().unwrap(), &[], noise(bytes / 1024).as_bytes()).unwrap();
        ch.tx.send(ClientMsg::Push { notebook: nb, batch: sealed }).await.unwrap();
        loop {
            match ch.rx.recv().await.expect("connected") {
                ServerMsg::Ack { .. } => break,
                ServerMsg::Rejected { reason: Reject::QuotaExceeded { .. }, .. } => return n,
                ServerMsg::Rejected { reason, .. } => panic!("{reason}"),
                _ => {}
            }
        }
    }
    most
}

async fn snapshot(a: &Client, nb: Uuid, keys: &NotebookKeys, bytes: usize) -> anyhow::Result<()> {
    let upto = a.t.batches_after(nb, 0).await?.head;
    let sealed = seal(Kind::Snapshot, keys, a.device.signer(), upto, WHOLE_NOTEBOOK.as_bytes(), noise(bytes / 1024).as_bytes()).unwrap();
    a.t.put_snapshot(nb, WHOLE_NOTEBOOK, sealed).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_snapshot_makes_room_in_a_full_account() {
    let srv = Server::start(&["--rate", "100000", "--burst", "100000"]);
    let mut a = Client::signup(&srv, "room@example.test", "a").await;
    a.create_local();
    let nb = a.publish().await;
    let keys = notebook_keys(&a, nb, 1).await;
    let quota = 3_000_000;
    srv.db().set_quota(a.account, Some(quota)).unwrap();
    let used = || srv.db().used_bytes(a.account).unwrap();
    assert!(fill(&a, nb, &keys, 200 * 1024, 100).await < 40);
    assert!(used() <= quota && used() > quota - 250_000, "{}", used());
    // Smaller than the batches it takes the place of: in, and they are gone at once.
    snapshot(&a, nb, &keys, 1 << 20).await.unwrap();
    assert!((400_000..800_000).contains(&used()), "{}", used());
    assert!(a.t.batches_after(nb, 0).await.unwrap().batches.is_empty());
    assert_eq!(a.acct.info().await.unwrap().used_bytes, used());
    // There is room again; one that would end above the limit is refused and leaves everything as it was.
    assert!(fill(&a, nb, &keys, 200 * 1024, 5).await == 5);
    let before = used();
    let e = snapshot(&a, nb, &keys, 8 << 20).await.unwrap_err();
    assert!(matches!(e.downcast_ref(), Some(Rejected(Reject::QuotaExceeded { .. }))), "{e:#}");
    assert_eq!(used(), before);
    assert_eq!(a.t.batches_after(nb, 0).await.unwrap().batches.len(), 5);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_margin_for_small_batches_has_an_end() {
    let srv = Server::start(&["--rate", "100000", "--burst", "100000"]);
    let mut a = Client::signup(&srv, "margin@example.test", "a").await;
    a.create_local();
    let nb = a.publish().await;
    let keys = notebook_keys(&a, nb, 1).await;
    let quota = 3_200_000;
    srv.db().set_quota(a.account, Some(quota)).unwrap();
    // Big ones never use it; small ones, up to a sixty-fourth of the limit and no more.
    fill(&a, nb, &keys, 200 * 1024, 100).await;
    let used = || srv.db().used_bytes(a.account).unwrap();
    assert!(used() <= quota);
    fill(&a, nb, &keys, 2 * 1024, 1000).await;
    assert!(used() > quota && used() <= quota + quota / 64, "{}", used());
    assert_eq!(fill(&a, nb, &keys, 2 * 1024, 5).await, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn at_the_limit_pages_can_still_be_deleted() {
    let srv = Server::start(&[]);
    let (a, nb, page) = owner(&srv, "tidy@example.test").await;
    let mut b = Client::another_device(&srv, &a, "b").await;
    b.join(nb).await;
    b.start(nb).await;
    let old = a.edit(|s| s.create_page(None, "Old").unwrap().id);
    write(&a, &page, &noise(900));
    converge(&[&a, &b], nb, T).await;
    // Everything is in the snapshot already: there is nothing left to give way.
    let keys = notebook_keys(&a, nb, 1).await;
    let upto = srv.db().notebook(nb).unwrap().unwrap().head;
    let (env, _) = a.edit(|s| s.sync_snapshot().unwrap());
    let sealed = seal(Kind::Snapshot, &keys, a.device.signer(), upto, WHOLE_NOTEBOOK.as_bytes(), &env).unwrap();
    a.t.put_snapshot(nb, WHOLE_NOTEBOOK, sealed).await.unwrap();
    srv.db().compact(nb, upto, i64::MAX).unwrap();
    let used = a.acct.info().await.unwrap().used_bytes;
    srv.db().set_quota(a.account, Some(used)).unwrap();
    a.edit(|s| s.trash_page(&old).unwrap());
    wait_until(T, "deleted on B", || b.read(|s| s.page_tree().unwrap().iter().all(|p| p.meta.id != old))).await;
    wait_until(T, "nothing waiting", || pending(&a) == 0).await;
    assert_eq!(problem(&a, nb), None);
    assert!(srv.db().used_bytes(a.account).unwrap() <= used + used / 64);
}

/// The connection went between registering the password and storing the keys: another try, another day.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_account_half_made_is_made_later() {
    let srv = Server::start(&[]);
    let base = failing(&srv, Arc::new(|m, p| (m, p) == ("PUT", "/account/setup"))).await;
    let email = "half@example.test";
    let (_d, p) = place();
    let first = new_password("first");
    let c = code(&srv, email).await;
    account::create_account(&base, email, &c, first.as_bytes(), false, &p, "a").await.unwrap_err();
    let n: i64 = srv.db().conn().query_row("SELECT COUNT(*) FROM opaque_records", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1, "the password was registered");
    // With a new code, another password and even another computer.
    let (_d2, p2) = place();
    let second = new_password("second");
    let c = code(&srv, email).await;
    let (a, _) = account::create_account(&srv.base, email, &c, second.as_bytes(), false, &p2, "b").await.unwrap();
    assert!(a.notebooks().await.unwrap().is_empty());
    // Once it has its keys, no more: the same way in finds it made.
    let c = code(&srv, email).await;
    let e = account::create_account(&srv.base, email, &c, first.as_bytes(), false, &p, "a").await.unwrap_err();
    assert_eq!(why(&e), Some(&AccountError::AccountExists));
}

/// Folio closed while the notebooks were changing key: the next start finishes it, without the password.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removal_cut_short_is_finished_later() {
    let mut srv = Server::start(&[]);
    let off = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let off2 = off.clone();
    let base = failing(&srv, Arc::new(move |m, p| off2.load(std::sync::atomic::Ordering::Relaxed) && m == "PUT" && p.ends_with("/roster"))).await;
    let (dir, p) = place();
    let (email, pw) = ("cut@example.test", new_password("a"));
    let c = code(&srv, email).await;
    let (a, _) = account::create_account(&base, email, &c, pw.as_bytes(), false, &p, "a").await.unwrap();
    let mut ids = Vec::new();
    for n in 0..2 {
        let s = Store::create(dir.path().join(format!("{n}.db")), StoreOptions { device: Some(a.device.id().to_string()), ..Default::default() }).unwrap();
        ids.push(a.publish(Arc::new(Mutex::new(s)), None, false).await.unwrap().0);
    }
    let (_d2, p2) = place();
    let c = code(&srv, email).await;
    let b = account::sign_in(&srv.base, email, &c, Unlock::Password(pw.as_bytes()), &p2, "b").await.unwrap();

    let epochs = || ids.iter().map(|nb| srv.db().notebook(*nb).unwrap().unwrap().epoch).collect::<Vec<_>>();
    a.remove_device(b.device.id()).await.unwrap_err();
    assert_eq!(a.devices().await.unwrap().len(), 1, "it is out");
    assert_eq!(epochs(), [1, 1]);
    assert!(a.removals_pending());
    // What is kept says nothing but ids.
    let kept: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.path().join("cloud").join("removals.json")).unwrap()).unwrap();
    assert_eq!(kept[0]["notebooks"].as_array().unwrap().len(), 2);
    drop(a);

    // Folio starts again, days later: no password asked.
    srv.restart();
    off.store(false, std::sync::atomic::Ordering::Relaxed);
    let a = Account::resume_local(&p).await.unwrap().unwrap();
    let _engine = a.start_engine(a.engine_config());
    let done = || ids.iter().all(|nb| srv.db().notebook(*nb).unwrap().unwrap().epoch >= 2);
    wait_until(T, "the notebooks' new keys", done).await;
    wait_until(T, "nothing left", || !a.removals_pending()).await;
    assert!(!dir.path().join("cloud").join("removals.json").exists());
}

/// The server never got the removal: it is not done behind anyone's back once the password is needed again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removal_the_server_never_took_is_asked_again() {
    let mut srv = Server::start(&[]);
    let a = Client::signup(&srv, "lost@example.test", "a").await;
    let b = Client::another_device(&srv, &a, "b").await;
    srv.kill();
    a.acct.remove_device(b.device.id()).await.unwrap_err();
    assert!(a.acct.removals_pending());
    srv.restart();
    wait_until(T, "given up", || !a.acct.removals_pending()).await;
    assert_eq!(a.acct.devices().await.unwrap().len(), 2);
}

/// A browser on somebody else's computer: its session is short, and once it leaves there is nothing to remove.
#[tokio::test(flavor = "multi_thread")]
async fn somebody_elses_computer_leaves_nothing_behind() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "away@example.test", "a").await;
    let b = Client::another_device(&srv, &a, "b").await;
    b.acct.brief().await.unwrap();
    let left = |c: &Client| {
        let id = c.device.id().to_string();
        srv.db().conn().query_row("SELECT MAX(expires_at) FROM sessions WHERE device_id = ?1", [id], |r| r.get::<_, i64>(0)).unwrap() - folio_cloud::db::now_ms()
    };
    assert!(left(&b) <= folio_cloud::db::BRIEF_TTL_MS);
    assert!(left(&a) > folio_cloud::db::BRIEF_TTL_MS, "only that one");
    // Used, it is renewed for as short a time.
    srv.db().conn().execute("UPDATE sessions SET expires_at = expires_at - 7200000 WHERE device_id = ?1", [b.device.id().to_string()]).unwrap();
    let ids = |d: Vec<manage::DeviceInfo>| d.into_iter().map(|d| d.id).collect::<Vec<_>>();
    assert_eq!(ids(b.acct.devices().await.unwrap()), [b.device.id(), a.device.id()]);
    let now = left(&b);
    assert!(now <= folio_cloud::db::BRIEF_TTL_MS && now > folio_cloud::db::BRIEF_TTL_MS - 60_000, "{now}");
    assert_eq!(a.acct.devices().await.unwrap().len(), 2, "while it is there it can be removed");
    b.acct.clone().sign_out().await.unwrap();
    assert_eq!(ids(a.acct.devices().await.unwrap()), [a.device.id()]);
}
