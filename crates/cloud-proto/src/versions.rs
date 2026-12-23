//! A page's versions in the cloud (C4). Each is one sealed object ([`crate::Kind::Version`]: its `aux` is the
//! version's id and its counter, when it was taken, in ms) and a small card saying what it is, so that a device
//! lists them without downloading them.
//!
//! The card is `wrap` (`crypto.rs`) of `length (u16 BE) || CBOR || zeros`, padded to 256, 1024 or 2048 bytes, with a
//! key of its own of the notebook's epoch; its AD names the notebook, the epoch and the version.
//!
//! The server sees of a version: its size, when it was taken and which device sent it. Not of which page it is.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::NotebookKeys;
use crate::crypto::{self, KeyError, WRAP_OVERHEAD};

const ABOUT_AD: &[u8] = b"folio-cloud/version-about/v1\0";
const TIERS: [usize; 3] = [256, 1024, 2048];
/// The longest title and label of a card, in characters; a longer one is cut.
pub const MAX_TEXT: usize = 80;

/// What a version is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    pub page: String,
    pub title: String,
    /// `SnapshotReason::as_str` of `folio-store`.
    pub reason: String,
    pub label: Option<String>,
    pub blocks: u32,
    /// The name of the device it was taken on.
    pub device: String,
}

fn ad(keys: &NotebookKeys, version: Uuid) -> Vec<u8> {
    [ABOUT_AD, keys.notebook.as_bytes(), &keys.epoch.to_be_bytes(), version.as_bytes()].concat()
}

fn cut(s: &str) -> String {
    s.chars().take(MAX_TEXT).collect()
}

/// Whether a sealed card has one of the sizes there are (what the server checks).
pub fn valid_len(sealed: usize) -> bool {
    TIERS.iter().any(|t| sealed == t + WRAP_OVERHEAD)
}

pub fn seal_about(keys: &NotebookKeys, version: Uuid, about: &About) -> Result<Vec<u8>, KeyError> {
    let a = About { title: cut(&about.title), label: about.label.as_deref().map(cut), device: cut(&about.device), ..about.clone() };
    let mut body = Vec::new();
    ciborium::into_writer(&a, &mut body).map_err(|_| KeyError::Malformed)?;
    let tier = TIERS.into_iter().find(|t| body.len() + 2 <= *t).ok_or(KeyError::Malformed)?;
    let mut plain = Vec::with_capacity(tier);
    plain.extend_from_slice(&(body.len() as u16).to_be_bytes());
    plain.extend_from_slice(&body);
    plain.resize(tier, 0);
    Ok(crypto::wrap(&keys.about, &ad(keys, version), &plain))
}

pub fn open_about(keys: &NotebookKeys, version: Uuid, sealed: &[u8]) -> Result<About, KeyError> {
    if !valid_len(sealed.len()) {
        return Err(KeyError::Malformed);
    }
    let plain = crypto::unwrap(&keys.about, &ad(keys, version), sealed, sealed.len() - WRAP_OVERHEAD)?;
    let n = u16::from_be_bytes([plain[0], plain[1]]) as usize;
    ciborium::from_reader(plain.get(2..2 + n).ok_or(KeyError::Malformed)?).map_err(|_| KeyError::Malformed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_opens_only_for_its_version_and_epoch() {
        let (nb, v) = (Uuid::new_v4(), Uuid::new_v4());
        let secret = NotebookKeys::random_secret();
        let k = NotebookKeys::derive(&secret, nb, 1);
        let a = About { page: "p1".into(), title: "ñ€😀".repeat(200), reason: "manual".into(), label: Some("x".into()), blocks: 3, device: "PC".into() };
        let s = seal_about(&k, v, &a).unwrap();
        assert!(valid_len(s.len()));
        let got = open_about(&k, v, &s).unwrap();
        assert_eq!((got.page.as_str(), got.title.chars().count(), got.blocks, got.device.as_str()), ("p1", MAX_TEXT, 3, "PC"));
        assert_eq!(open_about(&k, Uuid::new_v4(), &s).unwrap_err(), KeyError::Open);
        assert_eq!(open_about(&NotebookKeys::derive(&secret, nb, 2), v, &s).unwrap_err(), KeyError::Open);
        // Short cards look alike.
        let b = About { title: "a".into(), label: None, ..a.clone() };
        assert_eq!(seal_about(&k, v, &b).unwrap().len(), 256 + WRAP_OVERHEAD);
    }
}
