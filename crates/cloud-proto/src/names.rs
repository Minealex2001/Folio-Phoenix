//! The name an account gives each of its notebooks in the cloud (C3c). Each member has its own: it is
//! sealed with a key from that account's AK, so neither the server nor the other members read it.
//!
//! `wrap` (`crypto.rs`) of `length (u16 BE) || UTF-8 name || zeros`, padded to 64, 256 or 1024 bytes:
//! the server learns which of the three, not the length. The AD names the account and the notebook, so a
//! name moved to another notebook does not open.

use uuid::Uuid;

use crate::account::AccountKey;
use crate::crypto::{self, KeyError, WRAP_OVERHEAD};

const NAME_AD: &[u8] = b"folio-cloud/notebook-name/v1\0";
const TIERS: [usize; 3] = [64, 256, 1024];
/// Longest name kept, in bytes of UTF-8; a longer one is cut at a character.
pub const MAX_NAME: usize = TIERS[2] - 2;

fn ad(account: Uuid, notebook: Uuid) -> Vec<u8> {
    [NAME_AD, account.as_bytes(), notebook.as_bytes()].concat()
}

/// Whether a sealed name has one of the sizes there are (what the server checks).
pub fn valid_len(sealed: usize) -> bool {
    TIERS.iter().any(|t| sealed == t + WRAP_OVERHEAD)
}

/// `length (u16 BE) || name || zeros`, in one of the sizes there are.
pub(crate) fn pack(name: &str) -> Vec<u8> {
    let mut end = name.len().min(MAX_NAME);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    let name = &name.as_bytes()[..end];
    let tier = TIERS.into_iter().find(|t| name.len() + 2 <= *t).expect("cut to the largest");
    let mut plain = Vec::with_capacity(tier);
    plain.extend_from_slice(&(name.len() as u16).to_be_bytes());
    plain.extend_from_slice(name);
    plain.resize(tier, 0);
    plain
}

pub(crate) fn unpack(plain: &[u8]) -> Result<String, KeyError> {
    let n = u16::from_be_bytes(plain.get(..2).ok_or(KeyError::Malformed)?.try_into().expect("two bytes")) as usize;
    String::from_utf8(plain.get(2..2 + n).ok_or(KeyError::Malformed)?.to_vec()).map_err(|_| KeyError::Malformed)
}

pub fn seal(ak: &AccountKey, account: Uuid, notebook: Uuid, name: &str) -> Vec<u8> {
    crypto::wrap(&ak.names_key(account), &ad(account, notebook), &pack(name))
}

pub fn open(ak: &AccountKey, account: Uuid, notebook: Uuid, sealed: &[u8]) -> Result<String, KeyError> {
    if !valid_len(sealed.len()) {
        return Err(KeyError::Malformed);
    }
    let plain = ak.try_each(|ak| crypto::unwrap(&ak.names_key(account), &ad(account, notebook), sealed, sealed.len() - WRAP_OVERHEAD))?;
    unpack(&plain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn names_open_only_for_their_account_and_notebook() {
        let ak = AccountKey::generate();
        let (a, b, nb, nb2) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let s = seal(&ak, a, nb, "Trabajo · 2026");
        assert_eq!(open(&ak, a, nb, &s).unwrap(), "Trabajo · 2026");
        assert_eq!(open(&ak, a, nb2, &s).unwrap_err(), KeyError::Open);
        assert_eq!(open(&ak, b, nb, &s).unwrap_err(), KeyError::Open);
        assert_eq!(open(&AccountKey::generate(), a, nb, &s).unwrap_err(), KeyError::Open);
        // Names of different lengths look the same.
        assert_eq!(seal(&ak, a, nb, "").len(), seal(&ak, a, nb, &"x".repeat(62)).len());
        assert_ne!(seal(&ak, a, nb, "").len(), seal(&ak, a, nb, &"x".repeat(63)).len());
        // A name too long is cut at a character.
        let long = open(&ak, a, nb, &seal(&ak, a, nb, &"ñ€".repeat(400))).unwrap();
        assert!(long.len() <= MAX_NAME && long.len() > MAX_NAME - 4 && "ñ€".repeat(400).starts_with(&long));
    }

    proptest! {
        #[test]
        fn any_name_round_trips(name in "\\PC{0,200}") {
            let (ak, a, nb) = (AccountKey::from_bytes(&[7; 32]), Uuid::from_bytes([1; 16]), Uuid::from_bytes([2; 16]));
            let s = seal(&ak, a, nb, &name);
            prop_assert!(valid_len(s.len()));
            prop_assert_eq!(open(&ak, a, nb, &s).unwrap(), name);
        }

        #[test]
        fn never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..1200)) {
            let _ = open(&AccountKey::from_bytes(&[7; 32]), Uuid::nil(), Uuid::nil(), &bytes);
        }
    }
}
