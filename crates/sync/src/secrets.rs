//! Where the device keeps its cloud secrets (account key, session token, device signing key, member
//! keys): the system keychain through `folio-secrets` ([`folio_secrets::SystemKeyring`]).
//!
//! [`FileSecrets`] is a fallback **for tests and development only** (`FOLIO_TEST_NO_KEYRING=1`): a
//! JSON file in `<data dir>/cloud/secrets.json` (0600 on Unix). It is never chosen on its own.
//!
//! Keys (inside the app's keychain service):
//! - `folio-cloud/device/<device>`: the device's Ed25519 seed;
//! - `folio-cloud/session/<device>`: the session token;
//! - `folio-cloud/account-key/<account>`: the account key;
//! - `folio-cloud/member-key/<account>/<notebook>`: the private member key of an own-password notebook;
//! - `folio-cloud/invited-by/…` and `folio-cloud/team/…`: whom a notebook, before it comes, and a team have to be signed by.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use folio_cloud_proto::Uuid;
use folio_cloud_proto::crypto::{hex, unhex};
use folio_secrets::{Place, SecretError, SecretErrorKind, SecretStore};
use folio_store::fs;
use zeroize::Zeroizing;

pub fn device_key(device: Uuid) -> String {
    format!("folio-cloud/device/{device}")
}

pub fn session_key(device: Uuid) -> String {
    format!("folio-cloud/session/{device}")
}

pub fn account_key(account: Uuid) -> String {
    format!("folio-cloud/account-key/{account}")
}

/// The owner of a notebook as its invitation said, until this device joins it.
pub fn invited_by(account: Uuid, notebook: Uuid) -> String {
    format!("folio-cloud/invited-by/{account}/{notebook}")
}

/// The identity this device knows a team by.
pub fn team_pin(account: Uuid, team: Uuid) -> String {
    format!("folio-cloud/team/{account}/{team}")
}

pub fn member_key(account: Uuid, notebook: Uuid) -> String {
    format!("folio-cloud/member-key/{account}/{notebook}")
}

/// The secrets of this data folder: the system keychain (service `service`), or [`FileSecrets`]
/// when `FOLIO_TEST_NO_KEYRING` is set.
pub fn secret_store(service: &str, data_dir: &Path) -> Arc<dyn SecretStore> {
    if std::env::var_os("FOLIO_TEST_NO_KEYRING").is_some() {
        Arc::new(FileSecrets::in_data_dir(data_dir))
    } else {
        Arc::new(folio_secrets::SystemKeyring::new(service))
    }
}

fn other(m: &str) -> SecretError {
    SecretError::new(SecretErrorKind::Other, m)
}

/// Secrets in a file (tests and development only; see the module comment).
pub struct FileSecrets {
    path: PathBuf,
    lock: Mutex<()>,
}

impl FileSecrets {
    pub fn in_data_dir(data_dir: &Path) -> FileSecrets {
        FileSecrets { path: data_dir.join("cloud").join("secrets.json"), lock: Mutex::new(()) }
    }

    fn read(&self) -> Result<BTreeMap<String, String>, SecretError> {
        match fs::read(&self.path) {
            Ok(b) => serde_json::from_slice(&Zeroizing::new(b)).map_err(|_| other("the secrets file does not parse")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(_) => Err(other("the secrets file cannot be read")),
        }
    }

    fn write(&self, m: &BTreeMap<String, String>) -> Result<(), SecretError> {
        let err = |_| other("the secrets file cannot be written");
        let dir = self.path.parent().expect("a folder");
        fs::create_dir_all(dir).map_err(err)?;
        let body = Zeroizing::new(serde_json::to_vec(m).map_err(|_| other("encoding"))?);
        let tmp = dir.join(format!(".secrets-{}.tmp", Uuid::new_v4().simple()));
        {
            use std::io::Write as _;
            let mut o = fs::OpenOptions::new();
            o.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt as _;
                o.mode(0o600);
            }
            let mut f = o.open(&tmp).map_err(err)?;
            f.write_all(&body).map_err(err)?;
            f.sync_all().map_err(err)?;
        }
        fs::rename(&tmp, &self.path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            err(e)
        })
    }
}

impl SecretStore for FileSecrets {
    fn place(&self) -> Place {
        Place::Session
    }

    fn get(&self, key: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        Ok(self.read()?.get(key).and_then(|v| unhex(v)).map(Zeroizing::new))
    }

    fn put(&self, key: &str, value: &[u8]) -> Result<(), SecretError> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut m = self.read()?;
        m.insert(key.to_string(), hex(value));
        self.write(&m)
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut m = self.read()?;
        if m.remove(key).is_some() {
            self.write(&m)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_secrets_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let s = FileSecrets::in_data_dir(dir.path());
        assert!(s.get("a").unwrap().is_none());
        s.put("a", &[1, 2, 3]).unwrap();
        assert_eq!(s.get("a").unwrap().unwrap().to_vec(), vec![1, 2, 3]);
        s.delete("a").unwrap();
        s.delete("a").unwrap();
        assert!(s.get("a").unwrap().is_none());
    }
}
