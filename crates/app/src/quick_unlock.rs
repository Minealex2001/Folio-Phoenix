//! «Desbloqueo rápido»: open an encrypted notebook with Windows Hello, Touch ID / the Mac password or
//! the session keyring instead of typing its password. Design and threat model: `docs/DESBLOQUEO_RAPIDO.md`.
//!
//! How it works, on every system:
//!
//! * The notebook's data key (DEK) is never given to the system. Folio makes a 32-byte **wrapping key**
//!   that only the system can hand back after the user proves presence, wraps the DEK with it
//!   (`folio_store::crypto::wrap_with_key`, XChaCha20-Poly1305) and keeps the result as an `external` slot in
//!   the notebook's key header. The header is authenticated with the DEK, so a slot cannot be swapped.
//! * The slot's label says whose it is: `folio-quick/1/<build identity>/<notebook folder id>/<reference>`.
//!   Only slots of this build identity (Folio, Folio Nightly, development) and of this notebook folder
//!   are used: Nightly and Estable/Beta never share an entry, and a restored or copied notebook (a new
//!   folder id) simply asks for the password. The same parts are the wrap's associated data.
//! * The `reference` (random) names the system's entry: a Windows Hello key, a keychain item or a Secret
//!   Service item. [`SecureStore`] is the one interface; `quick_unlock/{windows,macos,linux}.rs` implement it.
//! * Unlocking runs under the same attempt limiter as the password (`keys::attempt`): while a wait is
//!   pending it is refused, and a key that does not open the notebook counts as a failure. Cancelling the
//!   system prompt does not count.
//!
//! Revocation: turning it off, changing or resetting the password, removing the password and sending the
//! notebook to the trash delete the system's entry (and the slot when the notebook is unlocked). Backups
//! never carry external slots (`folio_store::backup`).

use std::path::Path;

use anyhow::Result;
use folio_store::crypto::{random_bytes, unwrap_with_key, wrap_with_key};
use folio_store::{CryptoError, Store};
use zeroize::Zeroizing;

use crate::keys;

#[cfg(target_os = "linux")]
#[path = "quick_unlock/linux.rs"]
mod sys;
#[cfg(target_os = "macos")]
#[path = "quick_unlock/macos.rs"]
mod sys;
#[cfg(windows)]
#[path = "quick_unlock/windows.rs"]
mod sys;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
#[path = "quick_unlock/none.rs"]
mod sys;

/// The 32-byte key the system releases after the user proves presence.
pub type WrapKey = Zeroizing<[u8; 32]>;

/// What protects the key on this computer. Each system builds only its own variants.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// Windows Hello: fingerprint, face or PIN; the key never leaves the TPM / Hello container.
    WindowsHello,
    /// macOS with Touch ID enrolled (the Mac password works too).
    TouchId,
    /// macOS without Touch ID: the Mac's login password.
    MacPassword,
    /// Linux: the Secret Service of the session (GNOME Keyring, KWallet, KeePassXC). No biometry.
    Keyring,
}

/// Whether this computer can offer quick unlock now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Availability {
    Ready(Method),
    /// Not now, and why (in Spanish, for the user): no Hello set up, no keyring running...
    Unavailable(Method, String),
}

impl Availability {
    pub fn method(&self) -> Method {
        match self {
            Availability::Ready(m) | Availability::Unavailable(m, _) => *m,
        }
    }
}

/// Why a quick unlock did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickError {
    /// The user cancelled the system prompt (not counted by the limiter).
    Cancelled,
    /// The system has no entry for this notebook any more (deleted, other user, other computer).
    Missing,
    /// The system cannot do it now; the text says why.
    Unavailable(String),
    /// This notebook has no quick unlock.
    NotEnabled,
    /// Anything else, as text for the user.
    Failed(String),
}

impl std::fmt::Display for QuickError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            QuickError::Cancelled => write!(f, "Cancelado."),
            QuickError::Missing => write!(f, "La llave de esta libreta ya no está en el sistema. Usa la contraseña; luego puedes volver a activar el desbloqueo rápido en Ajustes."),
            QuickError::Unavailable(why) => write!(f, "{why}"),
            QuickError::NotEnabled => write!(f, "Esta libreta no tiene el desbloqueo rápido activado."),
            QuickError::Failed(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for QuickError {}

/// A place outside the notebook that releases a wrapping key only to the user who is present.
pub trait SecureStore: Send + Sync {
    /// Whether it can be used now (cheap; never prompts).
    fn availability(&self) -> Availability;
    /// Make a new entry `reference` and return its wrapping key. Asks the user (Hello, Touch ID...).
    fn create(&self, reference: &str, reason: &str) -> Result<WrapKey, QuickError>;
    /// The wrapping key of `reference`, after asking the user.
    fn release(&self, reference: &str, reason: &str) -> Result<WrapKey, QuickError>;
    /// Remove the entry (missing counts as done).
    fn delete(&self, reference: &str) -> Result<(), QuickError>;
    /// Whether the entry is still there (never prompts). `true` when the system cannot tell without asking.
    fn exists(&self, reference: &str) -> bool;
}

/// This computer's secure store.
pub fn system() -> &'static dyn SecureStore {
    sys::store()
}

/// The namespace of the entries: the build identity, so Nightly and Estable/Beta never share one.
pub fn namespace() -> &'static str {
    folio_update::identity().bundle_id
}

const PREFIX: &str = "folio-quick/1/";

/// One of this notebook's quick-unlock slots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnSlot {
    pub slot_id: u32,
    pub reference: String,
    blob: Vec<u8>,
}

fn label(ns: &str, notebook: &str, reference: &str) -> String {
    format!("{PREFIX}{ns}/{notebook}/{reference}")
}

/// (namespace, notebook, reference) of a quick-unlock label.
fn parse_label(label: &str) -> Option<(&str, &str, &str)> {
    let rest = label.strip_prefix(PREFIX)?;
    let mut it = rest.splitn(3, '/');
    let (ns, nb, r) = (it.next()?, it.next()?, it.next()?);
    (!ns.is_empty() && !nb.is_empty() && !r.is_empty() && !r.contains('/')).then_some((ns, nb, r))
}

fn context(ns: &str, notebook: &str, reference: &str) -> Vec<u8> {
    format!("folio-quick-unlock/v1|{ns}|{notebook}|{reference}").into_bytes()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The slots of `db` that belong to this build and to the notebook folder `notebook` (readable locked).
pub fn own_slots_in(db: &Path, ns: &str, notebook: &str) -> Vec<OwnSlot> {
    Store::external_slot_blobs(db)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(id, lbl, blob)| {
            let (n, nb, r) = parse_label(&lbl)?;
            (n == ns && nb == notebook).then(|| OwnSlot { slot_id: id, reference: r.to_string(), blob })
        })
        .collect()
}

/// Quick-unlock slots of this build that name another notebook folder: left by a copy of the folder.
fn stray_slots_in(db: &Path, ns: &str, notebook: &str) -> Vec<u32> {
    Store::external_slot_blobs(db)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(id, lbl, _)| {
            let (n, nb, _) = parse_label(&lbl)?;
            (n == ns && nb != notebook).then_some(id)
        })
        .collect()
}

/// What Ajustes and the unlock screen show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickState {
    pub availability: Availability,
    /// The notebook has a slot of this build whose system entry is still there.
    pub on: bool,
}

/// The state of `db` (folder id `notebook`). Never prompts; may talk to D-Bus: call it off the UI thread.
pub fn state(ss: &dyn SecureStore, db: &Path, notebook: &str) -> QuickState {
    let own = own_slots_in(db, namespace(), notebook);
    let on = own.last().is_some_and(|s| ss.exists(&s.reference));
    QuickState { availability: ss.availability(), on }
}

/// Turn it on for the unlocked notebook `db`: check `password` (under the limiter), ask the system for a
/// new entry (the user proves presence), wrap the key, store the slot. Replaces an older slot of its own.
pub fn enable(ss: &dyn SecureStore, db: &Path, notebook: &str, password: &str, reason: &str) -> Result<Method> {
    let t0 = std::time::Instant::now();
    let r = enable_in(ss, namespace(), db, notebook, password, reason);
    match &r {
        Ok(m) => crate::diag::info("desbloqueo: desbloqueo rápido activado", &[("metodo", crate::diag::text(format!("{m:?}"))), ("libreta", crate::diag::text(notebook)), ("ms", crate::diag::since(t0))]),
        Err(e) => match e.downcast_ref::<QuickError>() {
            Some(QuickError::Cancelled) => crate::diag::info("desbloqueo: activación cancelada por la persona", &[("libreta", crate::diag::text(notebook))]),
            _ => crate::diag::warn("desbloqueo: no se pudo activar el desbloqueo rápido", &[("libreta", crate::diag::text(notebook)), ("causa", crate::diag::err(e)), ("ms", crate::diag::since(t0))]),
        },
    }
    r
}

fn enable_in(ss: &dyn SecureStore, ns: &str, db: &Path, notebook: &str, password: &str, reason: &str) -> Result<Method> {
    let method = match ss.availability() {
        Availability::Ready(m) => m,
        Availability::Unavailable(_, why) => return Err(QuickError::Unavailable(why).into()),
    };
    keys::attempt(db, || keys::open_store(db, keys::opts())?.verify_password(password))?;
    let dek = keys::key_of(db).ok_or(CryptoError::PasswordRequired)?;
    let reference = hex(&random_bytes::<16>());
    let wrap = ss.create(&reference, reason)?;
    let blob = wrap_with_key(&wrap, &dek, &context(ns, notebook, &reference));
    let old = own_slots_in(db, ns, notebook);
    let stray = stray_slots_in(db, ns, notebook);
    let r = (|| -> Result<()> {
        let mut s = keys::open_store(db, keys::opts())?;
        s.add_external_slot(&label(ns, notebook, &reference), blob)?;
        for id in old.iter().map(|o| o.slot_id).chain(stray) {
            s.remove_slot(id)?;
        }
        Ok(())
    })();
    match r {
        Ok(()) => {
            for o in old {
                if let Err(e) = ss.delete(&o.reference) {
                    crate::diag::warn("desbloqueo: no se pudo borrar la entrada antigua del sistema", &[("causa", crate::diag::err(&e))]);
                }
            }
            Ok(method)
        }
        Err(e) => {
            if let Err(d) = ss.delete(&reference) {
                crate::diag::warn("desbloqueo: no se pudo deshacer la entrada nueva del sistema", &[("causa", crate::diag::err(&d))]);
            }
            Err(e)
        }
    }
}

/// Unlock `db` (folder id `notebook`) with the system and remember its key. Runs under the limiter:
/// refused while a wait is pending; a key that does not open the notebook counts as a failed attempt.
pub fn unlock(ss: &dyn SecureStore, db: &Path, notebook: &str, reason: &str) -> Result<()> {
    let t0 = std::time::Instant::now();
    let r = unlock_in(ss, namespace(), db, notebook, reason);
    // Failures are logged by the caller (`lock.rs`) with the reason; here the system side and the time.
    if let Err(e) = &r {
        crate::diag::debug("desbloqueo: el sistema no liberó la llave", &[("libreta", crate::diag::text(notebook)), ("metodo", crate::diag::text(format!("{:?}", ss.availability().method()))), ("causa", crate::diag::err(e)), ("ms", crate::diag::since(t0))]);
    }
    r
}

fn unlock_in(ss: &dyn SecureStore, ns: &str, db: &Path, notebook: &str, reason: &str) -> Result<()> {
    let Some(slot) = own_slots_in(db, ns, notebook).pop() else { return Err(QuickError::NotEnabled.into()) };
    keys::attempt(db, || {
        let wrap = ss.release(&slot.reference, reason)?;
        let dek = unwrap_with_key(&wrap, &slot.blob, &context(ns, notebook, &slot.reference)).ok_or(CryptoError::WrongKey)?;
        let s = Store::open_with_dek(db, keys::opts(), &dek)?;
        keys::remember(db, s.data_key()?);
        Ok(())
    })
}

/// Turn it off for the unlocked notebook `db`: remove the slots and the system's entries.
pub fn disable(ss: &dyn SecureStore, db: &Path, notebook: &str) -> Result<()> {
    let r = disable_in(ss, namespace(), db, notebook);
    match &r {
        Ok(()) => crate::diag::info("desbloqueo: desbloqueo rápido desactivado", &[("libreta", crate::diag::text(notebook))]),
        Err(e) => crate::diag::warn("desbloqueo: no se pudo desactivar el desbloqueo rápido", &[("libreta", crate::diag::text(notebook)), ("causa", crate::diag::err(e))]),
    }
    r
}

fn disable_in(ss: &dyn SecureStore, ns: &str, db: &Path, notebook: &str) -> Result<()> {
    let own = own_slots_in(db, ns, notebook);
    let stray = stray_slots_in(db, ns, notebook);
    if !own.is_empty() || !stray.is_empty() {
        let mut s = keys::open_store(db, keys::opts())?;
        for id in own.iter().map(|o| o.slot_id).chain(stray) {
            s.remove_slot(id)?;
        }
    }
    for o in own {
        if let Err(e) = ss.delete(&o.reference) {
            crate::diag::warn("desbloqueo: no se pudo borrar una entrada del sistema", &[("causa", crate::diag::err(&e))]);
        }
    }
    Ok(())
}

/// After a password unlock: drop slots left by a copied folder and slots whose system entry is gone.
pub fn tidy(ss: &dyn SecureStore, db: &Path, notebook: &str) -> Result<()> {
    tidy_in(ss, namespace(), db, notebook)
}

fn tidy_in(ss: &dyn SecureStore, ns: &str, db: &Path, notebook: &str) -> Result<()> {
    let mut drop: Vec<u32> = stray_slots_in(db, ns, notebook);
    drop.extend(own_slots_in(db, ns, notebook).into_iter().filter(|o| !ss.exists(&o.reference)).map(|o| o.slot_id));
    if drop.is_empty() || !keys::is_unlocked(db) {
        return Ok(());
    }
    let mut s = keys::open_store(db, keys::opts())?;
    for id in drop {
        s.remove_slot(id)?;
    }
    Ok(())
}

// -- What the rest of the app calls (system store, notebook folder id taken from the path) ----------------

/// The notebook folder id of `<data>/notebooks/<id>/notebook.db`.
pub fn folder_id(db: &Path) -> Option<String> {
    Some(db.parent()?.file_name()?.to_string_lossy().into_owned())
}

/// After a password unlock (on the background thread): tidy the slots (see [`tidy`]).
pub fn after_password_unlock(db: &Path) {
    let Some(id) = folder_id(db) else { return };
    if Store::external_slot_blobs(db).map(|v| v.is_empty()).unwrap_or(true) {
        return;
    }
    if let Err(e) = tidy(system(), db, &id) {
        crate::diag::warn("desbloqueo: no se pudieron ordenar las ranuras de desbloqueo rápido", &[("error", crate::diag::err(&e))]);
    }
}

/// After the password was changed or reset: quick unlock is turned off (docs/DESBLOQUEO_RAPIDO.md, «Cambiar
/// la contraseña»). Ajustes offers it again.
pub fn after_password_change(db: &Path) {
    let Some(id) = folder_id(db) else { return };
    if own_slots_in(db, namespace(), &id).is_empty() {
        return;
    }
    if let Err(e) = disable(system(), db, &id) {
        crate::diag::warn("desbloqueo: no se pudo apagar el desbloqueo rápido tras cambiar la contraseña", &[("error", crate::diag::err(&e))]);
    }
}

/// The system entries of `db`, read before its header goes away (removing the password).
pub fn entries_of(db: &Path) -> Vec<String> {
    folder_id(db).map(|id| own_slots_in(db, namespace(), &id).into_iter().map(|o| o.reference).collect()).unwrap_or_default()
}

/// Delete system entries read with [`entries_of`].
pub fn delete_entries(refs: Vec<String>) {
    for r in refs {
        if let Err(e) = system().delete(&r) {
            crate::diag::warn("desbloqueo: no se pudo borrar una entrada del sistema", &[("causa", crate::diag::err(&e))]);
        }
    }
}

/// The words the system prompt shows (Windows Hello and macOS show it in their dialogs).
pub fn reason(notebook_name: &str) -> String {
    format!("Desbloquear «{notebook_name}» en Folio")
}

// ---------------------------------------------------------------------------------------------
// A fake secure store, for the tests of this file and of the slot logic on the three systems.
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
pub mod fake {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    #[derive(Default)]
    pub struct FakeStore {
        pub entries: Mutex<HashMap<String, [u8; 32]>>,
        pub cancel: AtomicBool,
        pub unavailable: AtomicBool,
        /// Hand back a wrong key (a system entry that was replaced behind Folio's back).
        pub corrupt: AtomicBool,
        pub prompts: AtomicU32,
    }

    impl SecureStore for FakeStore {
        fn availability(&self) -> Availability {
            if self.unavailable.load(Ordering::SeqCst) {
                Availability::Unavailable(Method::Keyring, "No hay ningún llavero en marcha.".into())
            } else {
                Availability::Ready(Method::Keyring)
            }
        }
        fn create(&self, reference: &str, _reason: &str) -> Result<WrapKey, QuickError> {
            self.prompts.fetch_add(1, Ordering::SeqCst);
            if self.cancel.load(Ordering::SeqCst) {
                return Err(QuickError::Cancelled);
            }
            let k = random_bytes::<32>();
            self.entries.lock().unwrap().insert(reference.to_string(), k);
            Ok(Zeroizing::new(k))
        }
        fn release(&self, reference: &str, _reason: &str) -> Result<WrapKey, QuickError> {
            self.prompts.fetch_add(1, Ordering::SeqCst);
            if self.cancel.load(Ordering::SeqCst) {
                return Err(QuickError::Cancelled);
            }
            let k = *self.entries.lock().unwrap().get(reference).ok_or(QuickError::Missing)?;
            if self.corrupt.load(Ordering::SeqCst) {
                return Ok(Zeroizing::new(random_bytes::<32>()));
            }
            Ok(Zeroizing::new(k))
        }
        fn delete(&self, reference: &str) -> Result<(), QuickError> {
            self.entries.lock().unwrap().remove(reference);
            Ok(())
        }
        fn exists(&self, reference: &str) -> bool {
            self.entries.lock().unwrap().contains_key(reference)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakeStore;
    use super::*;
    use folio_store::{KdfParams, StoreOptions};
    use std::sync::atomic::Ordering;

    const NS: &str = "app.folio.test";
    const NB: &str = "11111111-2222-4333-8444-555555555555";
    const PW: &str = "una contraseña larga";

    fn notebook() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("notebook.db");
        let s = Store::create_encrypted_with(&db, StoreOptions::default(), PW, KdfParams::insecure_fast_for_tests()).unwrap();
        keys::remember(&db, s.data_key().unwrap());
        drop(s);
        (dir, db)
    }

    fn lock(db: &Path) {
        keys::forget(db);
        assert!(!keys::is_unlocked(db));
    }

    fn failures(db: &Path) -> u32 {
        folio_store::LockoutStore::for_notebook(db).load().failures
    }

    #[test]
    fn labels_round_trip_and_reject_other_shapes() {
        let l = label(NS, NB, "abcd");
        assert_eq!(parse_label(&l), Some((NS, NB, "abcd")));
        assert_eq!(parse_label("windows-hello"), None);
        assert_eq!(parse_label("folio-quick/1/a/b"), None);
        assert_eq!(parse_label("folio-quick/1/a/b/c/d"), None);
    }

    #[test]
    fn enable_then_unlock_without_the_password() {
        let (_d, db) = notebook();
        let ss = FakeStore::default();
        assert_eq!(enable_in(&ss, NS, &db, NB, PW, "r").unwrap(), Method::Keyring);
        assert_eq!(own_slots_in(&db, NS, NB).len(), 1);
        lock(&db);
        unlock_in(&ss, NS, &db, NB, "r").unwrap();
        assert!(keys::is_unlocked(&db));
        // The password still works.
        lock(&db);
        keys::unlock_with_password(&db, PW).unwrap();
    }

    #[test]
    fn enabling_asks_for_the_right_password_and_counts_a_wrong_one() {
        let (_d, db) = notebook();
        let ss = FakeStore::default();
        let e = enable_in(&ss, NS, &db, NB, "otra", "r").unwrap_err();
        assert!(matches!(e.downcast_ref::<CryptoError>(), Some(CryptoError::WrongPassword)));
        assert_eq!(failures(&db), 1);
        assert_eq!(ss.prompts.load(Ordering::SeqCst), 0, "no system prompt before the password is right");
        assert!(own_slots_in(&db, NS, NB).is_empty());
    }

    #[test]
    fn a_cancelled_or_unavailable_system_leaves_nothing_behind() {
        let (_d, db) = notebook();
        let ss = FakeStore::default();
        ss.cancel.store(true, Ordering::SeqCst);
        let e = enable_in(&ss, NS, &db, NB, PW, "r").unwrap_err();
        assert_eq!(e.downcast_ref::<QuickError>(), Some(&QuickError::Cancelled));
        assert!(own_slots_in(&db, NS, NB).is_empty());
        ss.cancel.store(false, Ordering::SeqCst);
        ss.unavailable.store(true, Ordering::SeqCst);
        let e = enable_in(&ss, NS, &db, NB, PW, "r").unwrap_err();
        assert!(matches!(e.downcast_ref::<QuickError>(), Some(QuickError::Unavailable(_))));
        assert!(ss.entries.lock().unwrap().is_empty());
    }

    #[test]
    fn enabling_again_replaces_the_old_slot_and_entry() {
        let (_d, db) = notebook();
        let ss = FakeStore::default();
        enable_in(&ss, NS, &db, NB, PW, "r").unwrap();
        let first = own_slots_in(&db, NS, NB)[0].reference.clone();
        enable_in(&ss, NS, &db, NB, PW, "r").unwrap();
        let own = own_slots_in(&db, NS, NB);
        assert_eq!(own.len(), 1);
        assert_ne!(own[0].reference, first);
        assert!(!ss.exists(&first));
        assert_eq!(ss.entries.lock().unwrap().len(), 1);
    }

    #[test]
    fn disable_removes_the_slot_and_the_entry() {
        let (_d, db) = notebook();
        let ss = FakeStore::default();
        enable_in(&ss, NS, &db, NB, PW, "r").unwrap();
        disable_in(&ss, NS, &db, NB).unwrap();
        assert!(own_slots_in(&db, NS, NB).is_empty());
        assert!(ss.entries.lock().unwrap().is_empty());
        lock(&db);
        let e = unlock_in(&ss, NS, &db, NB, "r").unwrap_err();
        assert_eq!(e.downcast_ref::<QuickError>(), Some(&QuickError::NotEnabled));
    }

    #[test]
    fn revoked_entries_make_quick_unlock_fail_without_counting_and_tidy_cleans_up() {
        let (_d, db) = notebook();
        let ss = FakeStore::default();
        enable_in(&ss, NS, &db, NB, PW, "r").unwrap();
        lock(&db);
        // The notebook goes to the trash (locked): only the system entries can go.
        for o in own_slots_in(&db, NS, NB) {
            ss.delete(&o.reference).unwrap();
        }
        let e = unlock_in(&ss, NS, &db, NB, "r").unwrap_err();
        assert_eq!(e.downcast_ref::<QuickError>(), Some(&QuickError::Missing));
        assert_eq!(failures(&db), 0);
        keys::unlock_with_password(&db, PW).unwrap();
        tidy_in(&ss, NS, &db, NB).unwrap();
        assert!(own_slots_in(&db, NS, NB).is_empty());
    }

    #[test]
    fn cancelling_the_prompt_is_not_a_failed_attempt() {
        let (_d, db) = notebook();
        let ss = FakeStore::default();
        enable_in(&ss, NS, &db, NB, PW, "r").unwrap();
        lock(&db);
        ss.cancel.store(true, Ordering::SeqCst);
        for _ in 0..6 {
            assert!(unlock_in(&ss, NS, &db, NB, "r").is_err());
        }
        assert_eq!(failures(&db), 0);
        assert!(!keys::is_unlocked(&db));
    }

    #[test]
    fn a_wrong_key_counts_and_the_limiter_blocks_quick_unlock_too() {
        let (_d, db) = notebook();
        let ss = FakeStore::default();
        enable_in(&ss, NS, &db, NB, PW, "r").unwrap();
        lock(&db);
        ss.corrupt.store(true, Ordering::SeqCst);
        for _ in 0..4 {
            let e = unlock_in(&ss, NS, &db, NB, "r").unwrap_err();
            assert!(matches!(e.downcast_ref::<CryptoError>(), Some(CryptoError::WrongKey)), "{e:#}");
        }
        assert_eq!(failures(&db), 4);
        // A wait is pending now: even the right key is refused without asking the system.
        ss.corrupt.store(false, Ordering::SeqCst);
        let before = ss.prompts.load(Ordering::SeqCst);
        let e = unlock_in(&ss, NS, &db, NB, "r").unwrap_err();
        assert!(matches!(e.downcast_ref::<CryptoError>(), Some(CryptoError::LockedOut { .. })));
        assert_eq!(ss.prompts.load(Ordering::SeqCst), before, "no system prompt while the limiter waits");
        assert!(!keys::is_unlocked(&db));
    }

    #[test]
    fn other_builds_and_copied_folders_never_use_the_slot() {
        let (_d, db) = notebook();
        let ss = FakeStore::default();
        enable_in(&ss, NS, &db, NB, PW, "r").unwrap();
        lock(&db);
        // Nightly (another namespace) sees nothing; a copy in another folder sees nothing.
        let e = unlock_in(&ss, "app.folio.nightly", &db, NB, "r").unwrap_err();
        assert_eq!(e.downcast_ref::<QuickError>(), Some(&QuickError::NotEnabled));
        let e = unlock_in(&ss, NS, &db, "99999999-2222-4333-8444-555555555555", "r").unwrap_err();
        assert_eq!(e.downcast_ref::<QuickError>(), Some(&QuickError::NotEnabled));
        // A slot relabelled for another folder would not unwrap: the folder id is in the associated data.
        let slot = &own_slots_in(&db, NS, NB)[0];
        let k = *ss.entries.lock().unwrap().get(&slot.reference).unwrap();
        assert!(unwrap_with_key(&k, &slot.blob, &context(NS, "otra", &slot.reference)).is_none());
        assert!(unwrap_with_key(&k, &slot.blob, &context("app.folio.nightly", NB, &slot.reference)).is_none());
    }

    #[test]
    fn a_copied_folder_drops_the_stray_slot_without_touching_the_original_entry() {
        let (_d, db) = notebook();
        let ss = FakeStore::default();
        enable_in(&ss, NS, &db, NB, PW, "r").unwrap();
        let copy_id = "copy-folder";
        // The copy is unlocked with its password and tidied: the original's slot goes, its entry stays.
        tidy_in(&ss, NS, &db, copy_id).unwrap();
        assert!(own_slots_in(&db, NS, NB).is_empty());
        assert_eq!(ss.entries.lock().unwrap().len(), 1);
    }

    #[test]
    fn state_reports_on_only_with_the_entry() {
        let (_d, db) = notebook();
        let ss = FakeStore::default();
        let st = |ss: &FakeStore| {
            let own = own_slots_in(&db, NS, NB);
            own.last().is_some_and(|s| ss.exists(&s.reference))
        };
        assert!(!st(&ss));
        enable_in(&ss, NS, &db, NB, PW, "r").unwrap();
        assert!(st(&ss));
        ss.entries.lock().unwrap().clear();
        assert!(!st(&ss));
    }

    #[test]
    fn changing_the_password_keeps_the_key_so_the_app_revokes_it() {
        // The DEK does not change with the password: without revoking, the slot would still open it.
        let (_d, db) = notebook();
        let ss = FakeStore::default();
        enable_in(&ss, NS, &db, NB, PW, "r").unwrap();
        keys::change_password(&db, PW, "otra contraseña larga").unwrap();
        lock(&db);
        unlock_in(&ss, NS, &db, NB, "r").unwrap();
        // What the app does after a change (`keys::change_password` callers): disable.
        disable_in(&ss, NS, &db, NB).unwrap();
        lock(&db);
        assert!(unlock_in(&ss, NS, &db, NB, "r").is_err());
    }

    /// The real Secret Service, end to end (Linux CI runs it under `dbus-run-session` with gnome-keyring:
    /// `tools/ci/quick_unlock_keyring.sh`). Ignored by default: it needs a keyring.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore]
    fn real_secret_service_round_trip() {
        let ss = system();
        assert!(matches!(ss.availability(), Availability::Ready(Method::Keyring)), "{:?}", ss.availability());
        let (_d, db) = notebook();
        let ns = namespace();
        enable_in(ss, ns, &db, NB, PW, "prueba").unwrap();
        let slot = own_slots_in(&db, ns, NB).pop().unwrap();
        assert!(ss.exists(&slot.reference));
        lock(&db);
        unlock_in(ss, ns, &db, NB, "prueba").unwrap();
        assert!(keys::is_unlocked(&db));
        disable_in(ss, ns, &db, NB).unwrap();
        assert!(!ss.exists(&slot.reference));
        assert_eq!(ss.release(&slot.reference, "prueba").unwrap_err(), QuickError::Missing);
    }

    /// macOS on CI: everything but the Touch ID / password question (nobody can answer it there). Run with a
    /// throwaway default keychain (.github/workflows/ci.yml).
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn real_keychain_round_trip() {
        let ss = system();
        println!("availability: {:?}", ss.availability());
        let reference = format!("ci-{:x}", u64::from_le_bytes(folio_store::crypto::random_bytes::<8>()));
        assert!(!ss.exists(&reference));
        assert_eq!(ss.release(&reference, "prueba").unwrap_err(), QuickError::Missing);
        let key = zeroize::Zeroizing::new(folio_store::crypto::random_bytes::<32>());
        sys::put(&reference, &key).unwrap();
        assert!(ss.exists(&reference));
        assert_eq!(&sys::take(&reference).unwrap()[..], &key[..]);
        ss.delete(&reference).unwrap();
        assert!(!ss.exists(&reference));
        assert_eq!(sys::take(&reference).unwrap_err(), QuickError::Missing);
        ss.delete(&reference).unwrap();
    }

    /// For tools/ci/quick_unlock_keyring.sh: an encrypted notebook in `FOLIO_QUICK_E2E_DIR` with quick unlock
    /// already on in the real Secret Service, so the app under Xvfb only has to be opened and clicked.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore]
    fn ci_seed_notebook_with_quick_unlock() {
        let Ok(dir) = std::env::var("FOLIO_QUICK_E2E_DIR") else { return };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let made = crate::opener::create_notebook_with(&dir, "Llavero", "leaf", Some((PW, KdfParams::insecure_fast_for_tests())), false).unwrap();
        let db = made.info.db;
        enable(system(), &db, &folder_id(&db).unwrap(), PW, "prueba").unwrap();
        lock(&db);
        println!("seeded {}", db.display());
    }
}
