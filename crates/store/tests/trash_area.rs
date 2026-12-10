//! The trash as a user-facing area: list, restore (parent alive or gone), delete for good, empty.

use folio_store::{SnapshotReason, Store, StoreOptions};
use tempfile::TempDir;

fn new_store(dir: &TempDir) -> Store {
    Store::create(dir.path().join("nb.folio"), StoreOptions::default()).unwrap()
}

#[test]
fn list_restore_to_parent_or_root() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let a = s.create_page(None, "Alpha").unwrap().id;
    let b = s.create_page(Some(&a), "Beta").unwrap().id;
    let c = s.create_page(Some(&b), "Gamma").unwrap().id;
    let d = s.create_page(None, "Delta").unwrap().id;
    assert_eq!(s.count_trashed_roots().unwrap(), 0);

    // trash a child subtree (b + c), then the whole parent a later
    s.trash_page(&b).unwrap();
    let list = s.list_trashed_pages().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].id.as_str(), list[0].child_count), (b.as_str(), 1));
    assert_eq!(list[0].parent_title.as_deref(), Some("Alpha"));
    assert!(list[0].trashed_at_ms.is_some());
    assert_eq!(s.count_trashed_roots().unwrap(), 1);

    // restoring goes back under the live parent, with its subtree
    let r = s.restore_trashed_page(&b).unwrap();
    assert!(!r.to_root);
    assert_eq!(r.parent_title.as_deref(), Some("Alpha"));
    assert_eq!(r.ids.len(), 2);
    assert_eq!(s.count_trashed_roots().unwrap(), 0);
    let tree = s.page_tree().unwrap();
    assert_eq!(tree.iter().find(|e| e.meta.id == c).unwrap().depth, 2);
    assert!(s.restore_trashed_page(&b).is_err(), "a live page is not in the trash");

    // trash b, then a: b's parent is trashed too, so b is its own entry (other stamp)
    s.trash_page(&b).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    s.trash_page(&a).unwrap();
    let list = s.list_trashed_pages().unwrap();
    assert_eq!(list.len(), 2, "{list:?}");
    assert_eq!(s.count_trashed_roots().unwrap(), 2);
    // restoring b while a is still trashed: its parent is not available, so it goes to the root
    let r = s.restore_trashed_page(&b).unwrap();
    assert!(r.to_root);
    assert_eq!(r.parent_title, None);
    let tree = s.page_tree().unwrap();
    assert_eq!(tree.iter().find(|e| e.meta.id == b).unwrap().depth, 0);
    assert_eq!(tree.iter().find(|e| e.meta.id == c).unwrap().depth, 1);
    // a root page returns to the root without being flagged
    let r = s.restore_trashed_page(&a).unwrap();
    assert!(!r.to_root);
    assert_eq!(r.parent_id, None);
    assert!(s.check_consistency().unwrap().is_empty());
    let _ = d;
}

#[test]
fn restore_when_the_parent_was_purged() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let a = s.create_page(None, "Alpha").unwrap().id;
    let b = s.create_page(Some(&a), "Beta").unwrap().id;
    s.trash_page(&b).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5)); // a different stamp
    s.trash_page(&a).unwrap(); // a alone now (b is already trashed)
    s.purge_trashed_page(&a).unwrap();
    let r = s.restore_trashed_page(&b).unwrap();
    assert!(r.to_root, "the parent no longer exists");
    assert_eq!(s.page_tree().unwrap().len(), 1);
}

#[test]
fn purge_one_and_empty() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let a = s.create_page(None, "Alpha").unwrap().id;
    let b = s.create_page(Some(&a), "Beta").unwrap().id;
    let keep = s.create_page(None, "Keep").unwrap().id;
    let x = s.create_page(None, "X").unwrap().id;
    s.create_snapshot(&b, SnapshotReason::Manual, None).unwrap();
    s.trash_page(&a).unwrap();
    s.trash_page(&x).unwrap();
    assert!(s.purge_trashed_page(&keep).is_err(), "live pages are never purged here");
    let rep = s.purge_trashed_page(&a).unwrap();
    assert_eq!((rep.pages, rep.snapshots), (2, 1));
    assert!(s.list_snapshots(&b).unwrap().is_empty());
    assert_eq!(s.count_trashed_roots().unwrap(), 1);
    let rep = s.empty_trash().unwrap();
    assert_eq!(rep.pages, 1);
    assert_eq!(s.counts().unwrap().pages, 1);
    assert_eq!(s.empty_trash().unwrap().pages, 0);
    assert!(s.check_consistency().unwrap().is_empty());
}

#[test]
fn snapshot_edit_restore_undo_restore() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let p = s.create_page(None, "Doc").unwrap().id;
    let b0 = format!("{p}_b0");
    s.update_block_text(&p, &b0, "version one").unwrap();
    let snap = s.create_snapshot(&p, SnapshotReason::Manual, Some("v1")).unwrap();
    s.update_block_text(&p, &b0, "version two").unwrap();
    s.rename_page(&p, "Doc 2").unwrap();
    let rep = s.restore_snapshot(snap.id).unwrap();
    assert_eq!(s.load_blocks(&p).unwrap()[0].text, "version one");
    assert_eq!(s.page_tree().unwrap()[0].meta.title, "Doc");
    // undo: restore the before-restore snapshot
    s.restore_snapshot(rep.before.id).unwrap();
    assert_eq!(s.load_blocks(&p).unwrap()[0].text, "version two");
    assert_eq!(s.page_tree().unwrap()[0].meta.title, "Doc 2");
    assert!(s.check_consistency().unwrap().is_empty());
}
