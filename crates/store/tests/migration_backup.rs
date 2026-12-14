//! The backup-before-migration hook: called once, before migrating an older notebook; an error leaves the
//! notebook unmigrated and the open fails. (Own test binary: the hook is process-wide.)

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use folio_store::schema::{self, MIGRATIONS};
use folio_store::{Dek, Store, StoreOptions, set_migration_backup_hook};

static CALLS: Mutex<Vec<(i64, i64)>> = Mutex::new(Vec::new());
static FAIL: AtomicBool = AtomicBool::new(false);

fn hook(db: &Path, _dek: Option<&Dek>, from: i64, to: i64) -> anyhow::Result<()> {
    assert!(db.is_file());
    CALLS.lock().unwrap().push((from, to));
    if FAIL.load(Ordering::SeqCst) { anyhow::bail!("no space") } else { Ok(()) }
}

fn old_notebook(path: &Path) {
    let mut c = rusqlite::Connection::open(path).unwrap();
    schema::migrate_with_for_tests(&mut c, &MIGRATIONS[..MIGRATIONS.len() - 1]).unwrap();
}

fn version(path: &Path) -> i64 {
    schema::stored_version(&rusqlite::Connection::open(path).unwrap()).unwrap()
}

#[test]
fn backs_up_once_before_migrating_and_refuses_without_a_copy() {
    set_migration_backup_hook(hook);
    let dir = tempfile::tempdir().unwrap();
    let latest = schema::latest_version();

    // A new notebook is not backed up.
    let fresh = dir.path().join("new.db");
    drop(Store::open_or_create(&fresh, StoreOptions::default()).unwrap());
    assert!(CALLS.lock().unwrap().is_empty());

    // The copy fails: the open fails and nothing is migrated.
    let a = dir.path().join("a.db");
    old_notebook(&a);
    FAIL.store(true, Ordering::SeqCst);
    assert!(Store::open(&a, StoreOptions::default()).is_err());
    assert_eq!(version(&a), latest - 1);

    // The copy works: migrated, and a second open does not copy again.
    FAIL.store(false, Ordering::SeqCst);
    CALLS.lock().unwrap().clear();
    drop(Store::open(&a, StoreOptions::default()).unwrap());
    drop(Store::open(&a, StoreOptions::default()).unwrap());
    assert_eq!(*CALLS.lock().unwrap(), vec![(latest - 1, latest)]);
    assert_eq!(version(&a), latest);
}
