//! Account secrets (passwords of apps, refresh tokens) kept inside the notebook, in the `secrets` table
//! (migration 7). Only allowed when the notebook is encrypted (SQLCipher): in a plain notebook the
//! value would sit in clear text in the file, so [`Store::secret_put`] refuses. The app wraps these
//! functions into its `SecretStore` (folio-secrets) as the fallback when the OS has no keyring.
//! Values are never logged and never appear in error messages.

use crate::roles::Action;
use anyhow::{Result, bail};
use rusqlite::OptionalExtension;
use zeroize::Zeroizing;

use crate::store::{Store, now_ms};

impl Store {
    /// Secrets may be stored here only if the notebook is encrypted.
    pub fn secrets_allowed(&self) -> bool {
        self.is_encrypted()
    }

    /// The secret stored under `key`, if any. Reading works in any notebook (a plain one never has any).
    pub fn secret_get(&self, key: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM secrets WHERE key = ?1", [key], |r| r.get::<_, Vec<u8>>(0))
            .optional()?
            .map(Zeroizing::new))
    }

    /// Store or replace a secret. Fails when the notebook is not encrypted.
    pub fn secret_put(&mut self, key: &str, value: &[u8]) -> Result<()> {
        self.require(Action::ManageNotebookSettings)?;
        if !self.secrets_allowed() {
            bail!("secrets can only be stored in an encrypted notebook");
        }
        self.conn.execute(
            "INSERT INTO secrets(key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            rusqlite::params![key, value, now_ms()],
        )?;
        Ok(())
    }

    /// Remove a secret; a missing key is fine.
    pub fn secret_delete(&mut self, key: &str) -> Result<()> {
        self.require(Action::ManageNotebookSettings)?;
        self.conn.execute("DELETE FROM secrets WHERE key = ?1", [key])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{KdfParams, Store, StoreOptions};

    const MARK: &[u8] = b"hunter2-quokka-secret-marker";

    #[test]
    fn plain_notebook_refuses() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::create(d.path().join("a.folio"), StoreOptions::default()).unwrap();
        assert!(!s.secrets_allowed());
        assert!(s.secret_put("k", MARK).is_err());
        assert!(s.secret_get("k").unwrap().is_none());
        s.secret_delete("k").unwrap();
    }

    #[test]
    fn encrypted_roundtrip_and_not_in_raw_file() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("e.folio");
        {
            let mut s = Store::create_encrypted_with(&p, StoreOptions::default(), "pw", KdfParams::insecure_fast_for_tests()).unwrap();
            assert!(s.secrets_allowed());
            s.secret_put("k", MARK).unwrap();
            s.secret_put("k", b"second").unwrap();
            s.secret_put("k", MARK).unwrap();
            assert_eq!(&**s.secret_get("k").unwrap().unwrap(), MARK);
            assert!(s.secret_get("other").unwrap().is_none());
            s.secret_put("gone", b"x").unwrap();
            s.secret_delete("gone").unwrap();
            assert!(s.secret_get("gone").unwrap().is_none());
        }
        let s = Store::open_with_password(&p, StoreOptions::default(), "pw").unwrap();
        assert_eq!(&**s.secret_get("k").unwrap().unwrap(), MARK);
        drop(s);
        for entry in std::fs::read_dir(d.path()).unwrap() {
            let f = entry.unwrap().path();
            if f.is_file() {
                let raw = std::fs::read(&f).unwrap();
                assert!(!raw.windows(MARK.len()).any(|w| w == MARK), "secret found in clear text in {}", f.display());
            }
        }
    }
}
