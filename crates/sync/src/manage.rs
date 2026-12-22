//! What the account screens need beyond signing in (C3c): the account's space, its devices, its recovery
//! key and the list of notebooks. Names are encrypted for the account; the server sees sizes and dates.

use std::path::Path;
use std::sync::{Arc, Mutex};

use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use folio_cloud_proto::account::{self as acct, Purpose, SlotKind};
use folio_cloud_proto::api::{AccountSpace, DeviceRevoked, Devices, JoinSize, MemberChallenge, MemberProof, Notebooks, OpaqueScope, PutName, PutSlots, Slot};
use folio_cloud_proto::crypto::X25519Pair;
use folio_cloud_proto::recovery::RecoveryKey;
use folio_cloud_proto::roster;
use folio_cloud_proto::wire::{self, Reject, Role, Status};
use folio_cloud_proto::{Uuid, names, opaque};
use folio_store::{Store, StoreOptions};

use crate::account::{Account, AccountError, Unlock, linked_notebook, needs_password, opaque_register};
use crate::engine::blocking;
use crate::secrets;
use crate::transport::{Rejected, Unreachable, http_status};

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

/// Ask a server who it is (Ajustes › Folio Cloud › Servidor › «Probar»). [`Unreachable`]: nobody answers;
/// [`AccountError::NotFolioCloud`]: something else does.
pub async fn probe_server(base: &str) -> Result<ServerInfo> {
    let base = base.trim().trim_end_matches('/').to_string();
    if !(base.starts_with("http://") || base.starts_with("https://")) {
        bail!(AccountError::NotFolioCloud);
    }
    let (status, body) = tokio::task::spawn_blocking(move || -> Result<(u16, Vec<u8>)> {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .proxy(None)
            .user_agent(concat!("Folio/", env!("CARGO_PKG_VERSION")))
            .timeout_global(Some(Duration::from_secs(6)))
            .build()
            .new_agent();
        let r = agent.get(&format!("{base}/status")).call().map_err(|e| Unreachable(format!("GET /status: {e}")))?;
        let status = r.status().as_u16();
        // More than this is not a status (and what it is does not matter).
        Ok((status, r.into_body().into_with_config().limit(64 * 1024).read_to_vec().unwrap_or_default()))
    })
    .await
    .context("HTTP task")??;
    match serde_json::from_slice::<Status>(&body) {
        Ok(s) if status == 200 && s.service == "folio-cloud" && s.proto_major == wire::PROTO_MAJOR => Ok(ServerInfo { version: s.version, passkeys: s.passkeys }),
        _ => bail!(AccountError::NotFolioCloud),
    }
}

impl Account {
    pub async fn info(&self) -> Result<AccountInfo> {
        let s: AccountSpace = self.t.cbor::<(), _>("GET", "/account/info", None, true).await?;
        Ok(AccountInfo { email: s.email, used_bytes: s.used_bytes, quota_bytes: s.quota_bytes, recovery_ms: s.recovery_ms })
    }

    /// The account's devices, this one first, then the last seen.
    pub async fn devices(&self) -> Result<Vec<DeviceInfo>> {
        let list = self.keeper().list().await?;
        let rows = self.t.cbor::<(), Devices>("GET", "/devices", None, true).await?.devices;
        let me = self.device.id();
        // A device with a session that never opened the keys is not in the signed list; one whose removal was
        // cut short is still there. Both can be removed.
        let mut out: Vec<DeviceInfo> = rows
            .into_iter()
            .filter(|r| !r.revoked || list.device(&r.id).is_some())
            .map(|r| DeviceInfo { id: r.id, label: r.label, added_ms: list.device(&r.id).map_or(r.added_ms, |d| d.added_ms), last_seen_ms: r.last_seen_ms, this_device: r.id == me })
            .collect();
        for d in list.devices.iter().filter(|d| !out.iter().any(|o| o.id == d.id)).collect::<Vec<_>>() {
            // Signed, but the server says nothing of it.
            out.push(DeviceInfo { id: d.id, label: String::new(), added_ms: d.added_ms, last_seen_ms: None, this_device: d.id == me });
        }
        out.sort_by_key(|d| (!d.this_device, std::cmp::Reverse(d.last_seen_ms), d.id));
        Ok(out)
    }

    /// Take a device out: its session ends, it leaves the signed list, and the notebooks this account owns
    /// change key. Needs [`Account::confirm_password`] first. Never this device (sign out instead).
    /// Cut short, it can be asked again.
    pub async fn remove_device(&self, device: Uuid) -> Result<()> {
        if device == self.device.id() {
            bail!("a device does not remove itself: sign out");
        }
        let r: DeviceRevoked = self.t.cbor::<(), _>("DELETE", &format!("/devices/{device}"), None, true).await.map_err(needs_password)?;
        let keeper = self.keeper();
        for attempt in 0..5 {
            let list = keeper.list().await?;
            if list.device(&device).is_none() {
                break;
            }
            match keeper.put(&list.without_device(&device, r.last_counter, folio_log::now_ms())).await {
                Ok(()) => break,
                // Another device changed the list meanwhile.
                Err(e) if http_status(&e) == Some(409) && attempt < 4 => {}
                Err(e) => return Err(needs_password(e)),
            }
        }
        let owned: Vec<Uuid> = self.notebook_rows().await?.into_iter().filter(|n| n.role == Role::Owner).map(|n| n.id).collect();
        let mut failed = None;
        for nb in owned {
            if let Err(e) = self.rotate_epoch(nb, None, &[]).await {
                if matches!(e.downcast_ref::<Rejected>(), Some(Rejected(Reject::UnknownNotebook))) {
                    continue; // deleted meanwhile
                }
                folio_log::error("sync: a notebook kept its key after a device was removed", &[("notebook", folio_log::text(nb.to_string())), ("error", folio_log::err(&e))]);
                failed = Some(e);
            }
        }
        folio_log::info("sync: device removed", &[("device", folio_log::text(device.to_string()))]);
        failed.map_or(Ok(()), |e| Err(e.context("the device is out, but a notebook could not change its key")))
    }

    /// Make a new recovery key; the previous one stops working. Needs [`Account::confirm_password`] first.
    pub async fn new_recovery_key(&self) -> Result<RecoveryKey> {
        let rk = RecoveryKey::generate();
        let owner = opaque::owner_account(self.account);
        let s = Slot { kind: SlotKind::Recovery, wrapped: acct::seal_recovery_slot(&rk, Purpose::AccountKey, &owner, self.ak.bytes()) };
        self.t.cbor::<_, ()>("PUT", "/account/slots", Some(&PutSlots { slots: vec![s] }), true).await.map_err(needs_password)?;
        folio_log::info("sync: recovery key replaced", &[("account", folio_log::text(self.account.to_string()))]);
        Ok(rk)
    }

    async fn notebook_rows(&self) -> Result<Vec<folio_cloud_proto::api::NotebookRow>> {
        Ok(self.t.cbor::<(), Notebooks>("GET", "/notebooks", None, true).await?.notebooks)
    }

    pub async fn notebooks(&self) -> Result<Vec<CloudNotebook>> {
        Ok(self
            .notebook_rows()
            .await?
            .into_iter()
            .map(|n| CloudNotebook {
                id: n.id,
                name: n.name.and_then(|s| names::open(&self.ak, self.account, n.id, &s).ok()),
                own_password: n.own_password,
                owned: n.role == Role::Owner,
                bytes: n.bytes,
                changed_ms: Some(n.changed_ms),
            })
            .collect())
    }

    /// Set the name this account sees for a notebook (encrypted).
    pub async fn name_notebook(&self, notebook: Uuid, name: &str) -> Result<()> {
        let sealed = names::seal(&self.ak, self.account, notebook, name.trim());
        self.t.cbor("PUT", &format!("/notebooks/{notebook}/name"), Some(&PutName { sealed }), true).await
    }

    /// Delete a notebook this account owns from the server. The copies on devices stay. One that is not
    /// there any more is fine.
    pub async fn delete_notebook(&self, notebook: Uuid) -> Result<()> {
        use crate::transport::Transport as _;
        match self.t.delete_notebook(notebook).await {
            Err(e) if matches!(e.downcast_ref::<Rejected>(), Some(Rejected(Reject::UnknownNotebook))) => {}
            r => r?,
        }
        let _ = self.place.secrets.delete(&secrets::member_key(self.account, notebook));
        Ok(())
    }

    /// [`Account::join`] saying how far it is (bytes done, total), often enough for a progress bar. The last
    /// call, with both equal, comes when the notebook is ready.
    pub async fn join_with_progress(
        &self,
        notebook: Uuid,
        unlock: Option<Unlock<'_>>,
        path: &Path,
        opts: StoreOptions,
        progress: Arc<dyn Fn(u64, u64) + Send + Sync>,
    ) -> Result<Arc<Mutex<Store>>> {
        // Asked first so a wrong password fails before anything moves.
        self.access(notebook, unlock).await?;
        let size: JoinSize = self.t.cbor::<(), _>("GET", &format!("/notebooks/{notebook}/size"), None, true).await?;
        let total = (size.snapshot_bytes + size.batch_bytes).max(1);
        progress(0, total);
        let done = Arc::new(Mutex::new(0u64));
        let (p, d) = (progress.clone(), done.clone());
        let got = Arc::new(move |n: u64| {
            let mut d = d.lock().unwrap_or_else(|e| e.into_inner());
            *d += n;
            // Changes made meanwhile come too: never past the end, and the end only when it is ready.
            p((*d).min(total - 1), total);
        });
        let store = self.join_telling(notebook, None, path, opts, Some(got)).await?;
        progress(total, total);
        Ok(store)
    }

    /// Stop syncing a notebook on this device: it stays here as a local one, and in the cloud as it was. The
    /// engine must have let go of it ([`crate::Engine::detach`]), and every handle of the file must be opened
    /// again after. It can be published again (as another notebook), and the one in the cloud joined again
    /// (into another file).
    pub async fn unlink(&self, store: Arc<Mutex<Store>>) -> Result<()> {
        let id = blocking(&store, |s| {
            let id = linked_notebook(s)?;
            if id.is_some() {
                s.sync_unlink()?;
            }
            Ok(id)
        })
        .await?;
        if let Some(id) = id {
            let _ = self.place.secrets.delete(&secrets::member_key(self.account, id));
            folio_log::info("sync: notebook unlinked", &[("notebook", folio_log::text(id.to_string()))]);
        }
        Ok(())
    }

    /// The notebook's own password changed: replace it in the cloud too. The member key this device keeps
    /// proves the right to; nothing is asked. [`AccountError::NeedsNotebookPassword`]: this device never
    /// opened the notebook.
    pub async fn set_notebook_password(&self, notebook: Uuid, password: &[u8]) -> Result<()> {
        let key = self.kept_member_key(notebook)?.ok_or(AccountError::NeedsNotebookPassword)?;
        let pair = X25519Pair::from_secret(&key).map_err(|e| anyhow!("member key: {e}"))?;
        let c: MemberChallenge = self.t.cbor::<(), _>("POST", &format!("/notebooks/{notebook}/prove"), None, true).await?;
        let value = roster::open_member_challenge(&c.sealed, &pair, notebook, self.account).map_err(|e| anyhow!("the server's challenge: {e}"))?;
        self.t.cbor::<_, ()>("POST", &format!("/notebooks/{notebook}/prove/finish"), Some(&MemberProof { challenge: c.challenge, value }), true).await?;
        let owner = opaque::owner_notebook(notebook, self.account);
        opaque_register(&self.t, OpaqueScope::Notebook(notebook), &owner, password, Some((Purpose::MemberKey, &*key))).await?;
        folio_log::info("sync: notebook password replaced", &[("notebook", folio_log::text(notebook.to_string()))]);
        Ok(())
    }
}
