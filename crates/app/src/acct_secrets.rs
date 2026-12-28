//! Where a calendar account keeps its password or token (decided by the owner, 2026-12-12):
//! the system keyring; without one, encrypted inside the notebook, but only when the notebook is
//! encrypted; otherwise only in memory for this session (the account then asks to sign in again
//! the next time Folio opens). Never in clear text on disk.
//!
//! The keyring is probed once per run on a background thread (a Linux session without a Secret
//! Service answers «no» in milliseconds; a locked keyring may prompt, see `folio-secrets`). The
//! entry names carry the notebook id, so two notebooks never share an account's secret.

use folio_i18n::{tr, tr_static};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use web_time::Duration;

use folio_secrets::{MemoryStore, Place, SecretError, SecretErrorKind, SecretStore, SystemKeyring};
use zeroize::Zeroizing;

use crate::writer::WriterHandle;

/// What the keyring probe found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyringState {
    /// Not probed yet (or the probe is running).
    Unknown,
    Available,
    Missing,
}

struct Shared {
    keyring: Arc<SystemKeyring>,
    state: Mutex<KeyringState>,
    session: Arc<MemoryStore>,
}

fn shared() -> &'static Shared {
    static S: OnceLock<Shared> = OnceLock::new();
    S.get_or_init(|| Shared {
        keyring: Arc::new(SystemKeyring::new(folio_update::identity().bundle_id)),
        state: Mutex::new(KeyringState::Unknown),
        session: Arc::new(MemoryStore::new()),
    })
}

/// What is known about the keyring now (does not block).
pub fn keyring_state() -> KeyringState {
    *shared().state.lock().unwrap_or_else(|e| e.into_inner())
}

/// Probe the keyring (blocking; at most the probe's own time-out). Run it off the UI thread.
pub fn probe_keyring() -> KeyringState {
    let s = shared();
    if let KeyringState::Available | KeyringState::Missing = keyring_state() {
        return keyring_state();
    }
    let found = if std::env::var_os("FOLIO_TEST_NO_KEYRING").is_some() {
        KeyringState::Missing
    } else {
        match s.keyring.probe() {
            Ok(()) => KeyringState::Available,
            Err(e) => {
                let why = match e.kind {
                    SecretErrorKind::Unavailable => "unavailable",
                    SecretErrorKind::NotAllowed => "not allowed",
                    _ => "other",
                };
                crate::diag::info("keyring: no system keyring", &[("why", crate::diag::Value::Word(why))]);
                KeyringState::Missing
            }
        }
    };
    *s.state.lock().unwrap_or_else(|e| e.into_inner()) = found;
    found
}

/// The secrets inside a notebook (`secrets` table). Reads go through a read connection, writes
/// through the writer, so nothing races the notebook's own saves.
pub struct NotebookSecrets {
    db: PathBuf,
    writer: WriterHandle,
}

const WAIT: Duration = Duration::from_secs(10);

fn store_err(e: impl std::fmt::Display) -> SecretError {
    // The store's messages never carry values (see folio-store::secrets).
    SecretError::new(SecretErrorKind::Other, tr!("cal-secrets-store-error", detail = e.to_string()))
}

impl SecretStore for NotebookSecrets {
    fn place(&self) -> Place {
        Place::Notebook
    }
    fn get(&self, key: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        let store = crate::opener::open_reader(&self.db).map_err(store_err)?;
        store.secret_get(key).map_err(store_err)
    }
    fn put(&self, key: &str, value: &[u8]) -> Result<(), SecretError> {
        let (key, value) = (key.to_string(), Zeroizing::new(value.to_vec()));
        self.writer
            .run_job_now("secret", move |s| s.secret_put(&key, &value))
            .recv_timeout(WAIT)
            .map_err(|_| store_err(tr!("cal-secrets-no-answer")))?
            .map_err(store_err)
    }
    fn delete(&self, key: &str) -> Result<(), SecretError> {
        let key = key.to_string();
        self.writer
            .run_job_now("secret", move |s| s.secret_delete(&key))
            .recv_timeout(WAIT)
            .map_err(|_| store_err(tr!("cal-secrets-no-answer")))?
            .map_err(store_err)
    }
}

/// Where a new account's secret goes, in order of preference. `probe_keyring` must have run.
pub fn best_place(notebook_encrypted: bool) -> Place {
    match keyring_state() {
        KeyringState::Available => Place::Keyring,
        _ if notebook_encrypted => Place::Notebook,
        _ => Place::Session,
    }
}

/// The system keyring, if there is one (`probe_keyring` must have run): for what belongs to no notebook.
pub fn keyring() -> Option<Arc<dyn SecretStore>> {
    (keyring_state() == KeyringState::Available).then(|| shared().keyring.clone() as Arc<dyn SecretStore>)
}

/// The store for a place. `Notebook` needs the notebook's database and writer.
pub fn store_for(place: Place, db: &std::path::Path, writer: &WriterHandle) -> Arc<dyn SecretStore> {
    let s = shared();
    match place {
        Place::Keyring => s.keyring.clone(),
        Place::Notebook => Arc::new(NotebookSecrets { db: db.to_path_buf(), writer: writer.clone() }),
        Place::Session => s.session.clone(),
    }
}

/// Delete a secret of a notebook that is not open (it has no writer).
pub fn delete_closed(place: Place, db: &std::path::Path, key: &str) -> Result<(), SecretError> {
    let s = shared();
    match place {
        Place::Keyring => s.keyring.delete(key),
        Place::Notebook => crate::opener::open_reader(db).and_then(|mut s| s.secret_delete(key)).map(|_| ()).map_err(store_err),
        Place::Session => s.session.delete(key),
    }
}

/// How a place is named in the account's config (`"secret": "keyring"`).
pub fn place_key(p: Place) -> &'static str {
    match p {
        Place::Keyring => "keyring",
        Place::Notebook => "notebook",
        Place::Session => "session",
    }
}

pub fn place_of(key: &str) -> Place {
    match key {
        "keyring" => Place::Keyring,
        "notebook" => Place::Notebook,
        _ => Place::Session,
    }
}

/// The sentence Ajustes shows under «Dónde se guarda el acceso» (mockup: integraciones, frame 5).
pub fn place_text(p: Place) -> (&'static str, &'static str) {
    match p {
        Place::Keyring => (
            tr_static!("cal-secrets-keyring"),
            tr_static!("cal-secrets-keyring-note"),
        ),
        Place::Notebook => (
            tr_static!("cal-secrets-notebook"),
            tr_static!("cal-secrets-notebook-note"),
        ),
        Place::Session => (
            tr_static!("cal-secrets-session"),
            tr_static!("cal-secrets-session-note"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_round_trip_and_the_best_one_follows_the_rules() {
        for p in [Place::Keyring, Place::Notebook, Place::Session] {
            assert_eq!(place_of(place_key(p)), p);
        }
        assert_eq!(place_of("algo raro"), Place::Session);
        // Without a probe the keyring is not assumed.
        if keyring_state() == KeyringState::Unknown {
            assert_eq!(best_place(true), Place::Notebook);
            assert_eq!(best_place(false), Place::Session);
        }
    }
}
