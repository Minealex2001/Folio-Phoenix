//! Folio Cloud C2b without a window: what the app does behind `FOLIO_SYNC_DEV` (`folio_sync::dev`),
//! against the real `folio-cloud --dev`. Two data folders logged in with the same email are two
//! devices of one person; each notebook file is opened the way the app opens it (default options:
//! member and device come from the file), with one handle for the app's writes and another for the
//! engine.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use folio_store::{Store, StoreOptions, Synchronous};
use folio_sync::SyncEvent;
use folio_sync::dev::{self, DevAccount};

const PASS: &str = "test-passphrase";
const T: Duration = Duration::from_secs(30);

fn opts() -> StoreOptions {
    StoreOptions { synchronous: Synchronous::Off, ..Default::default() }
}

fn text(path: &std::path::Path, page: &str, block: &str) -> String {
    let s = Store::open(path, StoreOptions { actor: "test-reader".into(), ..opts() }).unwrap();
    s.load_blocks(page).unwrap().into_iter().find(|b| b.id == block).map(|b| b.text).unwrap_or_default()
}

/// Wait for an event that names `page` (and, if `tree`, says the tree changed).
async fn event_for(rx: &mut tokio::sync::broadcast::Receiver<SyncEvent>, page: &str, tree: bool) {
    tokio::time::timeout(T, async {
        loop {
            let SyncEvent::Applied { pages, tree: t, .. } = rx.recv().await.expect("engine running");
            if pages.contains(page) && (t || !tree) {
                return;
            }
        }
    })
    .await
    .expect("an event for the page");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_app_instances_of_one_account() {
    let srv = Server::start(&[]);
    let (dir_a, dir_b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let email = dev::DEFAULT_EMAIL;

    // Login, then the session is reused from <data>/cloud/account.json.
    let acc_a = DevAccount::login(dir_a.path(), &srv.base, email, "a").await.unwrap();
    let again = DevAccount::login(dir_a.path(), &format!("{}/", srv.base), email, "a").await.unwrap();
    assert_eq!((again.account, again.session.as_str()), (acc_a.account, acc_a.session.as_str()), "cached session reused");
    // A session the server does not know: logged in again.
    let cached = dir_a.path().join("cloud").join("account.json");
    let body = std::fs::read_to_string(&cached).unwrap().replace(&acc_a.session, "not-a-session");
    std::fs::write(&cached, body).unwrap();
    let acc_a = DevAccount::login(dir_a.path(), &srv.base, email, "a").await.unwrap();
    assert_ne!(acc_a.session, "not-a-session");
    assert_eq!(acc_a.account, again.account);

    // A notebook made as the app makes one, published through a short-lived handle (the opener).
    let path_a = dir_a.path().join("nb.db");
    let page = {
        let mut s = Store::create(&path_a, opts()).unwrap();
        s.create_page(None, "Shared").unwrap().id
    };
    let b0 = format!("{page}_b0");
    let (id, now) = dev::publish_if_needed(&acc_a, PASS, Arc::new(Mutex::new(Store::open(&path_a, opts()).unwrap()))).await.unwrap();
    assert!(now);
    let (id2, now) = dev::publish_if_needed(&acc_a, PASS, Arc::new(Mutex::new(Store::open(&path_a, opts()).unwrap()))).await.unwrap();
    assert_eq!((id2, now), (id, false), "published once");

    // The second instance: same email, another device; it joins into a new file.
    let acc_b = DevAccount::login(dir_b.path(), &srv.base, email, "b").await.unwrap();
    assert_eq!(acc_b.account, acc_a.account, "one person");
    assert_ne!(acc_b.device.id(), acc_a.device.id(), "two devices");
    let path_b = dir_b.path().join("nb.db");
    drop(dev::join(&acc_b, PASS, id, &path_b, opts()).await.unwrap());

    // Every handle opened with the default options acts as the account, with the file's device id.
    let mut wa = Store::open(&path_a, opts()).unwrap();
    let mut wb = Store::open(&path_b, opts()).unwrap();
    assert_eq!(wa.actor().member, acc_a.account.to_string());
    assert_eq!(wb.actor().member, acc_b.account.to_string());
    let ea_store = Arc::new(Mutex::new(Store::open(&path_a, opts()).unwrap()));
    let eb_store = Arc::new(Mutex::new(Store::open(&path_b, opts()).unwrap()));
    assert_eq!(ea_store.lock().unwrap().actor().device, wa.actor().device, "one device id per file");
    assert_eq!(eb_store.lock().unwrap().actor().device, wb.actor().device, "one device id per file (joined)");
    assert_eq!(wb.page_tree().unwrap().len(), 1);

    let ea = acc_a.start_engine();
    let eb = acc_b.start_engine();
    let (mut ev_a, mut ev_b) = (ea.events(), eb.events());
    assert_eq!(dev::attach(&ea, PASS, ea_store).await.unwrap(), id);
    assert_eq!(dev::attach(&eb, PASS, eb_store).await.unwrap(), id);

    // A types through its writer handle; B's engine applies it and says which page.
    let t0 = std::time::Instant::now();
    wa.update_block_text(&page, &b0, "hello from a").unwrap();
    event_for(&mut ev_b, &page, false).await;
    assert_eq!(text(&path_b, &page, &b0), "hello from a");
    let latency = t0.elapsed();
    assert!(latency < Duration::from_secs(2), "end to end {latency:?}");

    // B answers; B also adds a page (a tree change for A).
    wb.update_block_text(&page, &b0, "hello from a, and b").unwrap();
    event_for(&mut ev_a, &page, false).await;
    assert_eq!(text(&path_a, &page, &b0), "hello from a, and b");
    let p2 = wb.create_page(None, "From b").unwrap().id;
    event_for(&mut ev_a, &p2, true).await;
    assert!(wa.page_tree().unwrap().iter().any(|e| e.meta.id == p2));

    ea.stop().await;
    eb.stop().await;
}
