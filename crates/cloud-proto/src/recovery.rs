//! Recovery keys of the account and of a notebook in the cloud: the same printable format as the
//! local notebooks' recovery key (`folio_store::crypto::RecoveryKey`), so people meet one format:
//! `XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX`, Crockford base32 of 19 random bytes (152 bits) and a
//! check byte (`SHA-256("folio-recovery-v1" || bytes)[0]`). Input is case-insensitive, dashes and
//! spaces are ignored, `O` reads as `0` and `I`/`L` as `1`.
//!
//! 152 random bits need no stretching: the wrap key is HKDF-SHA256 of the bytes with a label per
//! use ([`RecoveryKey::wrap_key`]), and so is the proof that the server checks ([`RecoveryKey::proof`]).

use sha2::{Digest as _, Sha256};
use uuid::Uuid;
use zeroize::{Zeroize as _, Zeroizing};

use crate::crypto::{KeyError, hkdf32};

const B32: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CHECK_LABEL: &[u8] = b"folio-recovery-v1";
const WRAP_SALT: &[u8] = b"folio-cloud/recovery-wrap/v1";
const PROOF_SALT: &[u8] = b"folio-cloud/recovery-proof/v1";

/// A printable recovery key. Shown once; nothing on the server can reproduce it.
#[derive(Clone, PartialEq, Eq)]
pub struct RecoveryKey {
    bytes: [u8; 19],
}

impl Drop for RecoveryKey {
    fn drop(&mut self) {
        self.bytes.zeroize();
    }
}

impl std::fmt::Debug for RecoveryKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RecoveryKey(..)")
    }
}

fn check_byte(bytes: &[u8; 19]) -> u8 {
    Sha256::new().chain_update(CHECK_LABEL).chain_update(bytes).finalize()[0]
}

impl RecoveryKey {
    pub fn generate() -> RecoveryKey {
        RecoveryKey { bytes: *crate::crypto::random::<19>() }
    }

    /// The 39 characters to show.
    pub fn to_text(&self) -> Zeroizing<String> {
        let mut raw = Zeroizing::new(self.bytes.to_vec());
        raw.push(check_byte(&self.bytes));
        let mut s = String::with_capacity(39);
        let (mut acc, mut bits, mut n) = (0u32, 0u32, 0);
        for b in raw.iter() {
            acc = acc << 8 | *b as u32;
            bits += 8;
            while bits >= 5 {
                bits -= 5;
                if n > 0 && n % 4 == 0 {
                    s.push('-');
                }
                s.push(B32[(acc >> bits & 31) as usize] as char);
                n += 1;
            }
        }
        Zeroizing::new(s)
    }

    /// Parse what someone typed. At most 200 characters are looked at.
    pub fn parse(text: &str) -> Result<RecoveryKey, KeyError> {
        if text.len() > 200 {
            return Err(KeyError::Malformed);
        }
        let mut vals: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::with_capacity(32));
        for c in text.chars() {
            if c == '-' || c.is_whitespace() {
                continue;
            }
            let c = match c.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                x => x,
            };
            let v = B32.iter().position(|&b| b as char == c).ok_or(KeyError::Malformed)?;
            vals.push(v as u8);
        }
        if vals.len() != 32 {
            return Err(KeyError::Malformed);
        }
        let mut raw = Zeroizing::new(Vec::with_capacity(20));
        let (mut acc, mut bits) = (0u32, 0u32);
        for v in vals.iter() {
            acc = acc << 5 | *v as u32;
            bits += 5;
            if bits >= 8 {
                bits -= 8;
                raw.push((acc >> bits & 0xff) as u8);
            }
        }
        let mut bytes = [0u8; 19];
        bytes.copy_from_slice(&raw[..19]);
        if check_byte(&bytes) != raw[19] {
            bytes.zeroize();
            return Err(KeyError::Malformed);
        }
        Ok(RecoveryKey { bytes })
    }

    /// The key that wraps a secret in a recovery slot. `info`: what the slot is and whose
    /// (for example `"account" || account id`).
    pub fn wrap_key(&self, info: &[&[u8]]) -> Zeroizing<[u8; 32]> {
        hkdf32(&self.bytes, WRAP_SALT, info)
    }

    /// Proves to the server that a session holds the account's recovery key (the server keeps its
    /// SHA-256). Another HKDF salt than [`RecoveryKey::wrap_key`]: it says nothing about the key that
    /// opens the slot.
    pub fn proof(&self, account: Uuid) -> Zeroizing<[u8; 32]> {
        hkdf32(&self.bytes, PROOF_SALT, &[account.as_bytes()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_round_trip_and_typos() {
        let k = RecoveryKey::generate();
        let t = k.to_text();
        assert_eq!(t.len(), 39);
        assert_eq!(t.matches('-').count(), 7);
        assert_eq!(RecoveryKey::parse(&t).unwrap(), k);
        assert_eq!(RecoveryKey::parse(&t.to_lowercase().replace('-', " ")).unwrap(), k);
        // One character changed: the check byte catches it (almost always; retry a few positions).
        let mut caught = 0;
        for i in [0usize, 5, 10, 20, 30, 38] {
            let mut c: Vec<char> = t.chars().collect();
            if c[i] == '-' {
                continue;
            }
            c[i] = if c[i] == 'Z' { 'Y' } else { 'Z' };
            if RecoveryKey::parse(&c.iter().collect::<String>()).is_err() {
                caught += 1;
            }
        }
        assert!(caught >= 4);
        assert_eq!(RecoveryKey::parse("ABCD").unwrap_err(), KeyError::Malformed);
        assert_eq!(RecoveryKey::parse(&"A".repeat(500)).unwrap_err(), KeyError::Malformed);
        assert_ne!(*k.wrap_key(&[b"account"]), *k.wrap_key(&[b"notebook"]));
    }

    #[test]
    fn the_proof_is_of_one_account_and_not_the_wrap_key() {
        let (k, a, b) = (RecoveryKey::generate(), Uuid::from_bytes([1; 16]), Uuid::from_bytes([2; 16]));
        assert_eq!(*k.proof(a), *k.proof(a));
        assert_ne!(*k.proof(a), *k.proof(b));
        assert_ne!(*k.proof(a), *RecoveryKey::generate().proof(a));
        assert_ne!(*k.proof(a), *k.wrap_key(&[a.as_bytes()]));
    }
}
