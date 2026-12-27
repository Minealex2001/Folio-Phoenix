//! What an account keeps in the cloud besides its notebooks (C4), against the real server: the versions of the
//! pages between devices, the backups, and what takes the space.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::{CleanWhat, NotebookSpace};
use folio_cloud_proto::crypto::random;
use folio_cloud_proto::wire::Reject;
use folio_store::backup;
use folio_store::{SnapshotInfo, SnapshotReason, Store, StoreOptions, Synchronous};
use folio_sync::space::Progress;
use folio_sync::{Rejected, http_status};
use rusqlite::Connection;

fn now_ms() -> i64 {
    folio_log::now_ms()
}

fn db(srv: &Server) -> Connection {
    let c = Connection::open(srv.dir.path().join("folio-cloud.db")).unwrap();
    c.busy_timeout(Duration::from_secs(5)).unwrap();
    c
}

fn plan(srv: &Server, change: impl FnOnce(&mut serde_json::Value)) {
    let c = db(srv);
    let text: String = c.query_row("SELECT published FROM plans WHERE id = 'free'", [], |r| r.get(0)).unwrap();
    let mut v = serde_json::from_str(&text).unwrap();
    change(&mut v);
    c.execute("UPDATE plans SET published = ?1 WHERE id = 'free'", [v.to_string()]).unwrap();
}

async fn until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..600 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("never: {what}");
}

fn list(c: &Client, page: &str) -> Vec<SnapshotInfo> {
    c.store().lock().unwrap().list_snapshots(page).unwrap()
}

fn text_of(c: &Client, page: &str) -> String {
    c.store().lock().unwrap().load_blocks(page).unwrap()[0].text.clone()
}

/// Two devices of an account with the same notebook, and a page.
async fn pair(srv: &Server) -> (Client, Client, Uuid, String) {
    let mut a = Client::signup(srv, "a@example.test", "Tower").await;
    let mut b = Client::another_device(srv, &a, "Laptop").await;
    a.create_local();
    let page = a.edit(|s| s.create_page(None, "Plan").unwrap().id);
    a.edit(|s| s.update_block_text(&page, &format!("{page}_b0"), "first").unwrap());
    let nb = a.publish().await;
    b.join(nb).await;
    a.start(nb).await;
    b.start(nb).await;
    (a, b, nb, page)
}

fn report_of(r: &folio_cloud_proto::api::SpaceReport, nb: Uuid) -> NotebookSpace {
    r.notebooks.iter().find(|n| n.id == nb).cloned().unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_made_on_one_device_is_restored_on_another() {
    let srv = Server::start(&[]);
    let (a, b, nb, page) = pair(&srv).await;
    let s = a.edit(|s| s.create_snapshot(&page, SnapshotReason::Manual, Some("good")).unwrap());
    until("the other device lists it", || {
        b.engine.as_ref().unwrap().refresh();
        !list(&b, &page).is_empty()
    })
    .await;
    let v = list(&b, &page).remove(0);
    assert_eq!((v.origin.as_deref(), v.label.as_deref(), v.title.as_str(), v.created_at_ms), (Some("Tower"), Some("good"), "Plan", s.created_at_ms));

    b.edit(|s| s.update_block_text(&page, &format!("{page}_b0"), "second").unwrap());
    until("the change is back", || text_of(&a, &page) == "second").await;
    let uid: Uuid = b.store().lock().unwrap().cloud_version_of(v.id).unwrap().unwrap().parse().unwrap();
    let id = b.engine.as_ref().unwrap().fetch_version(nb, uid).await.unwrap().unwrap();
    b.edit(|s| s.restore_snapshot(id).unwrap());
    until("restored on both", || text_of(&a, &page) == "first").await;

    // The server knows its size and its moment, and neither the page nor its title.
    let files: Vec<_> = std::fs::read_dir(srv.dir.path().join("blobs").join("hist").join(nb.to_string())).unwrap().collect();
    assert!(!files.is_empty());
    let about: Vec<u8> = db(&srv).query_row("SELECT about FROM versions WHERE id = ?1", [uid.to_string()], |r| r.get(0)).unwrap();
    assert!(!about.windows(4).any(|w| w == b"Plan") && !about.windows(page.len()).any(|w| w == page.as_bytes()));

    // Restoring keeps the page as it was: that version of `b` goes up on its own, and is waited for.
    until("both versions are there", || db(&srv).query_row("SELECT COUNT(*) FROM versions WHERE about IS NOT NULL", [], |r| r.get::<_, i64>(0)).unwrap() == 2).await;

    // The owner empties it: it goes from the lists, and stays where it was made.
    assert!(report_of(&a.acct.space().await.unwrap(), nb).history > 0);
    assert!(b.acct.clean(nb, CleanWhat::History).await.unwrap() > 0);
    assert_eq!(report_of(&a.acct.space().await.unwrap(), nb).history, 0);
    b.edit(|s| s.delete_snapshot(id).unwrap());
    until("gone from the other device", || {
        b.engine.as_ref().unwrap().refresh();
        list(&b, &page).iter().all(|v| v.origin.is_none())
    })
    .await;
    assert!(list(&a, &page).iter().any(|v| v.id == s.id));
    assert_eq!(b.engine.as_ref().unwrap().fetch_version(nb, uid).await.unwrap(), None);
    tokio::time::sleep(Duration::from_millis(600)).await;
    let n: i64 = db(&srv).query_row("SELECT COUNT(*) FROM versions WHERE id = ?1 AND about IS NOT NULL", [uid.to_string()], |r| r.get(0)).unwrap();
    assert_eq!(n, 0, "what was emptied is not sent again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_plan_says_how_long_versions_are_kept() {
    let srv = Server::start(&[]);
    plan(&srv, |p| p["history_days"] = 0.into());
    let (a, b, nb, page) = pair(&srv).await;
    let old = now_ms() - 3 * 86_400_000;
    a.edit(|s| s.create_snapshot_at(&page, SnapshotReason::Auto, None, old).unwrap());
    a.edit(|s| s.create_snapshot(&page, SnapshotReason::Manual, None).unwrap());
    let there = || -> i64 { db(&srv).query_row("SELECT COUNT(*) FROM versions WHERE about IS NOT NULL", [], |r| r.get(0)).unwrap() };
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(there(), 0, "a plan without history gets none");
    // Another plan: only what fits in it goes up, and both had been kept here.
    plan(&srv, |p| p["history_days"] = 2.into());
    until("the new one goes up", || {
        a.engine.as_ref().unwrap().refresh();
        there() == 1
    })
    .await;
    plan(&srv, |p| p["history_days"] = 7.into());
    until("the old one too", || {
        a.engine.as_ref().unwrap().refresh();
        there() == 2
    })
    .await;
    until("listed", || {
        b.engine.as_ref().unwrap().refresh();
        list(&b, &page).len() == 2
    })
    .await;
    assert_eq!(list(&a, &page).len(), 2);
    let _ = nb;
}

fn quiet() -> Progress {
    Arc::new(|_, _| {})
}

/// The drill of C4: make a notebook, back it up, send the backup, bring it on another device, restore it, compare.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_backup_goes_up_comes_down_and_is_the_same_notebook() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "a@example.test", "Tower").await;
    let s = a.create_local();
    let mut want = Vec::new();
    for i in 0..12 {
        let p = a.edit(|s| s.create_page(None, &format!("Page {i}")).unwrap().id);
        a.edit(|s| s.update_block_text(&p, &format!("{p}_b0"), &"text ".repeat(i * 40)).unwrap());
        want.push(p);
    }
    // Something that does not compress, so that it takes more than one piece.
    let big: Vec<u8> = (0..9 * 1024).flat_map(|_| random::<1024>().to_vec()).collect();
    let hash = a.edit(|s| s.sync_put_attachment(&big, Some("big.bin"), None).unwrap().hash);
    let nb = a.publish().await;

    let go = std::sync::atomic::AtomicBool::new(false);
    let src = backup::BackupSource { db: &a.store_path(), dek: None, notebook_name: "My notes", notebook_id: "n1", app_version: "0" };
    let file = backup::create_backup(&src, a.dir.path(), now_ms(), "one", &|_, _, _| {}, &go).unwrap().path;
    let steps = Arc::new(Mutex::new(Vec::new()));
    let told = steps.clone();
    let id = a.acct.send_backup(nb, &file, "My notes", false, "Tower", Arc::new(move |d, t| told.lock().unwrap().push((d, t)))).await.unwrap();
    assert!(steps.lock().unwrap().len() >= 3, "it says how far it is");

    // It outlives the notebook, and only this account opens it.
    a.acct.confirm_password(a.password.as_bytes()).await.unwrap();
    a.acct.delete_notebook(nb).await.unwrap();
    let b = Client::another_device(&srv, &a, "Laptop").await;
    let (policy, l) = b.acct.backups().await.unwrap();
    let c = &l[0];
    let about = c.about.clone().unwrap();
    assert_eq!((c.id, c.notebook, about.name.as_str(), about.device.as_str(), c.pieces), (id, nb, "My notes", "Tower", 2));
    assert!(c.locked_until_ms > now_ms() + i64::from(policy.unwrap().lock_days - 1) * 86_400_000);
    assert_eq!(report_of(&b.acct.space().await.unwrap(), nb).backups, c.bytes);
    let other = Client::signup(&srv, "x@example.test", "x").await;
    assert!(other.acct.backups().await.unwrap().1.is_empty());
    let dest = b.dir.path().join("got.foliobackup");
    assert_eq!(http_status(&other.acct.fetch_backup(c, &dest, quiet()).await.unwrap_err()), Some(404));

    b.acct.fetch_backup(c, &dest, quiet()).await.unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), std::fs::read(&dest).unwrap());
    let out = b.dir.path().join("restored.db");
    backup::restore_backup(&dest, &out, &|_, _, _| {}, &go).unwrap();
    let r = Store::open(&out, StoreOptions { synchronous: Synchronous::Off, ..Default::default() }).unwrap();
    for p in &want {
        assert_eq!(r.load_blocks(p).unwrap(), s.lock().unwrap().load_blocks(p).unwrap());
    }
    assert_eq!(r.read_attachment(&hash).unwrap(), big);

    // One changed on the server is refused, and leaves nothing behind.
    let piece = srv.dir.path().join("blobs").join("copy").join(a.account.to_string()).join(id.to_string()).join("1");
    let mut bytes = std::fs::read(&piece).unwrap();
    bytes[100] ^= 1;
    std::fs::write(&piece, bytes).unwrap();
    let bad = b.dir.path().join("bad.foliobackup");
    assert!(b.acct.fetch_backup(c, &bad, quiet()).await.is_err());
    assert!(!bad.exists() && !bad.with_extension("part").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nobody_deletes_a_protected_backup_and_the_old_ones_go() {
    let srv = Server::start(&[]);
    plan(&srv, |p| {
        p["backup_keep"] = 2.into();
        p["space"] = (20u64 << 20).into();
    });
    let mut a = Client::signup(&srv, "a@example.test", "Tower").await;
    a.create_local();
    let nb = a.publish().await;
    let file = a.dir.path().join("b");
    std::fs::write(&file, vec![7u8; 1 << 20]).unwrap();
    let send = || a.acct.send_backup(nb, &file, "N", true, "Tower", quiet());
    let one = send().await.unwrap();
    assert_eq!(http_status(&a.acct.delete_backup(one).await.unwrap_err()), Some(409));
    let all = |l: &[folio_sync::CloudBackup]| l.iter().map(|b| (b.id, b.next_out)).collect::<Vec<_>>();
    let (two, three) = (send().await.unwrap(), send().await.unwrap());
    // Three although the plan keeps two: the oldest is still protected.
    assert_eq!(all(&a.acct.backups().await.unwrap().1), [(three, false), (two, false), (one, false)]);
    let free = |id: Uuid| db(&srv).execute("UPDATE backups SET locked_until = 1 WHERE id = ?1", [id.to_string()]).unwrap();
    free(one);
    free(two);
    assert_eq!(all(&a.acct.backups().await.unwrap().1), [(three, false), (two, true), (one, true)]);
    let four = send().await.unwrap();
    assert_eq!(all(&a.acct.backups().await.unwrap().1), [(four, false), (three, false)]);
    let kept = std::fs::read_dir(srv.dir.path().join("blobs").join("copy").join(a.account.to_string())).unwrap().count();
    assert_eq!(kept, 2, "their files went too");
    free(three);
    a.acct.delete_backup(three).await.unwrap();

    // A fifth of the space is left for the notes.
    std::fs::write(&file, vec![7u8; 16 << 20]).unwrap();
    let e = a.acct.send_backup(nb, &file, "N", true, "Tower", quiet()).await.unwrap_err();
    assert!(matches!(e.downcast_ref::<Rejected>(), Some(Rejected(Reject::QuotaExceeded { .. }))), "{e:#}");

    // Without backups in the plan none goes up; the ones there are still come down.
    plan(&srv, |p| p["backups"] = false.into());
    std::fs::write(&file, b"small").unwrap();
    assert_eq!(http_status(&a.acct.send_backup(nb, &file, "N", true, "Tower", quiet()).await.unwrap_err()), Some(403));
    let (policy, l) = a.acct.backups().await.unwrap();
    assert!(policy.is_none() && a.acct.info().await.unwrap().plan.unwrap().backups.is_none());
    a.acct.fetch_backup(&l[0], &a.dir.path().join("x"), quiet()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_space_is_told_apart_and_made_free() {
    let srv = Server::start(&[]);
    let (a, b, nb, page) = pair(&srv).await;
    let (file, sound) = (random::<{ 80 << 10 }>().to_vec(), random::<{ 200 << 10 }>().to_vec());
    let put = |bytes: &[u8]| a.edit(|s| s.sync_put_attachment(bytes, None, None).unwrap().hash);
    let (f, w) = (put(&file), put(&sound));
    let blk = |kind: &str, url: &str| {
        let mut b = folio_core::Block { id: Uuid::new_v4().to_string(), kind: kind.into(), text: String::new(), depth: 0, checked: None, extra: Default::default() };
        b.extra.insert("url".into(), url.into());
        b
    };
    let (img, met) = (blk("image", &format!("attachments/{f}")), blk("meeting_note", &format!("attachments/{w}")));
    a.edit(|s| {
        s.kv_set("settings.notebook", br#"{"meetingAudio":true}"#).unwrap();
        s.insert_block(&page, None, None, &img).unwrap();
        s.insert_block(&page, None, None, &met).unwrap();
    });
    let refresh = || a.engine.as_ref().unwrap().refresh();
    let mut r = NotebookSpace::default();
    for _ in 0..400 {
        refresh();
        r = report_of(&a.acct.space().await.unwrap(), nb);
        if r.audio > 0 && r.files > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(r.audio >= sound.len() as u64 && r.files >= file.len() as u64 && r.unused == 0 && r.pages > 0, "{r:?}");

    a.edit(|s| s.delete_block(&page, &img.id).unwrap());
    a.edit(|s| s.gc_attachments_at(now_ms(), Duration::ZERO).unwrap());
    for _ in 0..400 {
        refresh();
        r = report_of(&a.acct.space().await.unwrap(), nb);
        if r.unused > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(r.unused, r.files, "{r:?}");
    assert_eq!(b.acct.clean(nb, CleanWhat::Unused).await.unwrap(), r.unused);
    // The recordings, once they are no longer to be sent.
    a.edit(|s| s.kv_set("settings.notebook", br#"{"meetingAudio":false}"#).unwrap());
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(a.acct.clean(nb, CleanWhat::Audio).await.unwrap(), r.audio);
    refresh();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let r = report_of(&a.acct.space().await.unwrap(), nb);
    assert_eq!((r.files, r.audio), (0, 0));
    assert_eq!(a.store().lock().unwrap().read_attachment(&w).unwrap(), sound, "it stays on the device");

    // Only its owner's.
    let other = Client::signup(&srv, "x@example.test", "x").await;
    assert!(other.acct.clean(nb, CleanWhat::History).await.is_err());
    assert!(other.acct.space().await.unwrap().notebooks.is_empty());
}
