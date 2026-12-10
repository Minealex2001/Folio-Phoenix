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
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use folio_store::{CryptoError, Dek, LockoutPolicy, LockoutStore, NotebookKind, RecoveryKey, SlotKind, Store, StoreOptions, Synchronous};

static KEYS: Mutex<Option<HashMap<PathBuf, Dek>>> = Mutex::new(None);

/// How long the clipboard keeps a copied recovery key before the app clears it.
pub const CLIPBOARD_CLEAR_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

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

/// Drop every key.
pub fn forget_all() {
    with_keys(|m| m.clear());
}

/// Whether the registry holds a key for `db`.
pub fn is_unlocked(db: &Path) -> bool {
    with_keys(|m| m.contains_key(db))
}

/// Plain or encrypted, decided without a password.
pub fn kind(db: &Path) -> Result<NotebookKind> {
    Store::notebook_kind(db)
}

/// Whether `db` is encrypted (an unreadable or missing notebook counts as plain here).
pub fn is_encrypted(db: &Path) -> bool {
    matches!(kind(db), Ok(NotebookKind::Encrypted | NotebookKind::EncryptedHeaderLost))
}

/// Open the store at `db`: with the remembered key if the notebook is unlocked, as a plain
/// SQLite file otherwise. An encrypted notebook that is locked fails with
/// `CryptoError::PasswordRequired` (see [`needs_password`]).
pub fn open_store(db: &Path, opts: StoreOptions) -> Result<Store> {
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

fn opts() -> StoreOptions {
    StoreOptions { synchronous: Synchronous::Normal, actor: "folio-app".into(), cache_kib: 16 * 1024 }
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
fn attempt<T>(db: &Path, f: impl FnOnce() -> Result<T>) -> Result<T> {
    LockoutStore::for_notebook(db).attempt(&policy(), now_ms(), f)
}

/// Unlock with the password and remember the key. Throttled; `WrongPassword` counts as a failure.
pub fn unlock_with_password(db: &Path, password: &str) -> Result<()> {
    attempt(db, || {
        let s = Store::open_with_password(db, opts(), password)?;
        remember(db, s.data_key()?);
        Ok(())
    })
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
    s.reset_password(new)
}

/// Change the password (needs the current one; throttled like an unlock).
pub fn change_password(db: &Path, current: &str, new: &str) -> Result<()> {
    attempt(db, || {
        let mut s = open_store(db, opts())?;
        s.change_password(current, new)
    })
}

/// Put a password on a plain notebook, in place. Nothing else may have it open. Leaves the
/// notebook unlocked (key remembered).
pub fn encrypt(db: &Path, password: &str) -> Result<()> {
    let s = open_store(db, opts())?;
    let enc = s.encrypt_notebook(password)?;
    remember(db, enc.data_key()?);
    Ok(())
}

/// Remove the password, in place (needs it; throttled). Nothing else may have the notebook open.
pub fn decrypt(db: &Path, password: &str) -> Result<()> {
    attempt(db, || {
        let s = Store::open_with_password(db, opts(), password)?;
        s.decrypt_notebook(password)?;
        forget(db);
        Ok(())
    })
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
    const PW: &str = "Prueba-Alfa-2026";
    const PW2: &str = "Otra-Clave-Beta-7";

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
