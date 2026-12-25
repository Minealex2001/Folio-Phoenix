//! What an account's person likes, in all their devices: the settings of Folio that are not of a notebook nor of a
//! computer, and the keys of the AI providers. One document per account, sealed with a key from its AK: the server
//! keeps its bytes and its revision, and learns only which of a few sizes it has.
//!
//! Each setting goes by itself, with when it was changed and where, so that two devices that change different ones
//! never bother each other. What each one means, and who wins, is the apps' (`folio_sync::settings`).
//!
//! `wrap` (`crypto.rs`) of `length (u32 BE) || CBOR of [`Doc`] || zeros`, padded to one of [`TIERS`].

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::{Zeroize as _, Zeroizing};

use crate::account::AccountKey;
use crate::crypto::{self, KeyError, WRAP_OVERHEAD};

const AD: &[u8] = b"folio-cloud/account-settings/v1\0";
const TIERS: [usize; 4] = [4 << 10, 16 << 10, 64 << 10, 256 << 10];

/// A value somebody gave a setting.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    /// JSON. Empty: as Folio comes, or the thing is no longer there.
    pub v: String,
    pub at_ms: i64,
    pub device: Uuid,
    /// The device's name then.
    pub name: String,
}

impl Drop for Said {
    fn drop(&mut self) {
        self.v.zeroize();
    }
}

// Some are keys: never in a log.
impl std::fmt::Debug for Said {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Said(at {} by {})", self.at_ms, self.device)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub now: Said,
    /// The same setting was changed in another device, neither knowing of the other: what was not taken, until the
    /// person says which one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<Said>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doc {
    pub items: BTreeMap<String, Item>,
}

fn ad(account: Uuid) -> Vec<u8> {
    [AD, account.as_bytes()].concat()
}

/// Whether a sealed document has one of the sizes there are (what the server checks).
pub fn valid_len(sealed: usize) -> bool {
    TIERS.iter().any(|t| sealed == t + WRAP_OVERHEAD)
}

impl Doc {
    /// `None`: too much for one document.
    pub fn seal(&self, ak: &AccountKey, account: Uuid) -> Option<Vec<u8>> {
        // Room for the largest from the start: growing would leave copies behind.
        let mut plain = Zeroizing::new(Vec::with_capacity(TIERS[3] + 4));
        plain.extend_from_slice(&[0; 4]);
        ciborium::into_writer(self, &mut *plain).ok()?;
        let n = plain.len() - 4;
        let tier = TIERS.into_iter().find(|t| plain.len() <= *t)?;
        plain[..4].copy_from_slice(&(n as u32).to_be_bytes());
        plain.resize(tier, 0);
        Some(crypto::wrap(&ak.settings_key(account), &ad(account), &plain))
    }

    pub fn open(ak: &AccountKey, account: Uuid, sealed: &[u8]) -> Result<Doc, KeyError> {
        if !valid_len(sealed.len()) {
            return Err(KeyError::Malformed);
        }
        let plain = ak.try_each(|ak| crypto::unwrap(&ak.settings_key(account), &ad(account), sealed, sealed.len() - WRAP_OVERHEAD))?;
        let n = u32::from_be_bytes(plain[..4].try_into().expect("four bytes")) as usize;
        ciborium::from_reader(plain.get(4..4usize.saturating_add(n)).ok_or(KeyError::Malformed)?).map_err(|_| KeyError::Malformed)
    }
}

/// What a device notes of a value to know later whether it is another, without keeping it (some are keys). It never leaves
/// the device, and a new account key does not change it.
pub fn digest(ak: &AccountKey, account: Uuid, key: &str, v: &str) -> String {
    let d = crypto::hkdf32(v.as_bytes(), &ak.first().settings_key(account)[..], &[b"noted\0", key.as_bytes()]);
    d[..12].iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(v: &str) -> Doc {
        let said = Said { v: v.into(), at_ms: 5, device: Uuid::from_bytes([1; 16]), name: "PC".into() };
        Doc { items: [("app.accent".to_string(), Item { now: said.clone(), other: Some(said) })].into() }
    }

    #[test]
    fn it_opens_only_for_its_account_and_says_only_its_size() {
        let (ak, a) = (AccountKey::generate(), Uuid::new_v4());
        let s = doc("\"blue\"").seal(&ak, a).unwrap();
        assert!(valid_len(s.len()));
        assert_eq!(Doc::open(&ak, a, &s).unwrap(), doc("\"blue\""));
        assert_eq!(Doc::open(&ak, Uuid::new_v4(), &s).unwrap_err(), KeyError::Open);
        assert_eq!(Doc::open(&AccountKey::generate(), a, &s).unwrap_err(), KeyError::Open);
        assert_eq!(Doc::default().seal(&ak, a).unwrap().len(), s.len());
        assert_eq!(doc(&"x".repeat(200 << 10)).seal(&ak, a), None);
        assert!(Doc::open(&ak, a, &s[1..]).is_err() && Doc::open(&ak, a, &[]).is_err());
        assert!(!format!("{:?}", doc("secret")).contains("secret"));
        assert_ne!(digest(&ak, a, "k", "a"), digest(&ak, a, "k", "b"));
        assert_ne!(digest(&ak, a, "k", "a"), digest(&ak, a, "l", "a"));
    }
}
