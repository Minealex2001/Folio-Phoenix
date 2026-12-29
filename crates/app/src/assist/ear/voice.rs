//! «Solo mi voz»: the voice that «Oye Quill» learnt. Only numbers, in the keyring of this computer: nothing of it is in Folio's
//! files, goes to other devices, is shown or is written in the log. Without a keyring, only until Folio is closed.
//!
//! A keyring can block (a locked one may ask): away from the interface's thread, but for [`known`].

use std::sync::{Mutex, OnceLock};

use folio_meeting::wake::Voice;
use folio_secrets::{MemoryStore, SecretStore, SystemKeyring};

use crate::acct_secrets::{KeyringState, probe_keyring};

const KEY: &str = "assist/voice";

/// `None`: it has not been looked for yet.
static KNOWN: Mutex<Option<Option<Voice>>> = Mutex::new(None);

fn stores() -> &'static (SystemKeyring, MemoryStore) {
    static S: OnceLock<(SystemKeyring, MemoryStore)> = OnceLock::new();
    S.get_or_init(|| (SystemKeyring::new(folio_update::identity().bundle_id), MemoryStore::new()))
}

fn store() -> &'static dyn SecretStore {
    let (keyring, session) = stores();
    if probe_keyring() == KeyringState::Available { keyring } else { session }
}

fn set(v: Option<Voice>) {
    *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some(v);
}

pub fn known() -> Option<Option<Voice>> {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// It is kept only until Folio is closed.
pub fn passing() -> bool {
    crate::acct_secrets::keyring_state() == KeyringState::Missing
}

pub fn load() {
    let v = store().get(KEY).unwrap_or_else(|e| {
        crate::diag::warn("assistant: the keyring did not answer", &[("error", crate::diag::err(&e))]);
        None
    });
    set(v.and_then(|b| Voice::from_bytes(&b)));
}

pub fn keep(v: Voice) -> bool {
    let r = store().put(KEY, &v.to_bytes());
    if let Err(e) = &r {
        crate::diag::warn("assistant: the keyring did not keep the voice", &[("error", crate::diag::err(e))]);
        return false;
    }
    set(Some(v));
    true
}

pub fn forget() -> bool {
    let r = store().delete(KEY);
    if let Err(e) = &r {
        crate::diag::warn("assistant: the keyring did not forget the voice", &[("error", crate::diag::err(e))]);
        return false;
    }
    set(None);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_kept_and_forgotten() {
        // SAFETY: the tests that touch it all set it to the same.
        unsafe { std::env::set_var("FOLIO_TEST_NO_KEYRING", "1") };
        let v = Voice::from_bytes(&[1, 1, 2, 0, 127, 0]).unwrap();
        assert!(keep(v.clone()));
        set(None);
        load();
        assert_eq!(known(), Some(Some(v)));
        assert!(passing());
        assert!(forget());
        load();
        assert_eq!(known(), Some(None));
    }
}
