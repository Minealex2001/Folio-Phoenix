//! A Folio Cloud account on this device (docs/PLAN_FOLIO_CLOUD.md 6.2–6.5, formats in
//! docs/FOLIO_CLOUD_CRIPTO.md):
//!
//! - [`request_code`], then [`create_account`] (code + encryption password, optionally a recovery
//!   key) or [`sign_in`] (code + the password or the recovery key). The code only signs the device
//!   in; the account key comes from a slot opened with the password's OPAQUE export key or with the
//!   recovery key, and never leaves the device in clear.
//! - [`Account::resume`]: the same device later, from what it saved (keychain + `account.json`).
//! - Notebooks: [`Account::publish`] (with or without its own password), [`Account::join`],
//!   [`Account::attach`], [`Account::add_member`], [`Account::remove_member`] and
//!   [`Account::rotate_epoch`].
//!
//! Secrets live in a [`folio_secrets::SecretStore`] (the system keychain; a file only in tests and
//! development, `secrets.rs`); `<data dir>/cloud/account.json` keeps only ids, the address and the
//! identity's public keys.
//!
//! Not here yet: passkeys and PRF (C3b), adding a device with a code from another device (PAKE, C3c),
//! invitations and adding members to own-password notebooks (C7).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow, bail};
use folio_cloud_proto::account::{self as acct, AccountKey, DeviceList, Identity, IdentityPublic, Purpose, SlotKind};
use folio_cloud_proto::api::{
    AccountCard, AccountKeys, AccountSetup, AccountState, CreateNotebook, EmailStart, EmailVerify, EnvelopePut, MemberKeys, OpaqueFinish, OpaqueReply, OpaqueScope,
    OpaqueStart, PutDeviceList, PutRoster, PutSlots, Reauth, SessionInfo, Slot,
};
use folio_cloud_proto::crypto::{X25519Pair, hex, unhex};
use folio_cloud_proto::opaque::{self, ExportKey};
use folio_cloud_proto::recovery::RecoveryKey;
use folio_cloud_proto::roster::{self, NotebookKey, OwnerPin, Recipient, Roster};
use folio_cloud_proto::wire::Role;
use folio_cloud_proto::Uuid;
use folio_secrets::SecretStore;
use folio_store::{Store, StoreOptions};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::device::{Device, SecretKeyStore};
use crate::engine::{Engine, EngineConfig, KV_NOTEBOOK, NotebookAccess, NotebookSync, blocking};
use crate::secrets;
use crate::transport::{Transport, WsTransport, http_status};

/// How a sign-in (or a notebook) opens: the password, or the recovery key.
#[derive(Clone, Copy)]
pub enum Unlock<'a> {
    Password(&'a [u8]),
    Recovery(&'a RecoveryKey),
}

/// Why an account call failed in a way the caller shows differently.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountError {
    WrongCode,
    /// No valid code (expired, used up, or never sent): ask for a new one.
    CodeGone,
    WrongPassword,
    WrongRecoveryKey,
    /// Too many tries: wait this long.
    Locked { retry_after_ms: u64 },
    /// `create_account` for an address that has an account (sign in instead), or `sign_in` for one
    /// that has none yet (create it).
    AccountExists,
    NoAccount,
    /// The notebook has its own password: give it (or its recovery key).
    NeedsNotebookPassword,
}

impl std::fmt::Display for AccountError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            AccountError::WrongCode => "wrong code",
            AccountError::CodeGone => "no valid code: ask for a new one",
            AccountError::WrongPassword => "wrong password",
            AccountError::WrongRecoveryKey => "wrong recovery key",
            AccountError::Locked { .. } => "too many tries: wait and try again",
            AccountError::AccountExists => "this address has an account already",
            AccountError::NoAccount => "this address has no account yet",
            AccountError::NeedsNotebookPassword => "this notebook has its own password",
        })
    }
}

impl std::error::Error for AccountError {}

fn rejected_locked(e: &anyhow::Error) -> Option<u64> {
    match e.downcast_ref::<crate::transport::Rejected>() {
        Some(crate::transport::Rejected(folio_cloud_proto::wire::Reject::RateLimited { retry_after_ms })) => Some(*retry_after_ms),
        _ => None,
    }
}

/// What the device remembers (no secrets): `<data dir>/cloud/account.json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Saved {
    format: u32,
    base: String,
    email: String,
    account: Uuid,
    device: Uuid,
    identity_x25519: String,
    identity_ed25519: String,
}

fn saved_path(data_dir: &Path) -> PathBuf {
    data_dir.join("cloud").join("account.json")
}

/// Where the account lives on this device: its data folder and its secret store.
#[derive(Clone)]
pub struct Place {
    pub data_dir: PathBuf,
    pub secrets: Arc<dyn SecretStore>,
}

impl Place {
    /// The keychain of service `service` (a file with `FOLIO_TEST_NO_KEYRING`, `secrets.rs`).
    pub fn new(data_dir: &Path, service: &str) -> Place {
        Place { data_dir: data_dir.to_path_buf(), secrets: secrets::secret_store(service, data_dir) }
    }

    /// This folder's device (made on first use).
    pub fn device(&self) -> Result<Arc<Device>> {
        Ok(Arc::new(Device::load_or_create(Box::new(SecretKeyStore::in_data_dir(&self.data_dir, self.secrets.clone())))?))
    }

    fn put(&self, key: &str, v: &[u8]) -> Result<()> {
        self.secrets.put(key, v).map_err(|e| anyhow!("keychain: {e}"))
    }

    fn get(&self, key: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        self.secrets.get(key).map_err(|e| anyhow!("keychain: {e}"))
    }
}

/// A signed-in account on this device.
pub struct Account {
    pub base: String,
    pub email: String,
    pub account: Uuid,
    pub session: String,
    pub device: Arc<Device>,
    ak: AccountKey,
    identity: Arc<Identity>,
    place: Place,
    t: WsTransport,
}

impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Account").field("account", &self.account).field("device", &self.device.id()).finish_non_exhaustive()
    }
}

fn normalize(email: &str) -> String {
    email.trim().to_lowercase()
}

/// Ask the server to mail a sign-in code to `email`.
pub async fn request_code(base: &str, email: &str) -> Result<()> {
    WsTransport::new(base, "").cbor("POST", "/auth/email/start", Some(&EmailStart { email: normalize(email) }), false).await
}

async fn verify_code(base: &str, email: &str, code: &str, device: &Device, label: &str) -> Result<SessionInfo> {
    let req = EmailVerify { email: normalize(email), code: code.to_string(), device: device.id(), label: label.to_string(), device_key: device.public_key() };
    WsTransport::new(base, "").cbor("POST", "/auth/email/verify", Some(&req), false).await.map_err(|e| match http_status(&e) {
        Some(401) => AccountError::WrongCode.into(),
        Some(410) => AccountError::CodeGone.into(),
        _ => e,
    })
}

async fn opaque_register(t: &WsTransport, scope: OpaqueScope, owner: &str, password: &[u8]) -> Result<ExportKey> {
    let (req, st) = opaque::client_register_start(password).map_err(|e| anyhow!("{e}"))?;
    let r: OpaqueReply = t.cbor("POST", "/opaque/register/start", Some(&OpaqueStart { scope, message: req }), true).await?;
    let (upload, ek) = st.finish(password, owner, &r.message).map_err(|e| anyhow!("{e}"))?;
    t.cbor::<_, ()>("POST", "/opaque/register/finish", Some(&OpaqueFinish { scope, login: None, message: upload }), true).await?;
    Ok(ek)
}

async fn opaque_login(t: &WsTransport, scope: OpaqueScope, owner: &str, password: &[u8]) -> Result<ExportKey> {
    let (req, st) = opaque::client_login_start(password).map_err(|e| anyhow!("{e}"))?;
    let r: OpaqueReply = t.cbor("POST", "/opaque/login/start", Some(&OpaqueStart { scope, message: req }), true).await.map_err(|e| match rejected_locked(&e) {
        Some(ms) => AccountError::Locked { retry_after_ms: ms }.into(),
        None => e,
    })?;
    let (fin, ek) = st.finish(password, owner, &r.message).map_err(|_| AccountError::WrongPassword)?;
    t.cbor::<_, ()>("POST", "/opaque/login/finish", Some(&OpaqueFinish { scope, login: r.login, message: fin }), true).await.map_err(|e| match http_status(&e) {
        Some(401) => AccountError::WrongPassword.into(),
        _ => e,
    })?;
    Ok(ek)
}

fn slot<'a>(slots: &'a [Slot], kind: SlotKind) -> Option<&'a [u8]> {
    slots.iter().find(|s| s.kind == kind).map(|s| s.wrapped.as_slice())
}

/// Create the account of `email` on its first device: the code just mailed, the encryption password
/// (required) and, if `with_recovery`, a recovery key to show once (the caller shows it; skipping
/// it means a forgotten password loses the account's data).
pub async fn create_account(base: &str, email: &str, code: &str, password: &[u8], with_recovery: bool, place: &Place, label: &str) -> Result<(Account, Option<RecoveryKey>)> {
    let device = place.device()?;
    let info = verify_code(base, email, code, &device, label).await?;
    if info.state != AccountState::New {
        bail!(AccountError::AccountExists);
    }
    create_with(base, email, info, device, password, with_recovery, place).await
}

/// Sign this device in to an existing account: the code just mailed, then the encryption password or
/// the recovery key. The device adds itself to the account's signed device list.
pub async fn sign_in(base: &str, email: &str, code: &str, unlock: Unlock<'_>, place: &Place, label: &str) -> Result<Account> {
    let device = place.device()?;
    let info = verify_code(base, email, code, &device, label).await?;
    if info.state != AccountState::Ready {
        bail!(AccountError::NoAccount);
    }
    sign_in_with(base, email, info, device, unlock, place).await
}

/// One code, then whichever applies: sign in with `password` if the address has an account, else
/// create it (development wiring and tests). `true` when it was created.
pub async fn sign_in_or_create(base: &str, email: &str, code: &str, password: &[u8], place: &Place, label: &str) -> Result<(Account, bool)> {
    let device = place.device()?;
    let info = verify_code(base, email, code, &device, label).await?;
    match info.state {
        AccountState::Ready => Ok((sign_in_with(base, email, info, device, Unlock::Password(password), place).await?, false)),
        AccountState::New => Ok((create_with(base, email, info, device, password, false, place).await?.0, true)),
    }
}

async fn create_with(base: &str, email: &str, info: SessionInfo, device: Arc<Device>, password: &[u8], with_recovery: bool, place: &Place) -> Result<(Account, Option<RecoveryKey>)> {
    let t = WsTransport::new(base, &info.session);
    let owner = opaque::owner_account(info.account);
    let ek = opaque_register(&t, OpaqueScope::Account, &owner, password).await?;
    let ak = AccountKey::generate();
    let identity = Identity::generate();
    let mut slots = vec![Slot { kind: SlotKind::Opaque, wrapped: acct::seal_opaque_slot(&ek, Purpose::AccountKey, &owner, ak.bytes()) }];
    let rk = with_recovery.then(RecoveryKey::generate);
    if let Some(rk) = &rk {
        slots.push(Slot { kind: SlotKind::Recovery, wrapped: acct::seal_recovery_slot(rk, Purpose::AccountKey, &owner, ak.bytes()) });
    }
    let list = DeviceList { account: info.account, version: 1, devices: vec![acct::ListedDevice { id: device.id(), ed25519: device.public_key(), added_ms: folio_log::now_ms() }] };
    let setup = AccountSetup {
        identity: identity.public(),
        sealed_identity: identity.seal(&ak, info.account),
        slots,
        device_list: list.sign(&identity.ed25519),
        ak_proof: *ak.proof(info.account),
    };
    t.cbor::<_, ()>("PUT", "/account/setup", Some(&setup), true).await.context("putting the account keys")?;
    let a = Account { base: base.trim_end_matches('/').to_string(), email: normalize(email), account: info.account, session: info.session, device, ak, identity: Arc::new(identity), place: place.clone(), t };
    a.save()?;
    folio_log::info("sync: account created", &[("account", folio_log::text(a.account.to_string())), ("recovery_key", with_recovery.into())]);
    Ok((a, rk))
}

async fn sign_in_with(base: &str, email: &str, info: SessionInfo, device: Arc<Device>, unlock: Unlock<'_>, place: &Place) -> Result<Account> {
    let t = WsTransport::new(base, &info.session);
    let owner = opaque::owner_account(info.account);
    let ak = match unlock {
        Unlock::Password(pw) => {
            let ek = opaque_login(&t, OpaqueScope::Account, &owner, pw).await?;
            let keys: AccountKeys = t.cbor::<(), _>("GET", "/account/keys", None, true).await?;
            let s = slot(&keys.slots, SlotKind::Opaque).context("the account has no password slot")?;
            AccountKey::from_bytes(&*acct::open_opaque_slot(&ek, Purpose::AccountKey, &owner, s).map_err(|_| AccountError::WrongPassword)?)
        }
        Unlock::Recovery(rk) => {
            let keys: AccountKeys = t.cbor::<(), _>("GET", "/account/keys", None, true).await?;
            let s = slot(&keys.slots, SlotKind::Recovery).ok_or(AccountError::WrongRecoveryKey)?;
            AccountKey::from_bytes(&*acct::open_recovery_slot(rk, Purpose::AccountKey, &owner, s).map_err(|_| AccountError::WrongRecoveryKey)?)
        }
    };
    let a = Account::open(base, email, info.account, info.session, device, ak, place, t).await?;
    folio_log::info("sync: device signed in", &[("account", folio_log::text(a.account.to_string())), ("device", folio_log::text(a.device.id().to_string()))]);
    Ok(a)
}

impl Account {
    #[allow(clippy::too_many_arguments)]
    async fn open(base: &str, email: &str, account: Uuid, session: String, device: Arc<Device>, ak: AccountKey, place: &Place, t: WsTransport) -> Result<Account> {
        let keys: AccountKeys = t.cbor::<(), _>("GET", "/account/keys", None, true).await?;
        if keys.account != account {
            bail!("the server answered for another account");
        }
        // A device that knew this account before must see the same identity.
        if let Some(saved) = read_saved(&place.data_dir)? {
            if saved.account == account && (saved.identity_ed25519 != hex(&keys.identity.ed25519) || saved.identity_x25519 != hex(&keys.identity.x25519)) {
                bail!("the server lists another identity for this account than this device saw before");
            }
        }
        let identity = Identity::open(&ak, account, &keys.sealed_identity, &keys.identity).map_err(|e| anyhow!("the account identity: {e}"))?;
        let a = Account { base: base.trim_end_matches('/').to_string(), email: normalize(email), account, session, device, ak, identity: Arc::new(identity), place: place.clone(), t };
        // Add this device to the signed list if it is not there (or has another key).
        let list = DeviceList::verify(&keys.device_list, account, &a.identity.ed25519.public()).map_err(|e| anyhow!("the account's device list: {e}"))?;
        if list.device(&a.device.id()).is_none_or(|d| d.ed25519 != a.device.public_key()) {
            let next = list.with_device(a.device.id(), a.device.public_key(), folio_log::now_ms());
            a.t.cbor::<_, ()>("PUT", "/account/devices", Some(&PutDeviceList { signed: next.sign(&a.identity.ed25519) }), true).await.context("adding this device to the account")?;
        }
        a.save()?;
        Ok(a)
    }

    fn save(&self) -> Result<()> {
        self.place.put(&secrets::account_key(self.account), self.ak.bytes())?;
        self.place.put(&secrets::session_key(self.device.id()), self.session.as_bytes())?;
        let s = Saved {
            format: 1,
            base: self.base.clone(),
            email: self.email.clone(),
            account: self.account,
            device: self.device.id(),
            identity_x25519: hex(&self.identity.x25519.public()),
            identity_ed25519: hex(&self.identity.ed25519.public()),
        };
        let p = saved_path(&self.place.data_dir);
        std::fs::create_dir_all(p.parent().expect("a folder"))?;
        std::fs::write(&p, serde_json::to_vec_pretty(&s)?).with_context(|| format!("writing {}", p.display()))?;
        Ok(())
    }

    /// The account this data folder signed in to before, if its session and keys are still good
    /// (`None`: sign in again).
    pub async fn resume(place: &Place, base: &str) -> Result<Option<Account>> {
        let Some(s) = read_saved(&place.data_dir)? else { return Ok(None) };
        if s.base != base.trim_end_matches('/') {
            return Ok(None);
        }
        let device = place.device()?;
        if device.id() != s.device {
            return Ok(None);
        }
        let (Some(ak), Some(session)) = (place.get(&secrets::account_key(s.account))?, place.get(&secrets::session_key(s.device))?) else { return Ok(None) };
        let ak: [u8; 32] = ak.as_slice().try_into().context("stored account key is malformed")?;
        let session = String::from_utf8(session.to_vec()).context("stored session is malformed")?;
        let t = WsTransport::new(base, &session);
        if !t.session_valid().await? {
            return Ok(None);
        }
        Ok(Some(Account::open(base, &s.email, s.account, session, device, AccountKey::from_bytes(&ak), place, t).await?))
    }

    /// Forget this device's session (here and on the server) and its account key.
    pub async fn sign_out(self) -> Result<()> {
        let _ = self.t.cbor::<(), ()>("POST", "/auth/logout", None, true).await;
        let _ = self.place.secrets.delete(&secrets::session_key(self.device.id()));
        let _ = self.place.secrets.delete(&secrets::account_key(self.account));
        let _ = std::fs::remove_file(saved_path(&self.place.data_dir));
        Ok(())
    }

    pub fn transport(&self) -> WsTransport {
        self.t.clone()
    }

    pub fn identity_public(&self) -> IdentityPublic {
        self.identity.public()
    }

    pub fn engine_config(&self) -> EngineConfig {
        EngineConfig::new(self.account, &self.session)
    }

    /// Start the sync engine for this account (on the current tokio runtime).
    pub fn start_engine(&self, cfg: EngineConfig) -> Engine {
        Engine::start(self.transport(), self.device.clone(), cfg)
    }

    /// After signing in with the recovery key: register a new encryption password (the account key
    /// proves the right to replace the old one) and its slot.
    pub async fn reset_password(&self, password: &[u8]) -> Result<()> {
        self.t.cbor::<_, ()>("POST", "/account/reauth", Some(&Reauth { ak_proof: *self.ak.proof(self.account) }), true).await?;
        let owner = opaque::owner_account(self.account);
        let ek = opaque_register(&self.t, OpaqueScope::Account, &owner, password).await?;
        let s = Slot { kind: SlotKind::Opaque, wrapped: acct::seal_opaque_slot(&ek, Purpose::AccountKey, &owner, self.ak.bytes()) };
        self.t.cbor::<_, ()>("PUT", "/account/slots", Some(&PutSlots { slots: vec![s] }), true).await?;
        folio_log::info("sync: encryption password replaced", &[("account", folio_log::text(self.account.to_string()))]);
        Ok(())
    }

    // -------------------------------------------------------------- notebooks

    fn identity_access(&self) -> NotebookAccess {
        let x = X25519Pair::from_secret(self.identity.x25519.secret()).expect("own identity key");
        NotebookAccess { account: self.account, recipient: Arc::new(x), kind: Recipient::Identity, identity_ed25519: self.identity.ed25519.public() }
    }

    /// What opens `notebook`'s keys for this account: the identity (no own password), or the member
    /// key, from the keychain, else opened with `unlock` (the notebook's password or its recovery
    /// key) and then kept in the keychain.
    pub async fn access(&self, notebook: Uuid, unlock: Option<Unlock<'_>>) -> Result<NotebookAccess> {
        let mk: MemberKeys = self.t.member_keys(notebook).await?;
        if !mk.own_password {
            return Ok(self.identity_access());
        }
        let key = secrets::member_key(self.account, notebook);
        let secret: Zeroizing<[u8; 32]> = match self.place.get(&key)? {
            Some(v) if v.len() == 32 => {
                let mut b = Zeroizing::new([0u8; 32]);
                b.copy_from_slice(&v);
                b
            }
            _ => {
                let owner = opaque::owner_notebook(notebook, self.account);
                let opened = match unlock.ok_or(AccountError::NeedsNotebookPassword)? {
                    Unlock::Password(pw) => {
                        let ek = opaque_login(&self.t, OpaqueScope::Notebook(notebook), &owner, pw).await?;
                        let s = slot(&mk.slots, SlotKind::Opaque).context("no password slot for this notebook")?;
                        acct::open_opaque_slot(&ek, Purpose::MemberKey, &owner, s).map_err(|_| AccountError::WrongPassword)?
                    }
                    Unlock::Recovery(rk) => {
                        let s = slot(&mk.slots, SlotKind::Recovery).ok_or(AccountError::WrongRecoveryKey)?;
                        acct::open_recovery_slot(rk, Purpose::MemberKey, &owner, s).map_err(|_| AccountError::WrongRecoveryKey)?
                    }
                };
                self.place.put(&key, &opened[..])?;
                opened
            }
        };
        let pair = X25519Pair::from_secret(&secret).map_err(|e| anyhow!("member key: {e}"))?;
        Ok(NotebookAccess { account: self.account, recipient: Arc::new(pair), kind: Recipient::Member, identity_ed25519: self.identity.ed25519.public() })
    }

    /// Put a local notebook in the cloud (this account as owner) and upload its first snapshot.
    /// `own_password`: the notebook's own password (an OPAQUE registration of its own; a recovery key
    /// for it is made if `with_recovery`). Returns the cloud id, whether it was published now
    /// (false: it already was) and the notebook's recovery key to show once.
    pub async fn publish(&self, store: Arc<Mutex<Store>>, own_password: Option<&[u8]>, with_recovery: bool) -> Result<(Uuid, bool, Option<RecoveryKey>)> {
        if let Some(id) = cloud_notebook(&store).await? {
            return Ok((id, false, None));
        }
        let id = Uuid::new_v4();
        let nk = NotebookKey::generate();
        let mut slots = Vec::new();
        let mut rk_out = None;
        let (member_key, access) = match own_password {
            None => (None, self.identity_access()),
            Some(pw) => {
                let owner = opaque::owner_notebook(id, self.account);
                let ek = opaque_register(&self.t, OpaqueScope::Notebook(id), &owner, pw).await?;
                let mk = roster::member_key_generate();
                slots.push(Slot { kind: SlotKind::Opaque, wrapped: acct::seal_opaque_slot(&ek, Purpose::MemberKey, &owner, mk.secret()) });
                if with_recovery {
                    let rk = RecoveryKey::generate();
                    slots.push(Slot { kind: SlotKind::Recovery, wrapped: acct::seal_recovery_slot(&rk, Purpose::MemberKey, &owner, mk.secret()) });
                    rk_out = Some(rk);
                }
                self.place.put(&secrets::member_key(self.account, id), mk.secret())?;
                let public = mk.public();
                (Some(public), NotebookAccess { account: self.account, recipient: Arc::new(mk), kind: Recipient::Member, identity_ed25519: self.identity.ed25519.public() })
            }
        };
        let r = Roster::new(id, self.account, self.identity.public(), member_key, &nk);
        let envelopes = roster::envelopes_for(&r, &nk, 1).map_err(|e| anyhow!("{e}"))?.into_iter().map(|(account, sealed)| EnvelopePut { account, epoch: 1, sealed }).collect();
        let create = CreateNotebook { notebook: id, roster: r.sign(self.account, &self.identity.ed25519), envelopes, slots };
        crate::bootstrap::publish(&self.t, &self.device, &self.engine_config(), NotebookSync { notebook: id, access, store }, create).await?;
        Ok((id, true, rk_out))
    }

    /// Build `notebook` at `path` on this device from the server.
    pub async fn join(&self, notebook: Uuid, unlock: Option<Unlock<'_>>, path: &Path, opts: StoreOptions) -> Result<Arc<Mutex<Store>>> {
        let access = self.access(notebook, unlock).await?;
        crate::bootstrap::join(&self.t, &self.device, &self.engine_config(), notebook, access, path, opts).await
    }

    /// Keep a published or joined notebook in sync with `engine`. Returns its cloud id.
    pub async fn attach(&self, engine: &Engine, store: Arc<Mutex<Store>>, unlock: Option<Unlock<'_>>) -> Result<Uuid> {
        let id = cloud_notebook(&store).await?.context("this notebook was never published or joined")?;
        let access = self.access(id, unlock).await?;
        engine.attach(NotebookSync { notebook: id, access, store }).await?;
        Ok(id)
    }

    /// The notebook's roster, verified against the owner this device pinned for it (`store`: the
    /// local copy, where the pin is kept; `None`: trust on first sight).
    async fn verified_roster(&self, notebook: Uuid, store: Option<&Arc<Mutex<Store>>>) -> Result<(Roster, u64)> {
        let b = self.t.roster(notebook).await?;
        let pin: Option<OwnerPin> = match store {
            Some(s) => blocking(s, |s| Ok(s.kv_get("local.sync.owner")?.and_then(|v| serde_json::from_slice(&v).ok()))).await?,
            None => None,
        };
        let handovers: Vec<Vec<u8>> = b.handovers.iter().map(|h| h.to_vec()).collect();
        let (r, _) = Roster::verify(&b.roster, notebook, pin.as_ref(), &handovers).map_err(|e| anyhow!("{e}"))?;
        if r.owner != self.account || r.member(&self.account).is_none_or(|m| m.identity != self.identity.public()) {
            bail!("only the notebook's owner changes its roster");
        }
        Ok((r, b.head))
    }

    /// Every epoch key this account holds for `notebook` (opened from its envelopes).
    async fn epoch_keys(&self, notebook: Uuid, r: &Roster) -> Result<Vec<(u32, NotebookKey)>> {
        let access = self.access(notebook, None).await?;
        let mk = self.t.member_keys(notebook).await?;
        let mut out = Vec::new();
        for e in &mk.envelopes {
            let check = r.epoch_info(e.epoch).context("envelope of an unknown epoch")?.key_check;
            out.push((e.epoch, roster::open_envelope(&e.sealed, &access.recipient, notebook, e.epoch, self.account, access.kind, &check).map_err(|e| anyhow!("{e}"))?));
        }
        Ok(out)
    }

    /// Add the account of `email` to a notebook this account owns (no own password: members of
    /// own-password notebooks need their own member key, C7), with `role` from the current epoch
    /// on. It gets the key of every epoch this account holds, so it reads the history too.
    pub async fn add_member(&self, notebook: Uuid, store: Option<&Arc<Mutex<Store>>>, email: &str, role: Role) -> Result<Uuid> {
        if role == Role::Owner {
            bail!("handing the notebook over is not done here");
        }
        let card: AccountCard = self.t.cbor::<(), _>("GET", &format!("/accounts/lookup?email={}", url_escape(&normalize(email))), None, true).await?;
        let (r, _) = self.verified_roster(notebook, store).await?;
        if r.own_password {
            bail!("adding members to a notebook with its own password comes with invitations (C7)");
        }
        let mut next = r.next();
        next.set_role(card.account, card.identity, None, Some(role));
        let epoch = next.epoch();
        let keys = self.epoch_keys(notebook, &r).await?;
        if !keys.iter().any(|(e, _)| *e == epoch) {
            bail!("no key for the current epoch");
        }
        let mut envelopes = Vec::new();
        for (e, nk) in &keys {
            let sealed = roster::seal_envelope(nk, notebook, *e, card.account, Recipient::Identity, &card.identity.x25519).map_err(|e| anyhow!("{e}"))?;
            envelopes.push(EnvelopePut { account: card.account, epoch: *e, sealed });
        }
        let req = PutRoster { roster: next.sign(self.account, &self.identity.ed25519), envelopes };
        self.t.put_roster(notebook, req).await?;
        folio_log::info("sync: member added", &[("notebook", folio_log::text(notebook.to_string())), ("member", folio_log::text(card.account.to_string()))]);
        Ok(card.account)
    }

    /// Start a new key epoch, without `removed` from it on: a fresh notebook key sealed to every
    /// remaining member. Batches of older epochs stay readable to those who had them; batches of an
    /// older epoch stored after this one starts are refused by every client.
    pub async fn rotate_epoch(&self, notebook: Uuid, store: Option<&Arc<Mutex<Store>>>, removed: &[Uuid]) -> Result<u32> {
        if removed.contains(&self.account) {
            bail!("the owner cannot remove itself");
        }
        for attempt in 0..5 {
            let (r, head) = self.verified_roster(notebook, store).await?;
            let nk = NotebookKey::generate();
            let mut next = r.next();
            next.rotate(&nk, head + 1, removed);
            let epoch = next.epoch();
            let envelopes = roster::envelopes_for(&next, &nk, epoch).map_err(|e| anyhow!("{e}"))?.into_iter().map(|(account, sealed)| EnvelopePut { account, epoch, sealed }).collect();
            match self.t.put_roster(notebook, PutRoster { roster: next.sign(self.account, &self.identity.ed25519), envelopes }).await {
                Ok(()) => {
                    folio_log::info("sync: key epoch started", &[("notebook", folio_log::text(notebook.to_string())), ("epoch", (epoch as i64).into()), ("removed", removed.len().into())]);
                    return Ok(epoch);
                }
                Err(e) if http_status(&e) == Some(409) && attempt < 4 => {
                    folio_log::debug("sync: roster moved on while rotating; retrying", &[("attempt", (attempt as i64).into())]);
                    tokio::time::sleep(std::time::Duration::from_millis(50 << attempt)).await;
                }
                Err(e) => return Err(e),
            }
        }
        unreachable!("the loop returns")
    }

    /// Remove a member: a new epoch without it.
    pub async fn remove_member(&self, notebook: Uuid, store: Option<&Arc<Mutex<Store>>>, member: Uuid) -> Result<u32> {
        self.rotate_epoch(notebook, store, &[member]).await
    }
}

fn read_saved(data_dir: &Path) -> Result<Option<Saved>> {
    match std::fs::read(saved_path(data_dir)) {
        Ok(b) => Ok(serde_json::from_slice::<Saved>(&b).ok().filter(|s| s.format == 1 && unhex(&s.identity_ed25519).is_some())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// The cloud id a local notebook was published or joined as (kv `local.sync.notebook`).
pub async fn cloud_notebook(store: &Arc<Mutex<Store>>) -> Result<Option<Uuid>> {
    blocking(store, |s| linked_notebook(s)).await
}

/// [`cloud_notebook`] on a store at hand (blocking).
pub fn linked_notebook(store: &Store) -> Result<Option<Uuid>> {
    Ok(store.kv_get(KV_NOTEBOOK)?.and_then(|v| String::from_utf8(v).ok()).and_then(|v| v.parse().ok()))
}

pub(crate) fn url_escape(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cloud recovery key and the local notebooks' one are the same format: a key printed by
    /// the store parses here.
    #[test]
    fn recovery_key_format_matches_the_store() {
        let k = RecoveryKey::generate();
        let text = k.to_text();
        let local = folio_store::RecoveryKey::parse(&text).expect("the store reads a cloud recovery key");
        assert_eq!(*local.to_text(), *text, "and prints it the same");
        assert_eq!(RecoveryKey::parse(&local.to_text()).unwrap(), k);
    }

    #[test]
    fn escapes_emails_for_a_query() {
        assert_eq!(url_escape("a+b@c.d"), "a%2Bb%40c.d");
    }
}
