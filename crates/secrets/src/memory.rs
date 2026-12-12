use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

use zeroize::Zeroizing;

use crate::{Place, SecretError, SecretStore};

/// Secrets for this session only (lost when Folio closes). Values are wiped from memory on drop.
#[derive(Default)]
pub struct MemoryStore {
    map: Mutex<HashMap<String, Zeroizing<Vec<u8>>>>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl fmt::Debug for MemoryStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let n = self.map.lock().map(|m| m.len()).unwrap_or(0);
        f.debug_struct("MemoryStore").field("entries", &n).finish_non_exhaustive()
    }
}

impl SecretStore for MemoryStore {
    fn place(&self) -> Place {
        Place::Session
    }
    fn get(&self, key: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        let m = self.map.lock().unwrap_or_else(|e| e.into_inner());
        Ok(m.get(key).map(|v| Zeroizing::new(v.to_vec())))
    }
    fn put(&self, key: &str, value: &[u8]) -> Result<(), SecretError> {
        let mut m = self.map.lock().unwrap_or_else(|e| e.into_inner());
        m.insert(key.to_string(), Zeroizing::new(value.to_vec()));
        Ok(())
    }
    fn delete(&self, key: &str) -> Result<(), SecretError> {
        let mut m = self.map.lock().unwrap_or_else(|e| e.into_inner());
        m.remove(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_overwrite_delete() {
        let s = MemoryStore::new();
        assert_eq!(s.place(), Place::Session);
        assert!(s.get("k").unwrap().is_none());
        s.put("k", b"one").unwrap();
        s.put("k", b"two").unwrap();
        assert_eq!(&**s.get("k").unwrap().unwrap(), b"two");
        s.delete("k").unwrap();
        s.delete("k").unwrap();
        assert!(s.get("k").unwrap().is_none());
    }

    #[test]
    fn debug_hides_values_and_is_thread_safe() {
        let s = std::sync::Arc::new(MemoryStore::new());
        s.put("k", b"supersecret").unwrap();
        assert!(!format!("{s:?}").contains("supersecret"));
        let hs: Vec<_> = (0..8)
            .map(|i| {
                let s = s.clone();
                std::thread::spawn(move || s.put(&format!("k{i}"), b"v").unwrap())
            })
            .collect();
        for h in hs {
            h.join().unwrap();
        }
        assert!(s.get("k7").unwrap().is_some());
    }
}
