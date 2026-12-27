//! What the account screens need beyond signing in (C3c): the account's space, its devices, its recovery
//! key and the list of notebooks. Names are encrypted for the account; the server sees sizes and dates.

use std::path::Path;
use std::sync::{Arc, Mutex};

use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use folio_cloud_proto::account::{self as acct, Purpose, SlotKind};
use folio_cloud_proto::api::{AccountSpace, EnvelopePut, Devices, JoinSize, MemberChallenge, MemberProof, Notebooks, OpaqueScope, PutName, PutSlots, RekeyNotebook, Slot};
use folio_cloud_proto::opaque::ExportKey;
use folio_cloud_proto::recovery::RecoveryKey;
use folio_cloud_proto::renew;
use folio_cloud_proto::roster::{self, NotebookKey, Recipient};
use folio_cloud_proto::wire::{self, Reject, Role, Status};
use folio_cloud_proto::{Uuid, names, opaque};
use folio_store::{Store, StoreOptions};
use zeroize::Zeroizing;

use crate::account::{Account, AccountError, Unlock, cloud_notebook, linked_notebook, needs_password, opaque_register, put_slot, remember_kind, slots_of};
use crate::engine::{KV_BUNDLE, KV_ENVELOPES, KV_RESEAL, blocking};
use crate::rt;
use crate::secrets;
use crate::transport::{Rejected, Transport as _, http_status};

/// What a server says about itself before signing in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerInfo {
    pub version: String,
    /// Passkeys work there (it has a public address).
    pub passkeys: bool,
    /// Which Android apps may use them ([`folio_cloud_proto::wire::Status::android`]).
    pub android: Vec<String>,
    pub passkeys_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountInfo {
    pub email: String,
    /// How the person wants to be called; empty: they did not say. `None`: the server does not keep names.
    pub name: Option<String>,
    pub used_bytes: u64,
    pub quota_bytes: u64,
    /// When the recovery key was made; `None`: the account has none.
    pub recovery_ms: Option<i64>,
    /// `None`: a server from before there were plans.
    pub plan: Option<folio_cloud_proto::api::PlanInfo>,
    /// Where plans are seen and changed, on the web.
    pub plans_at: Option<String>,
    pub paid: Option<folio_cloud_proto::api::PaidPlan>,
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
    /// The team it is of.
    pub team: Option<Uuid>,
    pub bytes: u64,
    pub changed_ms: Option<i64>,
}

/// Ask a server who it is (Ajustes › Folio Cloud › Servidor › «Probar»). [`Unreachable`](crate::Unreachable): nobody answers;
/// [`AccountError::NotFolioCloud`]: something else does.
pub async fn probe_server(base: &str) -> Result<ServerInfo> {
    let base = base.trim();
    if !(base.starts_with("http://") || base.starts_with("https://")) {
        bail!(AccountError::NotFolioCloud);
    }
    let (status, body) = crate::transport::probe(base).await?;
    match serde_json::from_slice::<Status>(&body) {
        Ok(s) if status == 200 && s.service == "folio-cloud" && s.proto_major == wire::PROTO_MAJOR => Ok(ServerInfo { version: s.version, passkeys: s.passkeys, android: s.android, passkeys_at: s.passkeys_at }),
        Ok(s) if status == 200 && s.service == "folio-cloud" => bail!(AccountError::version(s.proto_major)),
        _ => bail!(AccountError::NotFolioCloud),
    }
}

impl Account {
    pub async fn info(&self) -> Result<AccountInfo> {
        let s: AccountSpace = self.t.cbor::<(), _>("GET", "/account/info", None, true).await?;
        Ok(AccountInfo { email: s.email, name: s.name, used_bytes: s.used_bytes, quota_bytes: s.quota_bytes, recovery_ms: s.recovery_ms, plan: s.plan, plans_at: s.plans_at.filter(|u| u.starts_with("https://") || (cfg!(debug_assertions) && u.starts_with("http://"))), paid: s.paid })
    }

    /// How those this account shares with see it; empty: by its address.
    pub async fn set_name(&self, name: &str) -> Result<()> {
        self.t.cbor("PUT", "/account/name", Some(&folio_cloud_proto::api::AccountName { name: name.into() }), true).await
    }

    /// The account's devices, this one first, then the last seen.
    pub async fn devices(&self) -> Result<Vec<DeviceInfo>> {
        let list = self.keeper().list().await?;
        let rows = self.t.cbor::<(), Devices>("GET", "/devices", None, true).await?.devices;
        let me = self.device.id();
        // A device with a session that never opened the keys is not in the signed list; one whose removal was
        // cut short is still there. Both can be removed.
        let gone: Vec<Uuid> = rows.iter().filter(|r| r.left && r.id != me).map(|r| r.id).collect();
        let mut out: Vec<DeviceInfo> = rows
            .into_iter()
            .filter(|r| !gone.contains(&r.id) && (!r.revoked || list.device(&r.id).is_some()))
            .map(|r| DeviceInfo { id: r.id, label: r.label, added_ms: list.device(&r.id).map_or(r.added_ms, |d| d.added_ms), last_seen_ms: r.last_seen_ms, this_device: r.id == me })
            .collect();
        for d in list.devices.iter().filter(|d| !gone.contains(&d.id) && !out.iter().any(|o| o.id == d.id)).collect::<Vec<_>>() {
            // Signed, but the server says nothing of it.
            out.push(DeviceInfo { id: d.id, label: String::new(), added_ms: d.added_ms, last_seen_ms: None, this_device: d.id == me });
        }
        out.sort_by_key(|d| (!d.this_device, std::cmp::Reverse(d.last_seen_ms), d.id));
        Ok(out)
    }

    /// Make a new recovery key; the previous one stops working. Needs [`Account::confirm_password`] first.
    pub async fn new_recovery_key(&self) -> Result<RecoveryKey> {
        let rk = RecoveryKey::generate();
        let owner = opaque::owner_account(self.account);
        self.up_to_date().await?;
        let wrapped = slots_of(&self.keys().ak, |ak| renew::seal_recovery(&rk, &owner, ak), |k| acct::seal_recovery_slot(&rk, Purpose::AccountKey, &owner, k))?;
        put_slot(&self.t, SlotKind::Recovery, wrapped, Some(*rk.proof(self.account))).await.map_err(needs_password)?;
        folio_log::info("sync: recovery key replaced", &[("account", folio_log::text(self.account.to_string()))]);
        Ok(rk)
    }

    pub(crate) async fn notebook_rows(&self) -> Result<Vec<folio_cloud_proto::api::NotebookRow>> {
        Ok(self.t.cbor::<(), Notebooks>("GET", "/notebooks", None, true).await?.notebooks)
    }

    pub async fn notebooks(&self) -> Result<Vec<CloudNotebook>> {
        let rows = self.notebook_rows().await?;
        // Until this account gives it a name, a notebook of a team has the one it has there.
        let teams = if rows.iter().any(|n| n.team.is_some() && n.name.is_none()) { self.teams().await? } else { Vec::new() };
        let there = |id: Uuid| teams.iter().flat_map(|t| &t.notebooks).find(|n| n.id == id)?.name.clone();
        Ok(rows
            .into_iter()
            .map(|n| CloudNotebook {
                id: n.id,
                name: n.name.and_then(|s| names::open(&self.keys().ak, self.account, n.id, &s).ok()).or_else(|| there(n.id)),
                team: n.team,
                own_password: n.own_password,
                owned: n.role == Role::Owner,
                bytes: n.bytes,
                changed_ms: Some(n.changed_ms),
            })
            .collect())
    }

    /// Set the name this account sees for a notebook (encrypted).
    pub async fn name_notebook(&self, notebook: Uuid, name: &str) -> Result<()> {
        let sealed = names::seal(&self.keys().ak, self.account, notebook, name.trim());
        self.t.cbor("PUT", &format!("/notebooks/{notebook}/name"), Some(&PutName { sealed }), true).await
    }

    /// Delete a notebook this account owns from the server. Needs [`Account::confirm_password`] first. The
    /// copies on devices stay. One that is not there any more is fine.
    pub async fn delete_notebook(&self, notebook: Uuid) -> Result<()> {
        use crate::transport::Transport as _;
        match self.t.delete_notebook(notebook).await {
            Err(e) if matches!(e.downcast_ref::<Rejected>(), Some(Rejected(Reject::UnknownNotebook))) => {}
            r => r.map_err(needs_password)?,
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
        // The snapshot comes down and then goes in, which takes as long.
        let total = (size.snapshot_bytes * 2 + size.batch_bytes).max(1);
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
        let key = self.prove_member_key(notebook).await?;
        let owner = opaque::owner_notebook(notebook, self.account);
        opaque_register(&self.t, OpaqueScope::Notebook(notebook), &owner, password, Some(&|ek: &ExportKey| Ok(vec![acct::seal_opaque_slot(ek, Purpose::MemberKey, &owner, &key)]))).await?;
        folio_log::info("sync: notebook password replaced", &[("notebook", folio_log::text(notebook.to_string()))]);
        Ok(())
    }

    /// `key` opens the notebook in the cloud from now on, and the recovery key it had does not. As
    /// [`Account::set_notebook_password`], nothing is asked.
    pub async fn set_notebook_recovery(&self, notebook: Uuid, key: &RecoveryKey) -> Result<()> {
        let mk = self.prove_member_key(notebook).await?;
        let s = Slot { kind: SlotKind::Recovery, wrapped: acct::seal_recovery_slot(key, Purpose::MemberKey, &opaque::owner_notebook(notebook, self.account), &mk) };
        self.t.cbor::<_, ()>("PUT", &format!("/notebooks/{notebook}/slots"), Some(&PutSlots { slots: vec![s] }), true).await?;
        folio_log::info("sync: notebook recovery key replaced", &[("notebook", folio_log::text(notebook.to_string()))]);
        Ok(())
    }

    /// Show the server that this device holds the member key of `notebook`, and return it.
    async fn prove_member_key(&self, notebook: Uuid) -> Result<Zeroizing<[u8; 32]>> {
        let access = self.access(notebook, None).await?;
        if access.kind != Recipient::Member {
            return Err(AccountError::OpensAnotherWay.into());
        }
        let c: MemberChallenge = self.t.cbor::<(), _>("POST", &format!("/notebooks/{notebook}/prove"), None, true).await?;
        let value = roster::open_member_challenge(&c.sealed, &access.recipient, notebook, self.account).map_err(|e| anyhow!("the server's challenge: {e}"))?;
        self.t.cbor::<_, ()>("POST", &format!("/notebooks/{notebook}/prove/finish"), Some(&MemberProof { challenge: c.challenge, value }), true).await?;
        Ok(Zeroizing::new(*access.recipient.secret()))
    }

    /// The notebook of `store`, which this account owns alone, has `password` in the cloud from now on (or a new
    /// one, if it had another), and `recovery` opens it too; `None`: it has none, and the account opens it. The
    /// notebook's keys change, and those of its history are sealed again: what is there stays readable, only the
    /// new way. `reseal`: whoever attaches `store` next also uploads everything again under the new key and
    /// deletes what was there. No engine may have the store. Calling it again finishes one that was cut short.
    pub async fn set_own_password(&self, store: &Arc<Mutex<Store>>, password: Option<&[u8]>, recovery: Option<&RecoveryKey>, reseal: bool) -> Result<()> {
        let id = cloud_notebook(store).await?.context("this notebook was never published or joined")?;
        let (r, _) = self.verified_roster(id, Some(store)).await?;
        if r.own_password == password.is_some() {
            if let Some(pw) = password {
                self.set_notebook_password(id, pw).await?;
                if let Some(k) = recovery {
                    self.set_notebook_recovery(id, k).await?;
                }
            }
            return self.rekeyed(id, store).await;
        }
        if r.current_members().count() != 1 {
            bail!("a notebook with other members keeps opening as it does");
        }
        let owner = opaque::owner_notebook(id, self.account);
        let mut slots = Vec::new();
        let mut member = None;
        let (to, public) = match password {
            Some(pw) => {
                let ek = opaque_register(&self.t, OpaqueScope::Notebook(id), &owner, pw, None).await?;
                let mk = roster::member_key_generate();
                slots.push(Slot { kind: SlotKind::Opaque, wrapped: acct::seal_opaque_slot(&ek, Purpose::MemberKey, &owner, mk.secret()) });
                slots.extend(recovery.map(|k| Slot { kind: SlotKind::Recovery, wrapped: acct::seal_recovery_slot(k, Purpose::MemberKey, &owner, mk.secret()) }));
                let public = mk.public();
                member = Some(mk);
                (Recipient::Member, public)
            }
            None => {
                self.prove_member_key(id).await?;
                (Recipient::Identity, self.keys().identity.x25519.public())
            }
        };
        for attempt in 0..5 {
            let (r, head) = self.verified_roster(id, Some(store)).await?;
            let mut keys = self.epoch_keys(id, &r).await?;
            let nk = NotebookKey::generate();
            let mut next = r.next();
            next.own_password = password.is_some();
            for m in &mut next.members {
                m.member_key = (m.account == self.account && password.is_some()).then_some(public);
            }
            next.rotate(&nk, head + 1, &[]);
            let epoch = next.epoch();
            keys.push((epoch, nk));
            let mut envelopes = Vec::new();
            for (e, nk) in &keys {
                let sealed = roster::seal_envelope(nk, id, *e, self.account, to, &public).map_err(|e| anyhow!("{e}"))?;
                envelopes.push(EnvelopePut { account: self.account, epoch: *e, sealed });
            }
            if reseal {
                let v = format!("start {epoch}");
                blocking(store, move |s| s.kv_set(KV_RESEAL, v.as_bytes())).await?;
            }
            if let Some(mk) = &member {
                // Before the server has it: the answer may be lost.
                self.place.put(&secrets::member_key(self.account, id), mk.secret())?;
            }
            let req = RekeyNotebook { roster: next.sign(self.account, &self.keys().identity.ed25519), envelopes, slots: slots.clone() };
            match self.t.cbor::<_, ()>("POST", &format!("/notebooks/{id}/rekey"), Some(&req), true).await {
                Ok(()) => {
                    folio_log::info("sync: notebook opens another way", &[("notebook", folio_log::text(id.to_string())), ("own_password", password.is_some().into()), ("epoch", (epoch as i64).into()), ("reseal", reseal.into())]);
                    return self.rekeyed(id, store).await;
                }
                Err(e) if http_status(&e) == Some(409) && attempt < 4 => rt::sleep(Duration::from_millis(50 << attempt)).await,
                Err(e) => return Err(e),
            }
        }
        unreachable!("the loop returns")
    }

    /// Keep in the store what opens the notebook now, also without a connection.
    async fn rekeyed(&self, id: Uuid, store: &Arc<Mutex<Store>>) -> Result<()> {
        let access = self.access(id, None).await?;
        let (bundle, keys) = (self.t.roster(id).await?, self.t.member_keys(id).await?);
        let (bundle, keys) = (wire::encode(&bundle), wire::encode(&keys));
        blocking(store, move |s| {
            s.kv_set(KV_BUNDLE, &bundle)?;
            s.kv_set(KV_ENVELOPES, &keys)
        })
        .await?;
        remember_kind(store, access.kind).await
    }
}
