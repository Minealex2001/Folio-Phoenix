//! Where snapshots and attachments live (docs/PLAN_FOLIO_CLOUD.md 7.1): behind [`BlobStore`]. the
//! only implementation is the server's own disk (owner, 2026-12-23: nothing is kept anywhere else).
//!
//! Keys are `snap/<notebook>/<id>`, `blob/<notebook>/<blob id>`, `hist/<notebook>/<version>`,
//! `copy/<account>/<backup>/<piece>` and `page/<account>/<page>/<version>/<file>`: ids and hex only, never anything
//! the user wrote. Everything stored is sealed, but for the pages published for anybody.

use std::fs;
use std::io::Write as _;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};

pub trait BlobStore: Send + Sync {
    /// Store `bytes` under `key`, replacing what was there (atomic: never a half-written object).
    fn put(&self, key: &str, bytes: &[u8]) -> Result<()>;
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>>;
    /// Delete `key` (no error if it is not there).
    fn delete(&self, key: &str) -> Result<()>;
    /// Delete everything under `prefix` (a whole key part: `snap/<notebook>`).
    fn delete_all(&self, prefix: &str) -> Result<()>;
}

/// Objects as files under a folder.
pub struct DiskBlobStore {
    root: PathBuf,
}

impl DiskBlobStore {
    pub fn new(root: PathBuf) -> Result<DiskBlobStore> {
        fs::create_dir_all(root.join(".tmp")).with_context(|| format!("creating {}", root.display()))?;
        Ok(DiskBlobStore { root })
    }

    fn path(&self, key: &str) -> Result<PathBuf> {
        let ok = !key.is_empty()
            && key.split('/').all(|part| !part.is_empty() && part != "." && part != ".." && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
        if !ok {
            bail!("invalid blob key");
        }
        let mut p = self.root.clone();
        for part in key.split('/') {
            p.push(part);
        }
        Ok(p)
    }
}

impl BlobStore for DiskBlobStore {
    fn delete_all(&self, prefix: &str) -> Result<()> {
        match fs::remove_dir_all(self.path(prefix)?) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    fn put(&self, key: &str, bytes: &[u8]) -> Result<()> {
        let dest = self.path(key)?;
        if let Some(dir) = dest.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = self.root.join(".tmp").join(uuid::Uuid::new_v4().to_string());
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(bytes)?;
            f.sync_all()?;
        }
        if let Err(e) = fs::rename(&tmp, &dest) {
            let _ = fs::remove_file(&tmp);
            return Err(e.into());
        }
        Ok(())
    }

    fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        match fs::read(self.path(key)?) {
            Ok(b) => Ok(Some(b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn delete(&self, key: &str) -> Result<()> {
        match fs::remove_file(self.path(key)?) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_store_round_trip_and_rejects_bad_keys() {
        let dir = tempfile::tempdir().unwrap();
        let s = DiskBlobStore::new(dir.path().to_path_buf()).unwrap();
        s.put("blob/nb1/abc", b"x").unwrap();
        assert_eq!(s.get("blob/nb1/abc").unwrap().unwrap(), b"x");
        s.put("blob/nb1/abc", b"yy").unwrap();
        assert_eq!(s.get("blob/nb1/abc").unwrap().unwrap(), b"yy");
        s.delete("blob/nb1/abc").unwrap();
        assert!(s.get("blob/nb1/abc").unwrap().is_none());
        s.delete("blob/nb1/abc").unwrap();
        for bad in ["", "../x", "a//b", "a/./b", "a/b c", "a\\b"] {
            assert!(s.put(bad, b"x").is_err(), "{bad}");
        }
    }
}
