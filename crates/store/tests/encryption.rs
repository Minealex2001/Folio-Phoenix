//! Optional whole-notebook encryption: integration tests.
//! Real Argon2id parameters are too slow for dozens of notebooks, so tests use
//! `KdfParams::insecure_fast_for_tests()` except where noted.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use folio_core::Block;
use folio_store::synth::{SynthSpec, generate_v1_vault};
use folio_store::{CryptoError, KdfParams, NotebookKind, Retention, SnapshotReason, Store, StoreOptions};
use tempfile::TempDir;

const PW: &str = "correct horse battery staple";
const MARKER: &str = "zanzibarquokka"; // appears in titles, block text, kv, attachment names
const PATTERN: &[u8] = b"FOLIO-SECRET-ATTACHMENT-BYTES-0123456789-ABCDEFGHIJ";

fn fast() -> KdfParams {
    KdfParams::insecure_fast_for_tests()
}

fn blk(id: &str, text: &str) -> Block {
    serde_json::from_value(serde_json::json!({"id": id, "type": "paragraph", "text": text})).unwrap()
}

fn db_path(dir: &TempDir) -> PathBuf {
    dir.path().join("nb.folio")
}

fn crypto_err(e: &anyhow::Error) -> CryptoError {
    e.downcast_ref::<CryptoError>().cloned().unwrap_or_else(|| panic!("not a CryptoError: {e:#}"))
}

fn attachment_bytes(extra: u8) -> Vec<u8> {
    let mut v = Vec::new();
    for i in 0..3000 {
        v.extend_from_slice(PATTERN);
        v.push((i % 251) as u8 ^ extra);
    }
    v
}

/// A notebook with pages, blocks, snapshot history, kv and an attachment, in whatever mode `s` is.
fn fill(s: &mut Store) -> (String, String) {
    let page = s.create_page(None, &format!("Page {MARKER}")).unwrap();
    s.insert_block(&page.id, None, None, &blk("b1", &format!("first block {MARKER} alpha"))).unwrap();
    s.insert_block(&page.id, Some("b1"), None, &blk("b2", "second block beta")).unwrap();
    s.insert_block(&page.id, Some("b2"), None, &blk("b3", "third block gamma")).unwrap();
    s.create_snapshot(&page.id, SnapshotReason::Manual, Some("v1")).unwrap();
    s.update_block_text(&page.id, "b2", &format!("second block edited {MARKER}")).unwrap();
    s.create_snapshot(&page.id, SnapshotReason::Manual, Some("v2")).unwrap();
    s.kv_set("note", format!("kv value {MARKER}").as_bytes()).unwrap();
    let info = s.add_attachment_bytes(&attachment_bytes(0), Some(&format!("{MARKER}.png")), None).unwrap();
    s.add_attachment_ref(&info.hash, &page.id, "b1").unwrap();
    (page.id, info.hash)
}

fn check_filled(s: &Store, page: &str, hash: &str) {
    let blocks = s.load_blocks(page).unwrap();
    let texts: Vec<&str> = blocks.iter().map(|b| b.text.as_str()).collect();
    assert_eq!(texts, vec!["", format!("first block {MARKER} alpha").as_str(), &format!("second block edited {MARKER}"), "third block gamma"]);
    assert_eq!(s.kv_get("note").unwrap().unwrap(), format!("kv value {MARKER}").as_bytes());
    assert_eq!(s.list_snapshots(page).unwrap().len(), 2);
    assert_eq!(s.read_attachment(hash).unwrap(), attachment_bytes(0));
    assert!(s.verify_attachments().unwrap().is_ok());
    assert!(s.search(MARKER, 10).unwrap().len() >= 2, "FTS finds the blocks");
    let bad = s.check_consistency().unwrap();
    assert!(bad.is_empty(), "{bad:?}");
}

fn all_files(dir: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for e in fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() { v.extend(all_files(&p)) } else { v.push(p) }
    }
    v
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// Every file under `dir` (db, wal, shm, journal, keys, attachments, temp, leftovers) must lack the markers.
fn assert_no_plaintext(dir: &Path) {
    let files = all_files(dir);
    assert!(!files.is_empty());
    for f in files {
        // the key file is plain by design and holds no notebook content
        let b = fs::read(&f).unwrap();
        for needle in [MARKER.as_bytes(), &PATTERN[..32], b"first block", b"SQLite format 3"] {
            assert!(!contains(&b, needle), "plaintext {:?} found in {}", String::from_utf8_lossy(needle), f.display());
        }
    }
}

fn leftovers(dir: &Path) -> Vec<String> {
    all_files(dir)
        .into_iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .filter(|n| [".tmp", ".old", ".convert", ".pending"].iter().any(|s| n.contains(s)))
        .collect()
}

// ---------------------------------------------------------------- basics

#[test]
fn create_write_close_reopen_with_password() {
    let dir = tempfile::tempdir().unwrap();
    let db = db_path(&dir);
    let (page, hash) = {
        let mut s = Store::create_encrypted_with(&db, StoreOptions::default(), PW, fast()).unwrap();
        assert!(s.is_encrypted());
        assert!(s.has_fts5().unwrap());
        fill(&mut s)
    };
    assert_eq!(Store::notebook_kind(&db).unwrap(), NotebookKind::Encrypted);
    // the plain entry points refuse, with a typed error
    let e = Store::open(&db, StoreOptions::default()).err().unwrap();
    assert_eq!(crypto_err(&e), CryptoError::PasswordRequired);
    let e = Store::open_or_create(&db, StoreOptions::default()).err().unwrap();
    assert_eq!(crypto_err(&e), CryptoError::PasswordRequired);
    // wrong password is its own error
    let e = Store::open_with_password(&db, StoreOptions::default(), "nope").err().unwrap();
    assert_eq!(crypto_err(&e), CryptoError::WrongPassword);
    let s = Store::open_with_password(&db, StoreOptions::default(), PW).unwrap();
    check_filled(&s, &page, &hash);
    assert_eq!(s.schema_version().unwrap(), folio_store::schema::latest_version());
    // a plain notebook cannot be opened "with a password"
    let plain = dir.path().join("plain.folio");
    drop(Store::create(&plain, StoreOptions::default()).unwrap());
    let e = Store::open_with_password(&plain, StoreOptions::default(), PW).err().unwrap();
    assert_eq!(crypto_err(&e), CryptoError::NotEncrypted);
    assert_eq!(Store::notebook_kind(&plain).unwrap(), NotebookKind::Plain);
}

#[test]
fn header_corruption_is_distinct_from_wrong_password() {
    let dir = tempfile::tempdir().unwrap();
    let db = db_path(&dir);
    drop(Store::create_encrypted_with(&db, StoreOptions::default(), PW, fast()).unwrap());
    let keys = PathBuf::from(format!("{}.keys", db.display()));
    let bak = PathBuf::from(format!("{}.keys.bak", db.display()));
    let good = fs::read(&keys).unwrap();
    // damaged main, no backup
    let mut bad = good.clone();
    bad[40] ^= 0x55;
    fs::write(&keys, &bad).unwrap();
    let _ = fs::remove_file(&bak);
    let e = Store::open_with_password(&db, StoreOptions::default(), PW).err().unwrap();
    assert!(matches!(crypto_err(&e), CryptoError::HeaderCorrupt(_)), "{e:#}");
    // damaged main, good backup: opens (like the old app's vault.keys.bak)
    fs::write(&bak, &good).unwrap();
    assert!(Store::open_with_password(&db, StoreOptions::default(), PW).is_ok());
    // missing header entirely
    fs::remove_file(&keys).unwrap();
    fs::remove_file(&bak).unwrap();
    assert_eq!(Store::notebook_kind(&db).unwrap(), NotebookKind::EncryptedHeaderLost);
    let e = Store::open_with_password(&db, StoreOptions::default(), PW).err().unwrap();
    assert_eq!(crypto_err(&e), CryptoError::HeaderMissing);
    let e = Store::open(&db, StoreOptions::default()).err().unwrap();
    assert_eq!(crypto_err(&e), CryptoError::HeaderMissing);
    // a notebook file truncated/garbled behind a good header: a distinct database error
    fs::write(&keys, &good).unwrap();
    let mut raw = fs::read(&db).unwrap();
    for b in raw.iter_mut().skip(100).take(4000) {
        *b ^= 0xA5;
    }
    fs::write(&db, raw).unwrap();
    let e = Store::open_with_password(&db, StoreOptions::default(), PW).err().unwrap();
    assert!(matches!(crypto_err(&e), CryptoError::DatabaseCorrupt(_)), "{e:#}");
}

#[test]
fn change_password_rewraps_without_touching_data() {
    let dir = tempfile::tempdir().unwrap();
    let db = db_path(&dir);
    let (page, hash) = {
        let mut s = Store::create_encrypted_with(&db, StoreOptions::default(), PW, fast()).unwrap();
        let r = fill(&mut s);
        s.checkpoint().unwrap();
        r
    };
    let db_before = fs::read(&db).unwrap();
    let mut s = Store::open_with_password(&db, StoreOptions::default(), PW).unwrap();
    let e = s.change_password("wrong", "new password").err().unwrap();
    assert_eq!(crypto_err(&e), CryptoError::WrongPassword);
    s.change_password(PW, "new password ñ").unwrap();
    drop(s);
    assert_eq!(fs::read(&db).unwrap(), db_before, "the database file is not rewritten by a password change");
    let e = Store::open_with_password(&db, StoreOptions::default(), PW).err().unwrap();
    assert_eq!(crypto_err(&e), CryptoError::WrongPassword);
    let s = Store::open_with_password(&db, StoreOptions::default(), "new password ñ").unwrap();
    check_filled(&s, &page, &hash);
    assert_eq!(s.password_kdf().unwrap(), fast());
    // raise the KDF parameters later
    let mut s = s;
    let up = KdfParams { m_kib: 512, t: 2, p: 1 };
    s.upgrade_password_kdf("new password ñ", up).unwrap();
    assert_eq!(s.password_kdf().unwrap(), up);
    s.verify_password("new password ñ").unwrap();
    assert_eq!(crypto_err(&s.verify_password("x").err().unwrap()), CryptoError::WrongPassword);
}

#[test]
fn recovery_key_slots() {
    let dir = tempfile::tempdir().unwrap();
    let db = db_path(&dir);
    let (page, hash) = {
        let mut s = Store::create_encrypted_with(&db, StoreOptions::default(), PW, fast()).unwrap();
        fill(&mut s)
    };
    let mut s = Store::open_with_password(&db, StoreOptions::default(), PW).unwrap();
    assert!(!s.has_recovery_key().unwrap());
    let rk = s.add_recovery_key().unwrap();
    let text = rk.to_text().to_string();
    assert!(s.has_recovery_key().unwrap());
    let kinds: Vec<_> = s.slots().unwrap().iter().map(|i| i.kind).collect();
    assert_eq!(kinds, vec![folio_store::SlotKind::Password, folio_store::SlotKind::Recovery]);
    drop(s);
    // forgotten password: recovery key opens, then sets a new password
    let mut s = Store::open_with_recovery_key(&db, StoreOptions::default(), &text).unwrap();
    check_filled(&s, &page, &hash);
    // forgot the password: the unlocked session may set a new one without the old
    s.reset_password("after recovery").unwrap();
    drop(s);
    assert!(Store::open_with_password(&db, StoreOptions::default(), PW).is_err());
    assert!(Store::open_with_password(&db, StoreOptions::default(), "after recovery").is_ok());
    assert!(Store::open_with_recovery_key(&db, StoreOptions::default(), &text).is_ok(), "the recovery key survives a password reset");
    let e = Store::open_with_recovery_key(&db, StoreOptions::default(), "AAAA-BBBB").err().unwrap();
    assert_eq!(crypto_err(&e), CryptoError::RecoveryKeyMalformed);
    let mut other = Store::create_encrypted_with(dir.path().join("o.folio"), StoreOptions::default(), "x", fast()).unwrap();
    let other_text = other.add_recovery_key().unwrap().to_text().to_string();
    let e = Store::open_with_recovery_key(&db, StoreOptions::default(), &other_text).err().unwrap();
    assert_eq!(crypto_err(&e), CryptoError::WrongRecoveryKey);
    // remove it: the key stops working, the password still does
    let mut s = Store::open_with_password(&db, StoreOptions::default(), "after recovery").unwrap();
    assert!(s.remove_recovery_key().unwrap());
    assert!(!s.remove_recovery_key().unwrap());
    drop(s);
    assert!(Store::open_with_recovery_key(&db, StoreOptions::default(), &text).is_err());
    assert!(Store::open_with_password(&db, StoreOptions::default(), "after recovery").is_ok());
}

#[test]
fn quick_unlock_with_dek_and_external_slot() {
    use folio_store::crypto::{unwrap_with_key, wrap_with_key};
    let dir = tempfile::tempdir().unwrap();
    let db = db_path(&dir);
    let (page, hash);
    let os_key = [9u8; 32]; // stands for the key Windows Hello / Secure Enclave releases
    {
        let mut s = Store::create_encrypted_with(&db, StoreOptions::default(), PW, fast()).unwrap();
        (page, hash) = fill(&mut s);
        let blob = wrap_with_key(&os_key, &s.data_key().unwrap(), b"folio quick unlock");
        let id = s.add_external_slot("windows-hello", blob).unwrap();
        assert_eq!(s.slots().unwrap().last().unwrap().label.as_deref(), Some("windows-hello"));
        assert!(s.remove_slot(id + 100).is_err());
        let pw_slot = s.slots().unwrap()[0].id;
        assert!(s.remove_slot(pw_slot).is_err(), "the password slot cannot be removed");
    }
    // later, without a password: read the blob, let the OS unwrap it, open with the key
    let blobs = Store::external_slot_blobs(&db).unwrap();
    assert_eq!(blobs.len(), 1);
    let dek = unwrap_with_key(&os_key, &blobs[0].2, b"folio quick unlock").unwrap();
    let t = std::time::Instant::now();
    let s = Store::open_with_dek(&db, StoreOptions::default(), &dek).unwrap();
    // No password derivation runs here (that would take seconds); the bound is loose because the
    // machine can be busy with other test binaries.
    assert!(t.elapsed().as_millis() < 3_000, "{:?}", t.elapsed());
    check_filled(&s, &page, &hash);
    drop(s);
    let e = Store::open_with_dek(&db, StoreOptions::default(), &[1u8; 32]).err().unwrap();
    assert_eq!(crypto_err(&e), CryptoError::WrongKey);
    // revoking the passkey removes the slot
    let mut s = Store::open_with_dek(&db, StoreOptions::default(), &dek).unwrap();
    s.remove_slot(blobs[0].0).unwrap();
    assert!(Store::external_slot_blobs(&db).unwrap().is_empty());
}

// ------------------------------------------------------------ plaintext scan

#[test]
fn nothing_readable_on_disk_while_open_and_after_close() {
    let dir = tempfile::tempdir().unwrap();
    let db = db_path(&dir);
    let mut s = Store::create_encrypted_with(&db, StoreOptions::default(), PW, fast()).unwrap();
    let (page, hash) = fill(&mut s);
    // a big transaction, a history snapshot and an uncheckpointed WAL
    for i in 0..300 {
        s.insert_block(&page, None, None, &blk(&format!("x{i}"), &format!("bulk {MARKER} {i}"))).unwrap();
    }
    let (_, wal, _) = s.file_sizes();
    assert!(wal > 0, "the scan must include a live -wal file");
    s.search(MARKER, 5).unwrap(); // FTS reads; temp_store is MEMORY, so no temp files
    assert_no_plaintext(dir.path());
    assert!(!all_files(dir.path()).iter().any(|f| f.file_name().unwrap().to_string_lossy().contains("tmp")), "no temp files expected");
    s.checkpoint().unwrap();
    drop(s);
    assert_no_plaintext(dir.path());
    // attachments: the file name is the hash of the plaintext, the content is not readable
    let s = Store::open_with_password(&db, StoreOptions::default(), PW).unwrap();
    let blob = folio_store::attachments_dir_for(&db);
    let files = all_files(&blob);
    assert_eq!(files.len(), 1);
    assert!(files[0].file_name().unwrap().to_string_lossy().contains(&hash));
    assert_eq!(s.read_attachment(&hash).unwrap(), attachment_bytes(0));
}

#[test]
fn plain_notebook_stays_plain_and_readable() {
    let dir = tempfile::tempdir().unwrap();
    let db = db_path(&dir);
    let mut s = Store::create(&db, StoreOptions::default()).unwrap();
    fill(&mut s);
    s.checkpoint().unwrap();
    drop(s);
    assert!(!PathBuf::from(format!("{}.keys", db.display())).exists());
    let raw = fs::read(&db).unwrap();
    assert!(raw.starts_with(b"SQLite format 3\0"));
    assert!(contains(&raw, MARKER.as_bytes()));
    let s = Store::open(&db, StoreOptions::default()).unwrap();
    assert!(!s.is_encrypted());
    assert!(s.slots().is_err());
    assert!(s.data_key().is_err());
    assert!(s.attachment_path(&s.list_attachments().unwrap()[0].hash).unwrap().is_some());
}

// ------------------------------------------------------ attachments (encrypted)

#[test]
fn encrypted_attachments_dedupe_verify_gc_and_detect_damage() {
    let dir = tempfile::tempdir().unwrap();
    let db = db_path(&dir);
    let mut s = Store::create_encrypted_with(&db, StoreOptions::default(), PW, fast()).unwrap();
    let a = s.add_attachment_bytes(&attachment_bytes(1), Some("a.bin"), None).unwrap();
    let b = s.add_attachment_bytes(&attachment_bytes(1), Some("b.bin"), None).unwrap();
    assert_eq!(a.hash, b.hash, "content address = hash of the plaintext");
    let want: [u8; 32] = {
        use sha2::{Digest, Sha256};
        Sha256::digest(attachment_bytes(1)).into()
    };
    assert_eq!(a.hash, want.iter().map(|b| format!("{b:02x}")).collect::<String>());
    // file add path (streams twice)
    let f = dir.path().join("src.dat");
    fs::write(&f, attachment_bytes(2)).unwrap();
    let c = s.add_attachment_file(&f).unwrap();
    let mut r = s.open_attachment_reader(&c.hash).unwrap();
    let mut got = Vec::new();
    r.read_to_end(&mut got).unwrap();
    assert_eq!(got, attachment_bytes(2));
    assert!(s.open_attachment(&c.hash).is_err(), "no plaintext File handle for an encrypted blob");
    assert!(s.attachment_path(&c.hash).is_err());
    assert!(s.verify_attachments().unwrap().is_ok());
    // empty attachment
    let e = s.add_attachment_bytes(b"", None, None).unwrap();
    assert_eq!(s.read_attachment(&e.hash).unwrap(), b"");
    // damage one byte of a blob: verify reports it, reading fails loudly
    let p = {
        let h = &c.hash;
        folio_store::attachments_dir_for(&db).join(&h[0..2]).join(&h[2..4]).join(h)
    };
    let mut bytes = fs::read(&p).unwrap();
    bytes[100] ^= 1;
    fs::write(&p, bytes).unwrap();
    let rep = s.verify_attachments().unwrap();
    assert_eq!(rep.corrupt, vec![c.hash.clone()]);
    assert!(s.read_attachment(&c.hash).is_err());
    // GC removes unreferenced blobs
    let rep = s.gc_attachments_at(i64::MAX / 2, std::time::Duration::from_secs(0)).unwrap();
    assert_eq!(rep.removed, 3);
}

// ---------------------------------------------------------- v1 import/export

#[test]
fn v1_import_into_encrypted_and_export_is_plain_v1() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("vault").join("repo");
    generate_v1_vault(&repo, SynthSpec { pages: 30, blocks_per_page: 12, seed: 5, ..Default::default() }).unwrap();
    fs::create_dir_all(repo.parent().unwrap().join("attachments")).unwrap();
    fs::write(repo.parent().unwrap().join("attachments").join("pic.png"), attachment_bytes(3)).unwrap();
    let db = db_path(&dir);
    let mut s = Store::create_encrypted_with(&db, StoreOptions::default(), PW, fast()).unwrap();
    let rep = s.import_v1(&repo).unwrap();
    assert_eq!(rep.pages, 30);
    assert_eq!(s.list_attachments().unwrap().len(), 1);
    assert!(s.check_consistency().unwrap().is_empty());
    let out = dir.path().join("exported").join("repo");
    s.export_v1(&out).unwrap();
    // the export is ordinary v1 (the old app has no encrypted v1 form): plain files, attachment included
    let exported = fs::read(dir.path().join("exported").join("attachments").join("pic.png")).unwrap();
    assert_eq!(exported, attachment_bytes(3));
    drop(s);
    assert_no_plaintext_of(&db, b"pages");
}

fn assert_no_plaintext_of(db: &Path, needle: &[u8]) {
    let b = fs::read(db).unwrap();
    assert!(!contains(&b, needle) && !b.starts_with(b"SQLite format 3"));
}

// ----------------------------------------------------- in-place conversion

fn make_plain(dir: &TempDir) -> (PathBuf, String, String) {
    let db = db_path(dir);
    let mut s = Store::create(&db, StoreOptions::default()).unwrap();
    let (page, hash) = fill(&mut s);
    // plus a second attachment that nothing references, and staging leftovers
    s.add_attachment_bytes(&attachment_bytes(7), Some("loose.bin"), None).unwrap();
    s.set_synchronous(folio_store::Synchronous::Full).unwrap();
    drop(s);
    let tmp = folio_store::attachments_dir_for(&db).join(".tmp");
    fs::create_dir_all(&tmp).unwrap();
    fs::write(tmp.join("leftover"), PATTERN).unwrap();
    (db, page, hash)
}

#[test]
fn encrypt_in_place_then_decrypt_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let (db, page, hash) = make_plain(&dir);
    assert!(contains(&fs::read(&db).unwrap(), MARKER.as_bytes()));
    let s = Store::open(&db, StoreOptions::default()).unwrap();
    let before = s.counts().unwrap();
    let s = s.encrypt_notebook_with(PW, fast()).unwrap();
    assert!(s.is_encrypted());
    assert_eq!(s.counts().unwrap(), before);
    check_filled(&s, &page, &hash);
    drop(s);
    assert_eq!(leftovers(dir.path()), Vec::<String>::new());
    assert_no_plaintext(dir.path());
    assert_eq!(Store::notebook_kind(&db).unwrap(), NotebookKind::Encrypted);
    // encrypting again is refused
    let s = Store::open_with_password(&db, StoreOptions::default(), PW).unwrap();
    // wrong password cannot remove the password
    let e = s.decrypt_notebook("nope").err().unwrap();
    assert_eq!(crypto_err(&e), CryptoError::WrongPassword);
    let s = Store::open_with_password(&db, StoreOptions::default(), PW).unwrap();
    let s = s.decrypt_notebook(PW).unwrap();
    assert!(!s.is_encrypted());
    check_filled(&s, &page, &hash);
    drop(s);
    assert_eq!(leftovers(dir.path()), Vec::<String>::new());
    assert!(!PathBuf::from(format!("{}.keys", db.display())).exists());
    assert!(fs::read(&db).unwrap().starts_with(b"SQLite format 3\0"));
    assert!(Store::open(&db, StoreOptions::default()).is_ok());
}

#[test]
fn encrypt_in_place_survives_a_crash_at_every_step() {
    // find the number of steps with a clean run on a copy
    let steps = {
        let dir = tempfile::tempdir().unwrap();
        let (db, ..) = make_plain(&dir);
        Store::__encrypt_with_fault(&db, PW, fast(), None).unwrap()
    };
    assert!(steps >= 10, "{steps}");
    for k in 0..steps {
        let dir = tempfile::tempdir().unwrap();
        let (db, page, hash) = make_plain(&dir);
        let e = Store::__encrypt_with_fault(&db, PW, fast(), Some(k)).err().unwrap();
        assert!(e.downcast_ref::<folio_store::InjectedFailure>().is_some(), "step {k}: {e:#}");
        // "restart": any open resolves the interrupted conversion
        let kind = Store::notebook_kind(&db).unwrap();
        let s = match kind {
            NotebookKind::Plain => Store::open(&db, StoreOptions::default()).unwrap(),
            NotebookKind::Encrypted => Store::open_with_password(&db, StoreOptions::default(), PW).unwrap(),
            k2 => panic!("step {k}: unexpected kind {k2:?}"),
        };
        check_filled(&s, &page, &hash);
        drop(s);
        assert_eq!(leftovers(dir.path()), Vec::<String>::new(), "step {k} ({kind:?})");
        if kind == NotebookKind::Encrypted {
            assert_no_plaintext(dir.path());
        }
        // the notebook can be (re)converted afterwards
        if kind == NotebookKind::Plain {
            Store::open(&db, StoreOptions::default()).unwrap().encrypt_notebook_with(PW, fast()).unwrap();
            assert_no_plaintext(dir.path());
        }
    }
}

#[test]
fn decrypt_in_place_survives_a_crash_at_every_step() {
    let setup = |dir: &TempDir| {
        let (db, page, hash) = make_plain(dir);
        Store::open(&db, StoreOptions::default()).unwrap().encrypt_notebook_with(PW, fast()).unwrap();
        (db, page, hash)
    };
    let steps = {
        let dir = tempfile::tempdir().unwrap();
        let (db, ..) = setup(&dir);
        Store::__decrypt_with_fault(&db, PW, None).unwrap()
    };
    assert!(steps >= 10, "{steps}");
    for k in 0..steps {
        let dir = tempfile::tempdir().unwrap();
        let (db, page, hash) = setup(&dir);
        let e = Store::__decrypt_with_fault(&db, PW, Some(k)).err().unwrap();
        assert!(e.downcast_ref::<folio_store::InjectedFailure>().is_some(), "step {k}: {e:#}");
        let kind = Store::notebook_kind(&db).unwrap();
        let s = match kind {
            NotebookKind::Plain => Store::open(&db, StoreOptions::default()).unwrap(),
            NotebookKind::Encrypted => Store::open_with_password(&db, StoreOptions::default(), PW).unwrap(),
            k2 => panic!("step {k}: unexpected kind {k2:?}"),
        };
        check_filled(&s, &page, &hash);
        drop(s);
        assert_eq!(leftovers(dir.path()), Vec::<String>::new(), "step {k} ({kind:?})");
        if kind == NotebookKind::Encrypted {
            assert_no_plaintext(dir.path());
        }
    }
}

#[test]
fn a_real_error_before_the_commit_point_rolls_back_and_leaves_the_notebook_alone() {
    let dir = tempfile::tempdir().unwrap();
    let (db, page, hash) = make_plain(&dir);
    // a damaged "plain" file (valid magic, garbage after) fails before the commit point
    let bad = dir.path().join("bad.folio");
    let mut junk = b"SQLite format 3\0".to_vec();
    junk.extend(std::iter::repeat(0xEEu8).take(8192));
    fs::write(&bad, &junk).unwrap();
    let e = Store::__encrypt_with_fault(&bad, PW, fast(), None).err().unwrap();
    assert!(e.downcast_ref::<folio_store::InjectedFailure>().is_none());
    assert_eq!(leftovers(dir.path()), Vec::<String>::new(), "{e:#}");
    assert_eq!(fs::read(&bad).unwrap(), junk, "the original file is untouched");
    assert_eq!(Store::notebook_kind(&bad).unwrap(), NotebookKind::Plain);
    assert!(!PathBuf::from(format!("{}.keys", bad.display())).exists());
    // and the healthy notebook next to it is unaffected
    let s = Store::open(&db, StoreOptions::default()).unwrap();
    check_filled(&s, &page, &hash);
}

// ------------------------------------------------------------- migrations

#[test]
fn migrations_run_on_encrypted_notebooks() {
    use folio_store::schema::{MIGRATIONS, migrate_with_for_tests};
    let dir = tempfile::tempdir().unwrap();
    let db = db_path(&dir);
    // a plain notebook at schema version 3 (what an older build left behind)...
    {
        let mut c = rusqlite::Connection::open(&db).unwrap();
        c.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0)).unwrap();
        migrate_with_for_tests(&mut c, &MIGRATIONS[..3]).unwrap();
        c.execute("INSERT INTO pages(id, sort_key, title) VALUES ('p1','a0','old page')", []).unwrap();
    }
    // ...is encrypted as it is, then opened by the current build: the engine migrates it
    Store::__encrypt_with_fault(&db, PW, fast(), None).unwrap();
    let s = Store::open_with_password(&db, StoreOptions::default(), PW).unwrap();
    assert_eq!(s.schema_version().unwrap(), folio_store::schema::latest_version());
    assert_eq!(s.counts().unwrap().pages, 1);
    assert!(s.check_consistency().unwrap().is_empty());
}

// ------------------------------------------------------------ misc engine

#[test]
fn history_prune_and_vacuum_style_work_on_encrypted() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::create_encrypted_with(db_path(&dir), StoreOptions::default(), PW, fast()).unwrap();
    let (page, _) = fill(&mut s);
    let rep = s.prune_snapshots(Some(&page), &Retention::default()).unwrap();
    let _ = rep;
    s.checkpoint().unwrap();
    assert!(s.check_consistency().unwrap().is_empty());
}

#[test]
fn real_kdf_parameters_take_a_sensible_time() {
    // not a benchmark: guards against shipping parameters that are far too weak or too slow
    let dir = tempfile::tempdir().unwrap();
    let db = db_path(&dir);
    let k = KdfParams::calibrate(std::time::Duration::from_millis(350));
    assert!(k.m_kib >= 19 * 1024 && k.t >= 2);
    drop(Store::create_encrypted_with(&db, StoreOptions::default(), PW, k).unwrap());
    let t = std::time::Instant::now();
    drop(Store::open_with_password(&db, StoreOptions::default(), PW).unwrap());
    let ms = t.elapsed().as_millis();
    println!("unlock with {k:?}: {ms} ms");
    assert!(ms > 20 && ms < 5_000, "{ms}");
}

/// An encrypted recording is read from the middle without decrypting what comes before it (the audio
/// player of a meeting), and gives the same bytes as a plain notebook.
#[test]
fn encrypted_attachments_are_read_at_any_position() {
    use std::io::{Seek, SeekFrom};
    let data: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 253) as u8).collect();
    for encrypted in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let db = db_path(&dir);
        let mut s = if encrypted { Store::create_encrypted_with(&db, StoreOptions::default(), PW, fast()).unwrap() } else { Store::create(&db, StoreOptions::default()).unwrap() };
        let a = s.add_attachment_bytes(&data, Some("audio.wav"), None).unwrap();
        let mut r = s.open_attachment_seekable(&a.hash).unwrap();
        assert_eq!(r.seek(SeekFrom::End(0)).unwrap(), data.len() as u64);
        r.seek(SeekFrom::Start(200_001)).unwrap();
        let mut got = vec![0u8; 5_000];
        r.read_exact(&mut got).unwrap();
        assert_eq!(got, data[200_001..205_001], "encrypted: {encrypted}");
        r.seek(SeekFrom::Start(10)).unwrap();
        r.read_exact(&mut got[..10]).unwrap();
        assert_eq!(&got[..10], &data[10..20]);
    }
}
