//! What the app does with an account, without a window, against the real `folio-cloud --dev`: two data folders signed in with the same email and password are two devices
//! of one person (the code read from `/dev/last-code`, the keys the real ones); each notebook file is
//! opened the way the app opens it (default options: member and device come from the file), with one
//! handle for the app's writes and another for the engine. Secrets go to a file in each temporary
//! folder (`FOLIO_TEST_NO_KEYRING`), never to the system keychain.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use folio_secrets::SecretStore as _;
use folio_store::{Store, StoreOptions, Synchronous};
use folio_sync::secrets::{self, FileSecrets};
use folio_sync::{Account, AccountError, Place, SyncEvent, account};

const T: Duration = Duration::from_secs(30);
const SERVICE: &str = "folio-cloud-tests";

/// The writer already waits after typing: the engine waits less.
fn cfg(a: &Account) -> folio_sync::EngineConfig {
    let mut c = a.engine_config();
    c.batch_delay = Duration::from_millis(150);
    c
}

fn opts() -> StoreOptions {
    StoreOptions { synchronous: Synchronous::Off, ..Default::default() }
}

/// The account this folder keeps, else signed in with a code (made if the address has none).
async fn enter(dir: &std::path::Path, srv: &Server, base: &str, email: &str, password: &str, label: &str) -> anyhow::Result<Account> {
    let place = Place::new(dir, SERVICE);
    if let Some(a) = Account::resume(&place, base).await? {
        return Ok(a);
    }
    let c = code(srv, email).await;
    Ok(account::sign_in_or_create(base, email, &c, password.as_bytes(), &place, label).await?.0)
}

fn text(path: &std::path::Path, page: &str, block: &str) -> String {
    let s = Store::open(path, StoreOptions { actor: "test-reader".into(), ..opts() }).unwrap();
    s.load_blocks(page).unwrap().into_iter().find(|b| b.id == block).map(|b| b.text).unwrap_or_default()
}

/// Wait for an event that names `page` (and, if `tree`, says the tree changed).
async fn event_for(rx: &mut tokio::sync::broadcast::Receiver<SyncEvent>, page: &str, tree: bool) {
    tokio::time::timeout(T, async {
        loop {
            let SyncEvent::Applied { pages, tree: t, .. } = rx.recv().await.expect("engine running") else { continue };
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
    // SAFETY: set before any thread of this test binary reads it (one test in this binary).
    unsafe { std::env::set_var("FOLIO_TEST_NO_KEYRING", "1") };
    let srv = Server::start(&[]);
    let (dir_a, dir_b, dir_c) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let email = "dev@example.test";
    let password = new_password("dev");

    // First run: the account is created; later runs reuse the saved session.
    let acc_a = enter(dir_a.path(), &srv, &srv.base, email, &password, "a").await.unwrap();
    let again = enter(dir_a.path(), &srv, &format!("{}/", srv.base), email, &password, "a").await.unwrap();
    assert_eq!((again.account, again.session.as_str()), (acc_a.account, acc_a.session.as_str()), "saved session reused");
    // Without the saved session: signed in again (code + password), same account.
    FileSecrets::in_data_dir(dir_a.path()).delete(&secrets::session_key(acc_a.device.id())).unwrap();
    let acc_a = enter(dir_a.path(), &srv, &srv.base, email, &password, "a").await.unwrap();
    assert_ne!(acc_a.session, again.session);
    assert_eq!(acc_a.account, again.account);
    // A wrong password: refused.
    let wrong = new_password("wrong");
    let e = enter(dir_c.path(), &srv, &srv.base, email, &wrong, "c").await.unwrap_err();
    assert_eq!(e.downcast_ref::<AccountError>(), Some(&AccountError::WrongPassword { left: Some(9) }));

    // A notebook made as the app makes one, published through a short-lived handle (the opener).
    let path_a = dir_a.path().join("nb.db");
    let page = {
        let mut s = Store::create(&path_a, opts()).unwrap();
        s.create_page(None, "Shared").unwrap().id
    };
    let b0 = format!("{page}_b0");
    let (id, now, _) = acc_a.publish(Arc::new(Mutex::new(Store::open(&path_a, opts()).unwrap())), None, false).await.unwrap();
    assert!(now);
    let (id2, now, _) = acc_a.publish(Arc::new(Mutex::new(Store::open(&path_a, opts()).unwrap())), None, false).await.unwrap();
    assert_eq!((id2, now), (id, false), "published once");

    // The second instance: same email and password, another device; it joins into a new file.
    let acc_b = enter(dir_b.path(), &srv, &srv.base, email, &password, "b").await.unwrap();
    assert_eq!(acc_b.account, acc_a.account, "one person");
    assert_ne!(acc_b.device.id(), acc_a.device.id(), "two devices");
    let path_b = dir_b.path().join("nb.db");
    drop(acc_b.join(id, None, &path_b, opts()).await.unwrap());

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

    let ea = acc_a.start_engine(cfg(&acc_a));
    let eb = acc_b.start_engine(cfg(&acc_b));
    let (mut ev_a, mut ev_b) = (ea.events(), eb.events());
    assert_eq!(acc_a.attach(&ea, ea_store, None).await.unwrap(), id);
    assert_eq!(acc_b.attach(&eb, eb_store, None).await.unwrap(), id);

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
