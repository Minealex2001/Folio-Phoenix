//! What the account screens need beyond signing in (C3c): the account's space, its devices, its recovery
//! key and the list of notebooks. Names are encrypted for the account; the server sees sizes and dates.

use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use folio_cloud_proto::Uuid;
use folio_store::{Store, StoreOptions};

use folio_cloud_proto::recovery::RecoveryKey;

use crate::account::{Account, Place, Unlock};

/// What a server says about itself before signing in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerInfo {
    pub version: String,
    /// Passkeys work there (it has a public address).
    pub passkeys: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountInfo {
    pub email: String,
    pub used_bytes: u64,
    pub quota_bytes: u64,
    /// When the recovery key was made; `None`: the account has none.
    pub recovery_ms: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub id: Uuid,
    pub label: String,
    pub added_ms: i64,
    pub last_seen_ms: Option<i64>,
    pub this_device: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudNotebook {
    pub id: Uuid,
    /// `None`: never named by this account, or its name cannot be read.
    pub name: Option<String>,
    pub own_password: bool,
    pub owned: bool,
    pub bytes: u64,
    pub changed_ms: Option<i64>,
}

/// Ask a server who it is (Ajustes › Folio Cloud › Servidor › «Probar»).
pub async fn probe_server(_base: &str) -> Result<ServerInfo> {
    bail!("not built yet")
}

impl Account {
    pub async fn info(&self) -> Result<AccountInfo> {
        bail!("not built yet")
    }

    /// The account's devices, this one first, then the last seen.
    pub async fn devices(&self) -> Result<Vec<DeviceInfo>> {
        bail!("not built yet")
    }

    /// Take a device out: its session ends, it leaves the signed list, and the notebooks this account owns
    /// change key. Needs [`Account::confirm_password`] first. Never this device (sign out instead).
    pub async fn remove_device(&self, _device: Uuid) -> Result<()> {
        bail!("not built yet")
    }

    /// Make a new recovery key; the previous one stops working. Needs [`Account::confirm_password`] first.
    pub async fn new_recovery_key(&self) -> Result<RecoveryKey> {
        bail!("not built yet")
    }

    pub async fn notebooks(&self) -> Result<Vec<CloudNotebook>> {
        bail!("not built yet")
    }

    /// Set the name this account sees for a notebook (encrypted).
    pub async fn name_notebook(&self, _notebook: Uuid, _name: &str) -> Result<()> {
        bail!("not built yet")
    }

    /// Delete a notebook this account owns from the server. The copies on devices stay.
    pub async fn delete_notebook(&self, _notebook: Uuid) -> Result<()> {
        bail!("not built yet")
    }

    /// [`Account::join`] saying how far it is (bytes done, total), often enough for a progress bar.
    pub async fn join_with_progress(
        &self,
        notebook: Uuid,
        unlock: Option<Unlock<'_>>,
        path: &Path,
        opts: StoreOptions,
        _progress: Arc<dyn Fn(u64, u64) + Send + Sync>,
    ) -> Result<Arc<Mutex<Store>>> {
        self.join(notebook, unlock, path, opts).await
    }

    /// The account this data folder signed in to, opened with what this device keeps: works with no
    /// connection (the engine then says it is offline, or [`crate::SyncEvent::SessionEnded`]).
    /// `None`: not signed in.
    pub async fn resume_local(_place: &Place) -> Result<Option<Account>> {
        bail!("not built yet")
    }

    /// Stop syncing a notebook on this device: it stays here as a local one, and in the cloud as it was.
    pub async fn unlink(&self, _store: Arc<Mutex<Store>>) -> Result<()> {
        bail!("not built yet")
    }

    /// The notebook's own password changed: replace it in the cloud too.
    pub async fn set_notebook_password(&self, _notebook: Uuid, _password: &[u8]) -> Result<()> {
        bail!("not built yet")
    }
}
