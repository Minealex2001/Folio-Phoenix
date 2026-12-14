//! Splits a value over several keyring entries. Windows limits a credential blob to 2560 bytes
//! (CRED_MAX_CREDENTIAL_BLOB_SIZE, https://learn.microsoft.com/en-us/windows/win32/api/wincred/ns-wincred-credentiala),
//! and Secret Service / Keychain are happier with small items, so every platform uses the same layout:
//!
//! - entry `key`: `[1 (format), count_hi, count_lo, data of chunk 0 ...]`
//! - entry `key#i` (i = 1..count): data of chunk i.
//!
//! Each entry is at most `3 + CHUNK_SIZE` bytes. Chunks are written before the header, and chunks left
//! over from a longer previous value are removed afterwards.

use zeroize::Zeroizing;

use crate::{Place, SecretError, SecretErrorKind, SecretStore};

/// Data bytes per entry (the header entry adds 3 more).
pub const CHUNK_SIZE: usize = 2000;
/// Largest value accepted (64 KiB is far above any token or password).
pub const MAX_VALUE_LEN: usize = 64 * 1024;
const FORMAT: u8 = 1;

type Header = (usize, Zeroizing<Vec<u8>>);

/// One raw entry of a backend, as bytes.
pub(crate) trait Raw: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError>;
    fn put(&self, key: &str, value: &[u8]) -> Result<(), SecretError>;
    fn delete(&self, key: &str) -> Result<(), SecretError>;
}

pub(crate) struct Chunked<R: Raw> {
    pub raw: R,
    pub place: Place,
}

fn corrupt() -> SecretError {
    SecretError::new(SecretErrorKind::Other, "stored secret is damaged (bad chunk layout)")
}

fn chunk_key(key: &str, i: usize) -> String {
    format!("{key}#{i}")
}

impl<R: Raw> Chunked<R> {
    fn count(&self, key: &str) -> Result<Option<Header>, SecretError> {
        let Some(h) = self.raw.get(key)? else { return Ok(None) };
        if h.len() < 3 || h[0] != FORMAT {
            return Err(corrupt());
        }
        let n = u16::from_be_bytes([h[1], h[2]]) as usize;
        if n == 0 {
            return Err(corrupt());
        }
        Ok(Some((n, h)))
    }
}

impl<R: Raw> SecretStore for Chunked<R> {
    fn place(&self) -> Place {
        self.place
    }

    fn get(&self, key: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        let Some((n, h)) = self.count(key)? else { return Ok(None) };
        let mut out = Zeroizing::new(Vec::with_capacity(h.len() - 3 + (n - 1) * CHUNK_SIZE));
        out.extend_from_slice(&h[3..]);
        for i in 1..n {
            let c = self.raw.get(&chunk_key(key, i))?.ok_or_else(corrupt)?;
            out.extend_from_slice(&c);
        }
        Ok(Some(out))
    }

    fn put(&self, key: &str, value: &[u8]) -> Result<(), SecretError> {
        if value.len() > MAX_VALUE_LEN {
            return Err(SecretError::new(SecretErrorKind::TooLarge, format!("more than {MAX_VALUE_LEN} bytes")));
        }
        // A damaged old header must not stop a rewrite.
        let old_n = self.count(key).ok().flatten().map(|(n, _)| n).unwrap_or(1);
        let mut parts = value.chunks(CHUNK_SIZE);
        let first = parts.next().unwrap_or(&[]);
        let rest: Vec<&[u8]> = parts.collect();
        let n = 1 + rest.len();
        for (i, c) in rest.iter().enumerate() {
            self.raw.put(&chunk_key(key, i + 1), c)?;
        }
        let mut header = Zeroizing::new(Vec::with_capacity(3 + first.len()));
        header.push(FORMAT);
        header.extend_from_slice(&(n as u16).to_be_bytes());
        header.extend_from_slice(first);
        self.raw.put(key, &header)?;
        for i in n..old_n {
            self.raw.delete(&chunk_key(key, i))?;
        }
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        let n = self.count(key).ok().flatten().map(|(n, _)| n).unwrap_or(1);
        // Chunks first, so a failure half way leaves a header that reports "damaged" rather than orphans.
        for i in (1..n).rev() {
            self.raw.delete(&chunk_key(key, i))?;
        }
        self.raw.delete(key)
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::*;

    /// A backend with the Windows blob limit, to prove the chunking respects it.
    #[derive(Default)]
    pub struct Limited(pub Mutex<HashMap<String, Vec<u8>>>);
    impl Raw for Limited {
        fn get(&self, key: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
            Ok(self.0.lock().unwrap().get(key).map(|v| Zeroizing::new(v.clone())))
        }
        fn put(&self, key: &str, value: &[u8]) -> Result<(), SecretError> {
            assert!(value.len() <= 2560, "entry of {} bytes exceeds the Windows limit", value.len());
            self.0.lock().unwrap().insert(key.to_string(), value.to_vec());
            Ok(())
        }
        fn delete(&self, key: &str) -> Result<(), SecretError> {
            self.0.lock().unwrap().remove(key);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Limited;
    use super::*;

    fn store() -> Chunked<Limited> {
        Chunked { raw: Limited::default(), place: Place::Keyring }
    }
    fn data(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 31 % 251) as u8).collect()
    }

    #[test]
    fn roundtrips_at_boundaries() {
        let s = store();
        for n in [0, 1, 1999, 2000, 2001, 4000, 4001, 10_000, MAX_VALUE_LEN] {
            let v = data(n);
            s.put("k", &v).unwrap();
            assert_eq!(&**s.get("k").unwrap().unwrap(), &v[..], "len {n}");
        }
    }

    #[test]
    fn shrinking_removes_stale_chunks_and_delete_removes_all() {
        let s = store();
        s.put("k", &data(9000)).unwrap();
        assert_eq!(s.raw.0.lock().unwrap().len(), 5);
        s.put("k", &data(2500)).unwrap();
        assert_eq!(s.raw.0.lock().unwrap().len(), 2);
        assert_eq!(s.get("k").unwrap().unwrap().len(), 2500);
        s.put("k", &data(9000)).unwrap();
        s.delete("k").unwrap();
        assert!(s.raw.0.lock().unwrap().is_empty());
        assert!(s.get("k").unwrap().is_none());
        s.delete("k").unwrap();
    }

    #[test]
    fn too_large_and_damaged() {
        let s = store();
        let e = s.put("k", &data(MAX_VALUE_LEN + 1)).unwrap_err();
        assert_eq!(e.kind, SecretErrorKind::TooLarge);
        s.put("k", &data(5000)).unwrap();
        s.raw.0.lock().unwrap().remove("k#1");
        assert_eq!(s.get("k").unwrap_err().kind, SecretErrorKind::Other);
        s.delete("k").unwrap();
        s.put("x", b"abc").unwrap();
        s.raw.0.lock().unwrap().insert("x".into(), vec![9, 9, 9]);
        assert!(s.get("x").is_err());
        s.put("x", b"abc").unwrap(); // rewriting over a damaged entry works
        assert_eq!(&**s.get("x").unwrap().unwrap(), b"abc");
    }

    #[test]
    fn errors_do_not_leak_values() {
        let s = store();
        let secret = b"topsecretvalue".repeat(10_000);
        let e = s.put("k", &secret).unwrap_err();
        assert!(!e.to_string().contains("topsecret") && !format!("{e:?}").contains("topsecret"));
    }
}
