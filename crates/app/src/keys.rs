//! Data keys of the notebooks that are unlocked right now, and every store operation that
//! involves a secret (unlock, change password, encrypt, decrypt, recovery key). No GPUI types:
//! all of it is meant to run on a background thread.
//!
//! A password is only ever an argument of these functions; it is never stored or logged. The
//! data key (DEK) lives in a process-wide registry as a zeroizing buffer so that every short-lived
//! read connection of the app can reopen the notebook without running Argon2 again
//! (`Store::open_with_dek`). Locking a notebook removes its key (`forget`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use web_time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use folio_store::{CryptoError, Dek, LockoutPolicy, LockoutStore, NotebookKind, RecoveryKey, SlotKind, Store, StoreOptions, Synchronous};

static KEYS: Mutex<Option<HashMap<PathBuf, Dek>>> = Mutex::new(None);

/// How long the clipboard keeps a copied recovery key before the app clears it.
pub const CLIPBOARD_CLEAR_AFTER: web_time::Duration = web_time::Duration::from_secs(60);

fn with_keys<T>(f: impl FnOnce(&mut HashMap<PathBuf, Dek>) -> T) -> T {
    let mut g = KEYS.lock().unwrap_or_else(|p| p.into_inner());
    f(g.get_or_insert_with(HashMap::new))
}

/// Keep the data key of the notebook at `db` (it is now unlocked).
pub fn remember(db: &Path, dek: Dek) {
    with_keys(|m| {
        m.insert(db.to_path_buf(), dek);
    });
}

/// Drop (and wipe) the key of `db`.
pub fn forget(db: &Path) {
    with_keys(|m| {
        m.remove(db);
    });
}

/// A copy of the key of `db` (a backup that must still run after the notebook locks).
pub fn key_of(db: &Path) -> Option<Dek> {
    with_keys(|m| m.get(db).cloned())
}

/// Whether the registry holds a key for `db`.
pub fn is_unlocked(db: &Path) -> bool {
    with_keys(|m| m.contains_key(db))
}

/// Whether `db` is encrypted (an unreadable or missing notebook counts as plain here).
///
/// This is polled by the UI (every frame for the switcher icon), so it must only LOOK:
/// `Store::notebook_kind` also finishes interrupted conversions, and doing that from the
/// UI thread while a conversion is running would tear the running one apart.
pub fn is_encrypted(db: &Path) -> bool {
    matches!(folio_store::crypto::detect(db), NotebookKind::Encrypted | NotebookKind::EncryptedHeaderLost)
}

/// Open the store at `db`: with the remembered key if the notebook is unlocked, as a plain
/// SQLite file otherwise. An encrypted notebook that is locked fails with
/// `CryptoError::PasswordRequired` (see [`needs_password`]).
pub fn open_store(db: &Path, opts: StoreOptions) -> Result<Store> {
    if CONVERTING.load(std::sync::atomic::Ordering::SeqCst) {
        anyhow::bail!(folio_i18n::tr!("shell-misc-notebook-converting"));
    }
    open_store_raw(db, opts)
}

/// Set while an in-place conversion (encrypt / remove password) runs: every other open of any
/// notebook is refused for that time, so a background view cannot open a half-converted file.
static CONVERTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Refuse every [`open_store`] until [`end_conversion`] (call before releasing connections).
pub fn begin_conversion() {
    CONVERTING.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Allow opens again.
pub fn end_conversion() {
    CONVERTING.store(false, std::sync::atomic::Ordering::SeqCst);
}

fn open_store_raw(db: &Path, opts: StoreOptions) -> Result<Store> {
    let key = with_keys(|m| m.get(db).cloned());
    match key {
        Some(k) => Store::open_with_dek(db, opts, &k),
        None => Store::open(db, opts),
    }
}

/// Whether `e` means "this notebook is encrypted and no key was given".
pub fn needs_password(e: &anyhow::Error) -> bool {
    matches!(e.downcast_ref::<CryptoError>(), Some(CryptoError::PasswordRequired))
}

pub(crate) fn opts() -> StoreOptions {
    StoreOptions { synchronous: Synchronous::Normal, actor: "folio-app".into(), cache_kib: 16 * 1024, ..Default::default() }
}

/// Wall clock in milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// The throttling policy for password attempts (3 free tries, then 1 s doubling up to 15 min).
pub fn policy() -> LockoutPolicy {
    LockoutPolicy::default()
}

/// Milliseconds the user still has to wait before the next attempt on `db`.
pub fn lockout_remaining_ms(db: &Path) -> u64 {
    let st = LockoutStore::for_notebook(db).load();
    policy().remaining_ms(&st, now_ms())
}

/// Seconds to show for a countdown (rounded up).
pub fn countdown_secs(remaining_ms: u64) -> u64 {
    remaining_ms.div_ceil(1000)
}

/// Run an attempt under the lockout policy.
pub(crate) fn attempt<T>(db: &Path, f: impl FnOnce() -> Result<T>) -> Result<T> {
    LockoutStore::for_notebook(db).attempt(&policy(), now_ms(), f)
}

/// Unlock with the password and remember the key. Throttled; `WrongPassword` counts as a failure.
pub fn unlock_with_password(db: &Path, password: &str) -> Result<()> {
    attempt(db, || {
        let key = match Store::open_with_password(db, opts(), password) {
            Ok(s) => s.data_key()?,
            // The password is right: what can be done with a damaged notebook is on the next screen (`rescue.rs`).
            Err(e) if folio_store::rescue::is_damage(&e) => Store::key_with_password(db, password)?,
            Err(e) => return Err(e),
        };
        remember(db, key);
        Ok(())
    })?;
    crate::quick_unlock::after_password_unlock(db);
    Ok(())
}

/// Unlock with the printable recovery key and remember the key. The caller must then make the
/// user choose a new password ([`reset_password`]).
pub fn unlock_with_recovery(db: &Path, key_text: &str) -> Result<()> {
    attempt(db, || {
        let s = Store::open_with_recovery_key(db, opts(), key_text)?;
        remember(db, s.data_key()?);
        Ok(())
    })
}

/// Set a new password right after a recovery-key unlock (the notebook must be unlocked).
pub fn reset_password(db: &Path, new: &str) -> Result<()> {
    let mut s = open_store(db, opts())?;
    s.reset_password(new)?;
    crate::quick_unlock::after_password_change(db);
    Ok(())
}

/// Change the password (needs the current one; throttled like an unlock).
pub fn change_password(db: &Path, current: &str, new: &str) -> Result<()> {
    attempt(db, || {
        let mut s = open_store(db, opts())?;
        s.change_password(current, new)
    })?;
    crate::quick_unlock::after_password_change(db);
    Ok(())
}

/// Debug builds only: with `FOLIO_TEST_CONVERT_FAIL_AT=<n>` the conversion "crashes" after step n
/// (the store's own fault-injection point), so the half-converted state and the app's recovery can
/// be exercised for real. Release builds never look at the variable.
fn injected_failure(db: &Path, password: &str, encrypting: bool) -> Option<Result<()>> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let n: u32 = std::env::var("FOLIO_TEST_CONVERT_FAIL_AT").ok()?.parse().ok()?;
    let r = if encrypting {
        Store::__encrypt_with_fault(db, password, folio_store::KdfParams::insecure_fast_for_tests(), Some(n))
    } else {
        Store::__decrypt_with_fault(db, password, Some(n))
    };
    Some(r.map(|_| ()).and(Err(anyhow::anyhow!("fallo inyectado en la conversión"))))
}

/// Put a password on a plain notebook, in place. Nothing else may have it open. Leaves the
/// notebook unlocked (key remembered).
pub fn encrypt(db: &Path, password: &str) -> Result<()> {
    if let Some(r) = injected_failure(db, password, true) {
        return r;
    }
    let s = open_store_raw(db, opts())?;
    let enc = s.encrypt_notebook(password)?;
    remember(db, enc.data_key()?);
    Ok(())
}

/// Remove the password, in place (needs it; throttled). Nothing else may have the notebook open.
pub fn decrypt(db: &Path, password: &str) -> Result<()> {
    if let Some(r) = injected_failure(db, password, false) {
        return r;
    }
    let quick = crate::quick_unlock::entries_of(db);
    attempt(db, || {
        let s = Store::open_with_password(db, opts(), password)?;
        s.decrypt_notebook(password)?;
        forget(db);
        Ok(())
    })?;
    // The key header is gone: the system entries of quick unlock would only be litter.
    crate::quick_unlock::delete_entries(quick);
    Ok(())
}

/// Whether this is the password of the notebook (throttled like an unlock).
pub fn verify_password(db: &Path, password: &str) -> Result<()> {
    attempt(db, || open_store(db, opts())?.verify_password(password))
}

/// Create a new recovery key (replacing any older one) after checking the password.
/// The returned key is the only copy: show it once.
pub fn new_recovery_key(db: &Path, password: &str) -> Result<RecoveryKey> {
    attempt(db, || {
        let mut s = open_store(db, opts())?;
        s.verify_password(password)?;
        s.add_recovery_key()
    })
}

/// Create a recovery key for a notebook that is unlocked (no password needed again: used right
/// after encrypting, when the user has just typed it).
pub fn add_recovery_key(db: &Path) -> Result<RecoveryKey> {
    open_store(db, opts())?.add_recovery_key()
}

/// Remove the recovery key (the user skipped saving it). Returns whether there was one.
pub fn drop_recovery_key(db: &Path) -> Result<bool> {
    open_store(db, opts())?.remove_recovery_key()
}

/// When the recovery key was made, if the notebook has one (readable without unlocking).
pub fn recovery_created_ms(db: &Path) -> Option<i64> {
    Store::slots_of(db).ok()?.into_iter().find(|s| s.kind == SlotKind::Recovery).map(|s| s.created_ms)
}

/// Whether the clipboard text `current` is still the recovery key `key` (ignoring case, dashes
/// and spaces), i.e. whether the app should clear the clipboard after the wait.
pub fn clipboard_holds_key(current: Option<&str>, key: &str) -> bool {
    let norm = |s: &str| s.chars().filter(|c| *c != '-' && !c.is_whitespace()).flat_map(|c| c.to_uppercase()).collect::<String>();
    match current {
        Some(c) if !c.trim().is_empty() => norm(c) == norm(key),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opener::{CreatedNotebook, create_notebook};
    use tempfile::TempDir;

    // Throwaway passwords for tests only.
    const PW: &str = "Prueba-Alfa-2026"; // ggignore
    const PW2: &str = "Otra-Clave-Beta-7"; // ggignore

    fn fast() -> folio_store::KdfParams {
        folio_store::KdfParams::insecure_fast_for_tests()
    }

    #[test]
    fn registry_remembers_and_forgets() {
        let p = PathBuf::from("registry-test-notebook.db");
        assert!(!is_unlocked(&p));
        remember(&p, folio_store::crypto::random_dek());
        assert!(is_unlocked(&p));
        forget(&p);
        assert!(!is_unlocked(&p));
    }

    #[test]
    fn clipboard_is_only_cleared_when_it_still_holds_the_key() {
        let key = "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01-2345-6789";
        assert!(clipboard_holds_key(Some(key), key));
        assert!(clipboard_holds_key(Some("abcdefghjkmnpqrstvwxyz0123456789"), key));
        assert!(clipboard_holds_key(Some(" ABCD EFGH JKMN PQRS TVWX YZ01 2345 6789\n"), key));
        assert!(!clipboard_holds_key(Some("another thing the user copied"), key));
        assert!(!clipboard_holds_key(Some(""), key));
        assert!(!clipboard_holds_key(None, key));
    }

    #[test]
    fn countdown_rounds_up() {
        assert_eq!(countdown_secs(0), 0);
        assert_eq!(countdown_secs(1), 1);
        assert_eq!(countdown_secs(1000), 1);
        assert_eq!(countdown_secs(1001), 2);
    }


    /// A plain notebook with pages, a history snapshot and an attachment, all carrying MARKER.
    pub(crate) const MARKER: &str = "MARCADOR-SECRETO-48151623";

    pub(crate) fn seed_plain(data: &std::path::Path, name: &str) -> crate::notebooks::NotebookInfo {
        let info = crate::opener::create_notebook(data, name, "leaf", None, false).unwrap().info;
        let mut st = Store::open(&info.db, opts()).unwrap();
        let pid = st.page_tree().unwrap()[0].meta.id.clone();
        st.rename_page(&pid, &format!("Nota {MARKER}")).unwrap();
        for i in 0..3 {
            let b = folio_core::Block { id: String::new(), kind: "paragraph".into(), text: format!("Parrafo {i} {MARKER}"), depth: 0, checked: None, extra: Default::default() };
            st.insert_block(&pid, None, None, &b).unwrap();
        }
        st.create_snapshot(&pid, folio_store::SnapshotReason::Manual, Some("antes")).unwrap();
        let p2 = st.create_page(None, &format!("Segunda {MARKER}")).unwrap();
        let _ = p2;
        st.add_attachment_bytes(format!("contenido adjunto {MARKER}").as_bytes(), Some("nota.txt"), None).unwrap();
        st.checkpoint().unwrap();
        info
    }

    fn tree_contains(dir: &std::path::Path, needle: &[u8]) -> bool {
        for e in walkdir_files(dir) {
            if let Ok(b) = folio_store::fs::read(&e) {
                if b.windows(needle.len()).any(|w| w == needle) {
                    return true;
                }
            }
        }
        false
    }

    fn walkdir_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for e in folio_store::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if folio_store::fs::is_dir(&p) { out.extend(walkdir_files(&p)) } else { out.push(p) }
        }
        out
    }

    #[test]
    fn polling_is_encrypted_never_touches_a_half_finished_conversion() {
        // The UI asks `is_encrypted` every frame; once that also "recovered" conversions it tore
        // down a running one (found by driving the real app). It must only look.
        let d = TempDir::new().unwrap();
        let info = seed_plain(d.path(), "A medias");
        let r = Store::__encrypt_with_fault(&info.db, PW, folio_store::KdfParams::insecure_fast_for_tests(), Some(2));
        assert!(r.is_err() || r.is_ok());
        let list = |dir: &std::path::Path| {
            let mut v: Vec<_> = folio_store::fs::read_dir(dir).unwrap().flatten().map(|e| (e.file_name(), e.metadata().unwrap().len())).collect();
            v.sort();
            v
        };
        let dir = info.db.parent().unwrap().to_path_buf();
        let before = list(&dir);
        for _ in 0..5 {
            let _ = is_encrypted(&info.db);
        }
        assert_eq!(before, list(&dir), "is_encrypted changed files on disk");
    }

    #[test]
    fn encrypting_hides_the_marker_everywhere_and_removing_the_password_restores_it() {
        let d = TempDir::new().unwrap();
        let info = seed_plain(d.path(), "Con datos");
        assert!(tree_contains(&info.dir, MARKER.as_bytes()), "the seed must be readable while plain");
        encrypt(&info.db, PW).unwrap();
        assert!(!tree_contains(&info.dir, MARKER.as_bytes()), "plaintext left on disk after encrypting");
        forget(&info.db);
        unlock_with_password(&info.db, PW).unwrap();
        let st = open_store(&info.db, opts()).unwrap();
        let tree = st.page_tree().unwrap();
        assert_eq!(tree.len(), 2);
        assert!(tree.iter().any(|p| p.meta.title.contains(MARKER)));
        let pid = tree.iter().find(|p| p.meta.title.starts_with("Nota")).unwrap().meta.id.clone();
        assert_eq!(st.load_blocks(&pid).unwrap().len(), 4);
        assert_eq!(st.list_snapshots(&pid).unwrap().len(), 1);
        let a = st.list_attachments().unwrap();
        assert_eq!(a.len(), 1);
        let mut buf = String::new();
        std::io::Read::read_to_string(&mut st.open_attachment_reader(&a[0].hash).unwrap(), &mut buf).unwrap();
        assert!(buf.contains(MARKER));
        drop(st);
        decrypt(&info.db, PW).unwrap();
        assert!(tree_contains(&info.dir, MARKER.as_bytes()));
        let st = open_store(&info.db, opts()).unwrap();
        assert_eq!(st.page_tree().unwrap().len(), 2);
        assert_eq!(st.list_attachments().unwrap().len(), 1);
    }


    #[test]
    fn removing_the_password_works_after_a_recovery_key_and_edits() {
        let d = TempDir::new().unwrap();
        let info = seed_plain(d.path(), "Con datos");
        encrypt(&info.db, PW).unwrap();
        add_recovery_key(&info.db).unwrap();
        {
            // the app reads and writes between conversions
            let mut st = open_store(&info.db, opts()).unwrap();
            let pid = st.page_tree().unwrap()[0].meta.id.clone();
            st.rename_page(&pid, "Editada").unwrap();
            let _ = st.search("Editada", 10);
        }
        forget(&info.db);
        unlock_with_password(&info.db, PW).unwrap();
        decrypt(&info.db, PW).unwrap();
        let st = open_store(&info.db, opts()).unwrap();
        assert_eq!(st.page_tree().unwrap().len(), 2);
    }


    #[test]
    fn removing_the_password_works_after_the_app_stack_had_it_open() {
        let d = TempDir::new().unwrap();
        let info = seed_plain(d.path(), "Con datos");
        encrypt(&info.db, PW).unwrap();
        add_recovery_key(&info.db).unwrap();
        forget(&info.db);
        unlock_with_password(&info.db, PW).unwrap();
        // what the app does after unlocking: a reader, the writer thread, some background readers
        let reader = std::sync::Arc::new(std::sync::Mutex::new(crate::opener::open_reader(&info.db).unwrap()));
        let w = crate::writer::WriterHandle::spawn(&info.db, crate::writer::WriterOptions::default()).unwrap();
        let r2 = reader.clone();
        std::thread::spawn(move || {
            let _ = r2.lock().unwrap().page_tree();
        });
        let _ = reader.lock().unwrap().page_tree().unwrap();
        // the conversion: release everything, then convert
        w.shutdown(web_time::Duration::from_secs(5));
        drop(w);
        drop(reader);
        decrypt(&info.db, PW).unwrap();
        assert!(!is_encrypted(&info.db));
    }

    /// With `FOLIO_SEED_DIR=<dir>` set, makes a demo data dir (a plain notebook with pages, history
    /// and an attachment) for driving the app by hand; does nothing otherwise.
    #[test]
    fn seed_demo_data_dir() {
        let Ok(dir) = std::env::var("FOLIO_SEED_DIR") else { return };
        seed_plain(std::path::Path::new(&dir), "Libreta con datos");
    }

    /// With `FOLIO_SEED_DIR=<dir>` and `FOLIO_SEED_BLOCKS=<file.jsonl>` set, makes a data dir with a
    /// plain notebook «Bloques» whose only page, «Prueba de bloques», holds the blocks of the file
    /// (one `folio_core::Block` as JSON per line; `id` may be empty). Open it with
    /// `folio --data-dir <dir> --open-largest` to see blocks under Xvfb. Does nothing otherwise.
    #[test]
    fn seed_blocks_data_dir() {
        let (Ok(dir), Ok(file)) = (std::env::var("FOLIO_SEED_DIR"), std::env::var("FOLIO_SEED_BLOCKS")) else { return };
        let info = crate::opener::create_notebook(std::path::Path::new(&dir), "Bloques", "leaf", None, false).unwrap().info;
        let mut st = Store::open(&info.db, opts()).unwrap();
        let pid = st.page_tree().unwrap()[0].meta.id.clone();
        st.rename_page(&pid, "Prueba de bloques").unwrap();
        let first = st.load_blocks(&pid).unwrap().into_iter().next().map(|b| b.id);
        let mut last: Option<String> = None;
        for line in folio_store::fs::read_to_string(&file).unwrap().lines().filter(|l| !l.trim().is_empty()) {
            let mut b: folio_core::Block = serde_json::from_str(line).unwrap();
            // `"attach": "<file>"`: kept in the notebook, as one the user picks.
            if let Some(f) = b.extra.remove("attach").and_then(|f| f.as_str().map(str::to_string)) {
                let url = st.add_attachment_file(std::path::Path::new(&f)).unwrap().v1_relative_path();
                b.extra.insert("url".into(), url.into());
            }
            last = Some(st.insert_block(&pid, last.as_deref(), None, &b).unwrap().id);
        }
        if let (Some(f), Some(_)) = (first, last) {
            st.delete_block(&pid, &f).unwrap();
        }
        st.checkpoint().unwrap();
    }

    /// Test hook (does nothing unless both variables are set): a notebook «Libreta de prueba» in
    /// `FOLIO_SEED_DIR` with one page per line of `FOLIO_SEED_PAGES` (JSONL: `{"title": "...", "blocks":
    /// [<block JSON>, ...]}`), for Quill's search and citations with many pages. `@@Título@@` anywhere in a line
    /// becomes the id of the page with that title (links between the pages); a `database` block whose text is a
    /// JSON array of rows (the first one the header) becomes that table.
    #[test]
    fn seed_pages_data_dir() {
        let (Ok(dir), Ok(file)) = (std::env::var("FOLIO_SEED_DIR"), std::env::var("FOLIO_SEED_PAGES")) else { return };
        let info = crate::opener::create_notebook(std::path::Path::new(&dir), std::env::var("FOLIO_SEED_NAME").as_deref().unwrap_or("Libreta de prueba"), "leaf", None, false).unwrap().info;
        let mut st = Store::open(&info.db, opts()).unwrap();
        let first_page = st.page_tree().unwrap()[0].meta.id.clone();
        let text = folio_store::fs::read_to_string(&file).unwrap();
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        let mut ids = Vec::new();
        for line in &lines {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            let title = v["title"].as_str().unwrap().to_string();
            ids.push((title.clone(), st.create_page(None, &title).unwrap().id));
        }
        for (line, (_, pid)) in lines.iter().zip(&ids) {
            let line = ids.iter().fold(line.to_string(), |l, (t, id)| l.replace(&format!("@@{t}@@"), id));
            let v: serde_json::Value = serde_json::from_str(&line).unwrap();
            let pid = pid.clone();
            let first = st.load_blocks(&pid).unwrap().into_iter().next().map(|b| b.id);
            let mut last: Option<String> = None;
            for b in v["blocks"].as_array().unwrap() {
                let mut b: folio_core::Block = serde_json::from_value(b.clone()).unwrap();
                if b.kind == "database"
                    && let Ok(rows) = serde_json::from_str::<Vec<Vec<String>>>(&b.text)
                {
                    b.text = folio_core::database::Database::from_records(&rows[0], &rows[1..]).encode();
                }
                last = Some(st.insert_block(&pid, last.as_deref(), None, &b).unwrap().id);
            }
            if let (Some(f), Some(_)) = (first, last) {
                st.delete_block(&pid, &f).unwrap();
            }
        }
        st.trash_page(&first_page).ok();
        st.checkpoint().unwrap();
    }

    #[test]
    fn create_lock_unlock_change_and_remove_password() {
        let d = TempDir::new().unwrap();
        let CreatedNotebook { info, recovery } =
            crate::opener::create_notebook_with(d.path(), "Secreta", "leaf", Some((PW, fast())), true).unwrap();
        let db = info.db.clone();
        let recovery = recovery.expect("recovery key requested");
        assert!(is_encrypted(&db));
        // creating left it unlocked: reads work and a page exists
        assert_eq!(open_store(&db, opts()).unwrap().page_tree().unwrap().len(), 1);

        // lock: forgetting the key makes every open fail with "password required"
        forget(&db);
        let err = open_store(&db, opts()).err().unwrap();
        assert!(needs_password(&err), "{err:#}");
        assert!(crate::opener::open_reader(&db).is_err());

        // wrong password is reported and counted; the right one opens
        let err = unlock_with_password(&db, "esto-no-es-la-clave").unwrap_err();
        assert!(matches!(err.downcast_ref::<CryptoError>(), Some(CryptoError::WrongPassword)));
        unlock_with_password(&db, PW).unwrap();
        assert!(open_store(&db, opts()).is_ok());

        // change password: the old one stops working, the new one works, the recovery key still does
        change_password(&db, PW, PW2).unwrap();
        forget(&db);
        assert!(unlock_with_password(&db, PW).is_err());
        unlock_with_password(&db, PW2).unwrap();
        forget(&db);
        let text = recovery.to_text();
        unlock_with_recovery(&db, &text).unwrap();

        // after a recovery unlock the user picks a new password without knowing the old one
        reset_password(&db, "Tercera-Clave-Gamma-9").unwrap();
        forget(&db);
        unlock_with_password(&db, "Tercera-Clave-Gamma-9").unwrap();
        assert!(unlock_with_password(&db, PW2).is_err());

        // a new recovery key replaces the old one
        let newer = new_recovery_key(&db, "Tercera-Clave-Gamma-9").unwrap();
        forget(&db);
        assert!(unlock_with_recovery(&db, &text).is_err());
        unlock_with_recovery(&db, &newer.to_text()).unwrap();

        // remove the password: plain again, readable without any key, key forgotten
        assert!(decrypt(&db, "Tercera-Clave-Gamma-9").is_ok());
        assert!(!is_encrypted(&db));
        assert!(!is_unlocked(&db));
        assert_eq!(crate::opener::open_reader(&db).unwrap().page_tree().unwrap().len(), 1);

        // and encrypt it again in place
        encrypt(&db, PW).unwrap();
        assert!(is_encrypted(&db) && is_unlocked(&db));
        forget(&db);
        assert!(needs_password(&open_store(&db, opts()).err().unwrap()));
    }

    #[test]
    fn wrong_decrypt_password_changes_nothing() {
        let d = TempDir::new().unwrap();
        let n = create_notebook(d.path(), "X", "leaf", Some(PW), false).unwrap();
        assert!(n.recovery.is_none());
        let db = n.info.db;
        assert!(decrypt(&db, "nope-nope-nope").is_err());
        assert!(is_encrypted(&db));
        assert!(open_store(&db, opts()).is_ok(), "key must still be registered after a failed attempt");
        forget(&db);
    }

    #[test]
    fn throttling_kicks_in_after_three_failures() {
        let d = TempDir::new().unwrap();
        let n = crate::opener::create_notebook_with(d.path(), "T", "leaf", Some((PW, fast())), false).unwrap();
        let db = n.info.db;
        forget(&db);
        for _ in 0..3 {
            let e = unlock_with_password(&db, "mal-mal-mal-mal").unwrap_err();
            assert!(matches!(e.downcast_ref::<CryptoError>(), Some(CryptoError::WrongPassword)));
        }
        let e = unlock_with_password(&db, "mal-mal-mal-mal").unwrap_err();
        assert!(matches!(e.downcast_ref::<CryptoError>(), Some(CryptoError::WrongPassword)));
        // the fourth failure starts a wait: even the right password is refused meanwhile
        let e = unlock_with_password(&db, PW).unwrap_err();
        assert!(matches!(e.downcast_ref::<CryptoError>(), Some(CryptoError::LockedOut { .. })), "{e:#}");
        assert!(lockout_remaining_ms(&db) > 0);
    }

    #[test]
    fn recovery_creation_date_is_readable_while_locked() {
        let d = TempDir::new().unwrap();
        let n = crate::opener::create_notebook_with(d.path(), "R", "leaf", Some((PW, fast())), true).unwrap();
        forget(&n.info.db);
        assert!(recovery_created_ms(&n.info.db).is_some());
        let n2 = crate::opener::create_notebook_with(d.path(), "R2", "leaf", Some((PW, fast())), false).unwrap();
        assert!(recovery_created_ms(&n2.info.db).is_none());
        forget(&n2.info.db);
    }
}

/// Whether the keys are a Mac's: Cmd for commands, Option to move by words. In a browser, the computer it runs on says.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const fn mac() -> bool {
    cfg!(target_os = "macos")
}
#[cfg(target_arch = "wasm32")]
pub(crate) fn mac() -> bool {
    static MAC: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *MAC.get_or_init(crate::web::apple)
}

/// A shortcut with the system's command key: Cmd on macOS, Ctrl elsewhere (`cmd!("shift-z")`). gpui
/// 0.3.0's `KeyBinding::new` does not accept its own `secondary-` alias, so it is chosen here.
macro_rules! cmd {
    ($k:literal) => {
        if $crate::keys::mac() { concat!("cmd-", $k) } else { concat!("ctrl-", $k) }
    };
}
pub(crate) use cmd;
