//! The server's own secrets, kept **outside the database** so a copy of the database alone does not
//! let anyone test passwords offline or forge email codes:
//!
//! - the OPAQUE server setup (OPRF seed and key-exchange key pair, `folio_cloud_proto::opaque`);
//! - the key of the email codes' HMAC.
//!
//! File: `<data-dir>/server-setup.key` unless `--setup-key <path>` says otherwise. Made on the first
//! start with permissions 0600 on Unix (on Windows the data folder's ACL applies). Format:
//! `"FCSK" || version (1) || u16 big-endian length || OPAQUE setup || 32-byte code key`.
//! Losing it means every password registration must be redone (accounts still open with their
//! recovery key); it is backed up with the database, but never in the same place as a public copy.

use std::path::Path;

use anyhow::{Context, Result, bail};
use folio_cloud_proto::opaque::ServerKeys;
use zeroize::Zeroizing;

const MAGIC: &[u8; 4] = b"FCSK";
const VERSION: u8 = 1;

pub struct SetupKey {
    pub opaque: ServerKeys,
    pub code_key: Zeroizing<[u8; 32]>,
}

impl SetupKey {
    pub fn load_or_create(path: &Path) -> Result<SetupKey> {
        match std::fs::read(path) {
            Ok(b) => Self::parse(&Zeroizing::new(b)).with_context(|| format!("reading {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let k = SetupKey { opaque: ServerKeys::generate(), code_key: folio_cloud_proto::crypto::random::<32>() };
                k.write_new(path)?;
                folio_log::info("cloud: server setup key created", &[]);
                Ok(k)
            }
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub(crate) fn parse(b: &[u8]) -> Result<SetupKey> {
        if b.len() < 7 || &b[..4] != MAGIC || b[4] != VERSION {
            bail!("not a folio-cloud setup key file");
        }
        let n = u16::from_be_bytes([b[5], b[6]]) as usize;
        if b.len() != 7 + n + 32 {
            bail!("setup key file has the wrong size");
        }
        let opaque = ServerKeys::from_bytes(&b[7..7 + n]).map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut code_key = Zeroizing::new([0u8; 32]);
        code_key.copy_from_slice(&b[7 + n..]);
        Ok(SetupKey { opaque, code_key })
    }

    fn write_new(&self, path: &Path) -> Result<()> {
        let o = self.opaque.to_bytes();
        let mut b = Zeroizing::new(Vec::with_capacity(7 + o.len() + 32));
        b.extend_from_slice(MAGIC);
        b.push(VERSION);
        b.extend_from_slice(&(o.len() as u16).to_be_bytes());
        b.extend_from_slice(&o);
        b.extend_from_slice(&self.code_key[..]);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600);
        }
        use std::io::Write as _;
        let mut f = opts.open(path).with_context(|| format!("creating {}", path.display()))?;
        f.write_all(&b)?;
        f.sync_all()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn created_once_then_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("k");
        let a = SetupKey::load_or_create(&p).unwrap();
        let b = SetupKey::load_or_create(&p).unwrap();
        assert_eq!(*a.code_key, *b.code_key);
        assert_eq!(*a.opaque.to_bytes(), *b.opaque.to_bytes());
        std::fs::write(&p, b"junk").unwrap();
        assert!(SetupKey::load_or_create(&p).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let q = dir.path().join("q");
            SetupKey::load_or_create(&q).unwrap();
            assert_eq!(std::fs::metadata(&q).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
}
