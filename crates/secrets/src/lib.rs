//! Folio secret storage: where the password or token of a calendar account lives.
//!
//! Order of preference, decided by the app: the system keyring ([`SystemKeyring`]: Windows Credential
//! Manager, macOS Keychain, Linux Secret Service), else the notebook itself if it is encrypted (the app
//! wraps `folio_store::Store::secret_*` into a [`SecretStore`]), else memory for this session only
//! ([`MemoryStore`], the UI says «Solo en esta sesión»). Never clear text on disk. Secrets never appear in
//! `Debug` output or error messages of this crate.
//!
//! Keyring backend: `keyring` 4.x is only a wrapper over `keyring-core` plus one store crate per system
//! (README of https://github.com/open-source-cooperative/keyring-rs). We depend on `keyring-core` 1.x and the
//! store crates directly, and build entries with `Entry::new_in_store` so no global default store is set:
//! - Windows: `windows-native-keyring-store` (https://docs.rs/windows-native-keyring-store)
//! - macOS: `apple-native-keyring-store`, legacy `keychain` feature (https://docs.rs/apple-native-keyring-store)
//! - Linux: `zbus-secret-service-keyring-store` (https://docs.rs/zbus-secret-service-keyring-store), no libdbus.

#[cfg_attr(target_arch = "wasm32", allow(dead_code))] // only for the system's
mod chunked;
mod error;
#[cfg(not(target_arch = "wasm32"))] // a browser has none
mod keyring;
mod memory;

pub use chunked::{CHUNK_SIZE, MAX_VALUE_LEN};
pub use error::{SecretError, SecretErrorKind};
#[cfg(not(target_arch = "wasm32"))]
pub use keyring::SystemKeyring;
pub use memory::MemoryStore;

use zeroize::Zeroizing;

/// Where a secret lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Keyring,
    Notebook,
    Session,
}

pub trait SecretStore: Send + Sync {
    fn place(&self) -> Place;
    fn get(&self, key: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError>;
    fn put(&self, key: &str, value: &[u8]) -> Result<(), SecretError>;
    /// Deleting a missing key is Ok.
    fn delete(&self, key: &str) -> Result<(), SecretError>;
}

/// Key of one account's secret: one entry per notebook and account, never shared across notebooks.
/// `%` and `/` inside the ids are escaped so two different pairs can never give the same key.
pub fn account_key(notebook_id: &str, account_id: &str) -> String {
    fn esc(s: &str) -> String {
        s.replace('%', "%25").replace('/', "%2F").replace('#', "%23")
    }
    format!("account/{}/{}", esc(notebook_id), esc(account_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_key_is_unique_per_notebook_and_account() {
        assert_ne!(account_key("n1", "a"), account_key("n2", "a"));
        assert_ne!(account_key("n1", "a"), account_key("n1", "b"));
        assert_ne!(account_key("a/b", "c"), account_key("a", "b/c"));
        assert_ne!(account_key("a%2Fb", "c"), account_key("a/b", "c"));
        assert!(!account_key("n#1", "a#2").contains('#'), "'#' is reserved for chunk suffixes");
        assert_eq!(account_key("n", "a"), "account/n/a");
    }
}
