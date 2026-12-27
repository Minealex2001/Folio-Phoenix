//! The server or the NAS where backups go (`folio_store::backup_far`): WebDAV, or a folder such as a network share. Only
//! where it is and why it did not work; whoever uses it keeps the password.

#[cfg(not(target_arch = "wasm32"))]
mod dav;

use std::path::PathBuf;

use anyhow::Result;
pub use folio_core::webdav::{AddressError, address};
use folio_i18n::tr;
use folio_store::backup;
use folio_store::backup_far::{Folder, Place};
use serde::{Deserialize, Serialize};

/// Where they go.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Config {
    Dav { address: String, user: String },
    Folder { path: PathBuf },
}

impl Config {
    /// As people see it.
    pub fn label(&self) -> String {
        match self {
            Config::Dav { address, .. } => address.trim_end_matches('/').to_string(),
            Config::Folder { path } => path.display().to_string(),
        }
    }

    /// Blocking. `password`: that of the server.
    pub fn open(&self, password: Option<&str>) -> Result<Box<dyn Place>> {
        match self {
            Config::Folder { path } => Ok(Box::new(Folder(path.clone()))),
            #[cfg(not(target_arch = "wasm32"))]
            Config::Dav { address, user } => Ok(Box::new(dav::Dav::new(address, user, password.ok_or(NoPassword)?))),
            #[cfg(target_arch = "wasm32")]
            Config::Dav { .. } => {
                let _ = password;
                Err(NoPassword.into())
            }
        }
    }
}

/// No password for the server: there is no keyring to keep it in, or somebody took it away.
#[derive(Debug)]
struct NoPassword;

impl std::fmt::Display for NoPassword {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("no password for the backup server")
    }
}

impl std::error::Error for NoPassword {}

/// Why it did not work, for the person.
pub fn explain(e: &anyhow::Error) -> String {
    if e.is::<NoPassword>() {
        return tr!("data-backup-far-err-password");
    }
    if e.is::<backup::BackupError>() {
        return folio_store::backup_prefs::explain(e);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        if let Some(dav::Refused(s)) = e.downcast_ref() {
            return match s {
                401 | 403 => tr!("data-backup-far-err-auth"),
                413 | 507 => tr!("data-backup-far-err-full"),
                300..=399 | 404 | 405 | 409 | 501 => tr!("data-backup-far-err-not-dav"),
                s => tr!("data-backup-far-err-server", code = *s as i64),
            };
        }
        match e.downcast_ref::<ureq::Error>() {
            Some(ureq::Error::Tls(_) | ureq::Error::Rustls(_)) => return tr!("data-backup-far-err-cert"),
            // (a certificate it does not trust comes wrapped)
            Some(ureq::Error::Io(e)) if e.to_string().contains("certificate") => return tr!("data-backup-far-err-cert"),
            Some(_) => return tr!("data-backup-far-err-offline"),
            None => {}
        }
    }
    match e.downcast_ref::<std::io::Error>().map(|e| e.kind()) {
        Some(std::io::ErrorKind::PermissionDenied) => tr!("data-backup-far-err-denied"),
        Some(std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded) => tr!("data-backup-far-err-full"),
        Some(_) => tr!("data-backup-far-err-folder"),
        None => format!("{e:#}"),
    }
}

/// It could not be reached: the next one goes, so nobody is told until it lasts.
pub fn away(e: &anyhow::Error) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(e) = e.downcast_ref::<ureq::Error>() {
        return !matches!(e, ureq::Error::Tls(_) | ureq::Error::Rustls(_)) && !e.to_string().contains("certificate");
    }
    e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}
