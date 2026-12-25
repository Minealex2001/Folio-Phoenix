//! A notebook's backup in the cloud (C4): the `.foliobackup` file Folio makes, sealed in pieces with a key from
//! the **account** key, not the notebook's. So it still opens when the notebook is no longer in the cloud, or its
//! keys changed: what a backup is for. (The backup of a notebook with a password is besides encrypted with it:
//! the account key alone does not open that one.)
//!
//! - Each piece is `wrap` (`crypto.rs`) of [`PIECE`] bytes of the file; the last one is filled with zeros up to a
//!   multiple of 64 KiB. Its AD names the account, the backup, the piece and how many there are, so none can be
//!   moved, left out or taken from another backup.
//! - The card ([`About`]) is `wrap` of its CBOR, padded to 1024 bytes. It carries the file's real length and SHA-256.
//!
//! The server sees: whose it is, of which notebook, when it came and its size in steps of 64 KiB.

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::account::AccountKey;
use crate::crypto::{self, KeyError, WRAP_OVERHEAD};

/// The file's bytes in each piece but the last.
pub const PIECE: usize = 8 * 1024 * 1024;
const STEP: usize = 64 * 1024;
/// The most pieces of a backup (64 GiB).
pub const MAX_PIECES: u32 = 8192;
const ABOUT: usize = 1024;
/// The size of a sealed card.
pub const ABOUT_LEN: usize = ABOUT + WRAP_OVERHEAD;
const PIECE_AD: &[u8] = b"folio-cloud/backup-piece/v1\0";
const ABOUT_AD: &[u8] = b"folio-cloud/backup-about/v1\0";

/// What a backup is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    /// The notebook's name.
    pub name: String,
    /// Bytes of the file.
    pub len: u64,
    #[serde(with = "serde_bytes")]
    pub sha256: Vec<u8>,
    /// When the file was made, in ms.
    pub made_ms: i64,
    /// It asks for the notebook's password.
    pub locked: bool,
    /// The device it was made on.
    pub device: String,
}

/// How many pieces a file of `len` bytes has.
pub fn pieces(len: u64) -> u64 {
    len.div_ceil(PIECE as u64).max(1)
}

/// What the server keeps of a file of `len` bytes.
pub fn sealed_len(len: u64) -> u64 {
    let n = pieces(len);
    let last = len - (n - 1) * PIECE as u64;
    (n - 1) * PIECE as u64 + last.max(1).next_multiple_of(STEP as u64) + n * WRAP_OVERHEAD as u64
}

fn piece_ad(account: Uuid, backup: Uuid, n: u32, of: u32) -> Vec<u8> {
    [PIECE_AD, account.as_bytes(), backup.as_bytes(), &n.to_be_bytes(), &of.to_be_bytes()].concat()
}

fn about_ad(account: Uuid, backup: Uuid) -> Vec<u8> {
    [ABOUT_AD, account.as_bytes(), backup.as_bytes()].concat()
}

/// Seals and opens one backup.
pub struct Sealer {
    key: Zeroizing<[u8; 32]>,
    /// Of the account keys before this one: only to open.
    former: Vec<Zeroizing<[u8; 32]>>,
    account: Uuid,
    backup: Uuid,
}

impl Sealer {
    pub fn new(ak: &AccountKey, account: Uuid, backup: Uuid) -> Sealer {
        Sealer { key: ak.backup_key(account, backup), former: ak.former().map(|k| k.backup_key(account, backup)).collect(), account, backup }
    }

    fn unwrap(&self, ad: &[u8], sealed: &[u8], len: usize) -> Result<Zeroizing<Vec<u8>>, KeyError> {
        let mut last = Err(KeyError::Open);
        for k in std::iter::once(&self.key).chain(&self.former) {
            last = crypto::unwrap(k, ad, sealed, len);
            if last != Err(KeyError::Open) {
                break;
            }
        }
        last
    }

    /// Piece `n` (from 0) of `of`. Only the last may be short of [`PIECE`].
    pub fn seal(&self, n: u32, of: u32, data: &[u8]) -> Vec<u8> {
        debug_assert!(data.len() == PIECE || n + 1 == of);
        let mut plain = data.to_vec();
        plain.resize(data.len().max(1).next_multiple_of(STEP), 0);
        crypto::wrap(&self.key, &piece_ad(self.account, self.backup, n, of), &plain)
    }

    /// The piece's bytes, the last one still with its zeros: [`About::len`] says where the file ends.
    pub fn open(&self, n: u32, of: u32, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, KeyError> {
        let len = sealed.len().checked_sub(WRAP_OVERHEAD).filter(|l| *l <= PIECE).ok_or(KeyError::Malformed)?;
        self.unwrap(&piece_ad(self.account, self.backup, n, of), sealed, len)
    }

    pub fn seal_about(&self, about: &About) -> Result<Vec<u8>, KeyError> {
        let cut = |s: &str| s.chars().take(120).collect::<String>();
        let a = About { name: cut(&about.name), device: cut(&about.device), ..about.clone() };
        let mut body = Vec::new();
        ciborium::into_writer(&a, &mut body).map_err(|_| KeyError::Malformed)?;
        if body.len() + 2 > ABOUT {
            // (Two names of 120 characters of four bytes: without the device's.)
            return if a.device.is_empty() { Err(KeyError::Malformed) } else { self.seal_about(&About { device: String::new(), ..a }) };
        }
        let mut plain = (body.len() as u16).to_be_bytes().to_vec();
        plain.extend_from_slice(&body);
        plain.resize(ABOUT, 0);
        Ok(crypto::wrap(&self.key, &about_ad(self.account, self.backup), &plain))
    }

    pub fn open_about(&self, sealed: &[u8]) -> Result<About, KeyError> {
        let plain = self.unwrap(&about_ad(self.account, self.backup), sealed, ABOUT)?;
        let n = u16::from_be_bytes([plain[0], plain[1]]) as usize;
        ciborium::from_reader(plain.get(2..2 + n).ok_or(KeyError::Malformed)?).map_err(|_| KeyError::Malformed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_open_only_in_their_place() {
        let ak = AccountKey::generate();
        let (acc, id) = (Uuid::new_v4(), Uuid::new_v4());
        let s = Sealer::new(&ak, acc, id);
        let data = vec![7u8; STEP + 3];
        let sealed = s.seal(1, 2, &data);
        assert_eq!(sealed.len(), 2 * STEP + WRAP_OVERHEAD);
        assert_eq!(s.open(1, 2, &sealed).unwrap()[..data.len()], data[..]);
        for (n, of) in [(0, 2), (1, 3)] {
            assert_eq!(s.open(n, of, &sealed).unwrap_err(), KeyError::Open);
        }
        assert_eq!(Sealer::new(&ak, acc, Uuid::new_v4()).open(1, 2, &sealed).unwrap_err(), KeyError::Open);
        assert_eq!(Sealer::new(&AccountKey::generate(), acc, id).open(1, 2, &sealed).unwrap_err(), KeyError::Open);
        assert_eq!(s.open(0, 1, b"x").unwrap_err(), KeyError::Malformed);
    }

    #[test]
    fn the_size_kept_is_known_before() {
        let s = Sealer::new(&AccountKey::generate(), Uuid::new_v4(), Uuid::new_v4());
        for len in [0usize, 1, STEP, STEP + 1, PIECE, PIECE + 1, PIECE + STEP * 2] {
            let data = vec![1u8; len];
            let of = pieces(len as u64) as u32;
            let total: usize = (0..of).map(|n| s.seal(n, of, &data[n as usize * PIECE..(((n as usize) + 1) * PIECE).min(len)]).len()).sum();
            assert_eq!(total as u64, sealed_len(len as u64), "{len}");
        }
    }

    #[test]
    fn cards_have_one_size() {
        let s = Sealer::new(&AccountKey::generate(), Uuid::new_v4(), Uuid::new_v4());
        let a = About { name: "Trabajo".into(), len: 9, sha256: vec![1; 32], made_ms: 5, locked: true, device: "PC".into() };
        let c = s.seal_about(&a).unwrap();
        assert_eq!((c.len(), s.open_about(&c).unwrap()), (ABOUT_LEN, a.clone()));
        let long = s.seal_about(&About { name: "😀".repeat(300), device: "😀".repeat(300), ..a }).unwrap();
        assert_eq!((long.len(), s.open_about(&long).unwrap().name.chars().count()), (ABOUT_LEN, 120));
    }
}
