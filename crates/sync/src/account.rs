//! A Folio Cloud account on this device (docs/PLAN_FOLIO_CLOUD.md 6.2–6.5, formats in
//! docs/FOLIO_CLOUD_CRIPTO.md):
//!
//! - [`request_code`], then [`create_account`] (code + encryption password, optionally a recovery
//!   key) or [`sign_in`] (code + the password or the recovery key). The code only gives a session that can do
//!   nothing until it proves itself (the password, the recovery key, a passkey or another device; never the
//!   account key); the account key comes from a slot opened with the password's OPAQUE export key or with
//!   the recovery key, and never leaves the device in clear.
//! - A passkey ([`sign_in_with_passkey`] with the system's dialog, [`sign_in_in_browser`] with the server's
//!   page): it signs in and, if it can do PRF, also opens the account key. Otherwise ([`SignIn::Locked`]) the
//!   session is a [`SignedIn`]: it opens with the password, the recovery key or another device
//!   (`link.rs`). [`Account::add_passkey`], [`Account::passkeys`], [`Account::remove_passkey`].
//! - [`Account::resume_local`]: the same device later, from what it saved (keychain + `account.json`), with no
//!   connection; [`Account::resume`] also asks the server whether the session is still good.
//! - Notebooks: [`Account::publish`] (with or without its own password), [`Account::join`],
//!   [`Account::attach`], [`Account::add_member`], [`Account::remove_member`] and
//!   [`Account::rotate_epoch`].
//!
//! Secrets live in a [`folio_secrets::SecretStore`] (the system keychain; a file only in tests and
//! development, `secrets.rs`); `<data dir>/cloud/account.json` keeps only ids, the address, the
//! identity's public keys and its private ones sealed with the account key (as the server has them).
//!
//! Not here yet: invitations and adding members to own-password notebooks (C7).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow, bail};
use folio_cloud_proto::account::{self as acct, AccountKey, CredId, DeviceList, Identity, IdentityPublic, Purpose, SlotKind};
use folio_cloud_proto::api::{
    AccountCard, AccountKeys, AccountSetup, AccountState, ChangeEmail, ChangeEmailFinish, CreateNotebook, Deleting, EmailStart, EmailVerify, EnvelopePut, MemberKeys, OpaqueFinish, OpaqueReply, OpaqueScope,
    OpaqueStart, PasskeyAdded, PasskeyInfo, PasskeyList, PasskeyLoginFinish, PasskeyOptions, PasskeyRegisterFinish, PasskeySession, PutAccountSlots, PutDeviceList, PutRoster, RecoveryProof, SessionInfo, Slot,
};
use folio_cloud_proto::crypto::{KeyError, X25519Pair, hex, unhex};
use folio_cloud_proto::opaque::{self, ExportKey};
use folio_cloud_proto::prf::{self, PrfOutput};
use folio_cloud_proto::recovery::RecoveryKey;
use folio_cloud_proto::renew::{self, Lines};
use folio_cloud_proto::roster::{self, NotebookKey, OwnerPin, Recipient, Roster};
use folio_cloud_proto::wire::{self, Reject, Role};
use folio_cloud_proto::Uuid;
use folio_secrets::SecretStore;
use folio_store::{Store, StoreOptions, fs};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::device::{Device, SecretKeyStore};
use crate::engine::{Engine, EngineConfig, KV_NOTEBOOK, KV_OWN_PASSWORD, NotebookAccess, NotebookSync, blocking};
#[cfg(not(target_arch = "wasm32"))]
use folio_cloud_proto::api::DesktopPurpose;
#[cfg(not(target_arch = "wasm32"))]
use crate::passkey::page::{self, Browser};
use crate::passkey::{self, PasskeyAnswer, PasskeyProvider, PasskeyRequest};
use crate::removals::Shared;
use crate::ring::{Keys, Ring, open_keys};
use crate::rt;
use crate::team::{Lead, TeamRole};
use crate::secrets;
use crate::transport::{Rejected, Transport, WsTransport, http_status, rejected_locked};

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
    /// `left`: tries before the password locks for a while (`Some(0)`: it is locked now).
    WrongPassword { left: Option<u32> },
    WrongRecoveryKey,
    /// Too many tries: wait this long.
    Locked { retry_after_ms: u64 },
    /// `create_account` for an address that has an account (sign in instead), or `sign_in` for one
    /// that has none yet (create it).
    AccountExists,
    NoAccount,
    /// The notebook has its own password: give it (or its recovery key).
    NeedsNotebookPassword,
    /// The notebook got a password of its own, or lost it, on another device: attach it again.
    OpensAnotherWay,
    /// The account's space is full.
    NoSpace { used: u64, quota: u64 },
    /// Something answered at that address, but not a Folio Cloud server this version can talk to.
    NotFolioCloud,
    /// It has not the fingerprint of the address, or it has no certificate anybody vouches for and the address
    /// brings no fingerprint.
    Unproven,
    /// The server speaks a newer protocol: this Folio has to be updated.
    AppTooOld,
    /// The server speaks an older one: whoever keeps it has to update it.
    ServerTooOld,
    /// This change needs [`Account::confirm_password`] first (it lasts ten minutes).
    ConfirmPassword,
    /// [`Account::transfer_ownership`]: that member's account is not in use or has no room.
    CannotTakeNotebook,
    /// The invitation was used, withdrawn or is over, or it is for another address.
    InvitationGone,
    /// That is not the link of an invitation to a notebook of this server, or what it brings does not check.
    BadInvitation,
    /// The address has no account and this server lets no new ones in.
    CannotInvite,
    /// The account is in the notebook already.
    AlreadyMember,
    /// Closed or timed out, or there was no passkey to use.
    PasskeyCancelled,
    /// This device already has a passkey of the account.
    PasskeyAlreadyThere,
    /// The server did not accept it (removed from the account, for one).
    PasskeyRefused,
    /// It took too long: start again.
    PasskeyExpired,
    /// The system's dialog failed (the log says how): the page may work.
    PasskeyFailed,
    /// The account has as many passkeys as it may.
    TooManyPasskeys,
    /// This server has no passkeys (no public address set).
    PasskeysOff,
    BrowserFailed,
    /// Not twelve letters and digits of the code's alphabet: no try used.
    BadLinkCode,
    WrongLinkCode,
    /// The address someone wants to move to has an account.
    AddressTaken,
    /// Somebody else publishes a page at that address.
    PageTaken,
    /// The administrator took that page out: it cannot be changed.
    PageWithdrawn,
    /// There is no page at that link any more, or the link is not whole.
    PageGone,
    /// Who published it does not let it be copied.
    PageNotCopied,
    /// The account owns notebooks others use: they need another owner before it is deleted.
    SharesNotebooks,
    /// Nobody else administrates the team: somebody has to before this account leaves it, stops or is deleted.
    LastAdmin,
    /// The account's plan pays for no team.
    NoTeamPlan,
    /// The account's plan pays for a team already.
    HasTeam,
    /// Nobody else can edit with what the team pays, or with the licence of the server.
    NoSeats,
    /// A company's server without a good licence: it does nothing until it has one.
    NoLicense,
    TeamHasNotebooks,
    /// The account's owner is deleting it: [`SignedIn::keep`], or it goes then.
    Deleting { at_ms: i64 },
    /// Too many wrong codes: start again.
    LinkExhausted,
    LinkExpired,
    /// Cancelled on one of the two devices.
    LinkCancelled,
    /// Another device is already showing its code.
    LinkTaken,
    /// Someone altered the messages between the two devices.
    LinkTampered,
}

impl std::fmt::Display for AccountError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            AccountError::WrongCode => "wrong code",
            AccountError::CodeGone => "no valid code: ask for a new one",
            AccountError::WrongPassword { .. } => "wrong password",
            AccountError::WrongRecoveryKey => "wrong recovery key",
            AccountError::Locked { .. } => "too many tries: wait and try again",
            AccountError::AccountExists => "this address has an account already",
            AccountError::NoAccount => "this address has no account yet",
            AccountError::NeedsNotebookPassword => "this notebook has its own password",
            AccountError::OpensAnotherWay => "the notebook's password was put or taken away on another device",
            AccountError::NoSpace { .. } => "the account's space is full",
            AccountError::Unproven => "the server cannot prove who it is",
            AccountError::NotFolioCloud => "that is not a Folio Cloud server",
            AccountError::AppTooOld => "this version is too old for the server",
            AccountError::ServerTooOld => "the server is too old for this version",
            AccountError::ConfirmPassword => "confirm the encryption password first",
            AccountError::CannotTakeNotebook => "that account cannot take the notebook",
            AccountError::InvitationGone => "the invitation is over",
            AccountError::BadInvitation => "that is not a valid invitation",
            AccountError::CannotInvite => "that address cannot be invited",
            AccountError::AlreadyMember => "already in the notebook",
            AccountError::AddressTaken => "that address has an account already",
            AccountError::PageTaken => "somebody publishes a page at that address",
            AccountError::PageWithdrawn => "the page was taken out by the administrator",
            AccountError::PageGone => "there is no page at that link",
            AccountError::PageNotCopied => "the page may not be copied",
            AccountError::SharesNotebooks => "the account owns notebooks others use",
            AccountError::LastAdmin => "nobody else administrates the team",
            AccountError::NoTeamPlan => "the account's plan has no teams",
            AccountError::NoSeats => "nobody else can edit with what is paid for",
            AccountError::NoLicense => "the server has no licence",
            AccountError::HasTeam => "the account's plan pays for a team already",
            AccountError::TeamHasNotebooks => "the team still has notebooks",
            AccountError::Deleting { .. } => "the account is being deleted",
            AccountError::PasskeyCancelled => "no passkey was used",
            AccountError::PasskeyAlreadyThere => "this device already has a passkey of the account",
            AccountError::PasskeyRefused => "the passkey was not accepted",
            AccountError::PasskeyExpired => "the passkey request expired",
            AccountError::PasskeyFailed => "the system's passkey dialog failed",
            AccountError::TooManyPasskeys => "too many passkeys, or that one is registered already",
            AccountError::PasskeysOff => "this server has no passkeys",
            AccountError::BrowserFailed => "the browser could not be opened",
            AccountError::BadLinkCode => "that is not a code",
            AccountError::WrongLinkCode => "wrong code",
            AccountError::LinkExhausted => "too many wrong codes",
            AccountError::LinkExpired => "the request expired",
            AccountError::LinkCancelled => "the request was cancelled",
            AccountError::LinkTaken => "another device is helping already",
            AccountError::LinkTampered => "the messages between the devices were altered",
        })
    }
}

impl std::error::Error for AccountError {}

impl AccountError {
    /// The server speaks this other major version of the protocol.
    pub(crate) fn version(server: u8) -> AccountError {
        if server > wire::PROTO_MAJOR { AccountError::AppTooOld } else { AccountError::ServerTooOld }
    }
}

/// A refusal of a passkey route.
pub(crate) fn passkey_error(e: anyhow::Error) -> anyhow::Error {
    if let Some(ms) = rejected_locked(&e) {
        return AccountError::Locked { retry_after_ms: ms }.into();
    }
    if must_confirm(&e) {
        return AccountError::ConfirmPassword.into();
    }
    if matches!(e.downcast_ref(), Some(Rejected(Reject::Suspended))) {
        return e;
    }
    match http_status(&e) {
        Some(401) => AccountError::PasskeyRefused.into(),
        Some(403) => AccountError::ConfirmPassword.into(),
        Some(409) => AccountError::TooManyPasskeys.into(),
        Some(410) => AccountError::PasskeyExpired.into(),
        Some(501) => AccountError::PasskeysOff.into(),
        _ => e,
    }
}

/// The refusal of whatever an account being deleted asks for.
pub(crate) fn deleting(e: anyhow::Error) -> anyhow::Error {
    match e.downcast_ref() {
        Some(Rejected(Reject::Deleting { at_ms })) => AccountError::Deleting { at_ms: *at_ms }.into(),
        _ => e,
    }
}

/// The refusal of a change that needs the password proven first.
pub(crate) fn needs_password(e: anyhow::Error) -> anyhow::Error {
    if must_confirm(&e) { AccountError::ConfirmPassword.into() } else { e }
}

fn must_confirm(e: &anyhow::Error) -> bool {
    matches!(e.downcast_ref(), Some(Rejected(Reject::ConfirmPassword)))
}

fn no_space(e: anyhow::Error) -> anyhow::Error {
    match e.downcast_ref::<Rejected>() {
        Some(Rejected(Reject::QuotaExceeded { quota, used })) => AccountError::NoSpace { used: *used, quota: *quota }.into(),
        _ => e,
    }
}

/// What the device remembers (nothing readable without the keychain): `<data dir>/cloud/account.json`.
/// Format 1 had no `sealed_identity`: it takes one connection to become 2.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Saved {
    format: u32,
    base: String,
    email: String,
    account: Uuid,
    device: Uuid,
    identity_x25519: String,
    identity_ed25519: String,
    /// The identity's private keys sealed with the account key.
    #[serde(default)]
    sealed_identity: Option<String>,
    /// Those from before, the same way ([`renew::seal_former`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sealed_former: Option<String>,
}

impl Saved {
    fn put_keys(&mut self, k: &Keys) {
        self.identity_x25519 = hex(&k.identity.x25519.public());
        self.identity_ed25519 = hex(&k.identity.ed25519.public());
        self.sealed_identity = Some(hex(&k.identity.seal(&k.ak, self.account)));
        self.sealed_former = (!k.former.is_empty()).then(|| hex(&renew::seal_former(&k.ak, self.account, &k.former)));
    }

    fn identity(&self) -> Result<IdentityPublic> {
        let key = |h: &str| unhex(h).and_then(|b| <[u8; 32]>::try_from(b).ok()).context("the saved identity is malformed");
        Ok(IdentityPublic { x25519: key(&self.identity_x25519)?, ed25519: key(&self.identity_ed25519)? })
    }

    /// The keys, if `ak` opens them.
    fn keys(&self, ak: &AccountKey, public: &IdentityPublic) -> Result<Option<Keys>> {
        let Some(sealed) = &self.sealed_identity else { return Ok(None) };
        let sealed = unhex(sealed).context("the saved identity is malformed")?;
        let Ok(identity) = Identity::open(ak, self.account, &sealed, public) else { return Ok(None) };
        let former = match &self.sealed_former {
            None => Vec::new(),
            Some(f) => match renew::open_former(ak, self.account, &unhex(f).context("the saved keys are malformed")?) {
                Ok(f) => f,
                Err(_) => return Ok(None),
            },
        };
        Ok(Some(Keys::new(ak.clone(), identity, former)))
    }
}

/// Keep the account's new keys.
pub(crate) fn save_keys(place: &Place, account: Uuid, k: &Keys) -> Result<()> {
    let mut s = read_saved(&place.data_dir)?.filter(|s| s.account == account).context("not signed in")?;
    place.put(&secrets::account_key(account), k.ak.bytes())?;
    s.put_keys(k);
    write_saved(&place.data_dir, &s)
}

fn saved_path(data_dir: &Path) -> PathBuf {
    data_dir.join("cloud").join("account.json")
}

/// Written aside first: a file cut short would sign the device out.
fn write_saved(data_dir: &Path, s: &Saved) -> Result<()> {
    let p = saved_path(data_dir);
    fs::create_dir_all(p.parent().expect("a folder"))?;
    let tmp = p.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(s)?).and_then(|()| fs::rename(&tmp, &p)).with_context(|| format!("writing {}", p.display()))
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
        Ok(Arc::new(Device::load_or_create(self.device_store())?))
    }

    fn device_store(&self) -> Box<SecretKeyStore> {
        Box::new(SecretKeyStore::in_data_dir(&self.data_dir, self.secrets.clone()))
    }

    /// Another device in place of `old`: on the server that one is of the account that was here before.
    pub(crate) fn new_device(&self, old: &Device) -> Result<Arc<Device>> {
        let d = Device::create(self.device_store())?;
        for k in [secrets::device_key(old.id()), secrets::session_key(old.id())] {
            let _ = self.secrets.delete(&k);
        }
        Ok(Arc::new(d))
    }

    pub(crate) fn put(&self, key: &str, v: &[u8]) -> Result<()> {
        self.secrets.put(key, v).map_err(|e| anyhow!("keychain: {e}"))
    }

    pub(crate) fn get(&self, key: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        self.secrets.get(key).map_err(|e| anyhow!("keychain: {e}"))
    }
}

/// A signed-in account on this device.
#[derive(Clone)]
pub struct Account {
    pub base: String,
    pub email: String,
    pub account: Uuid,
    pub session: String,
    pub device: Arc<Device>,
    pub(crate) ring: Arc<Ring>,
    pub(crate) place: Place,
    pub(crate) t: WsTransport,
    pub(crate) shared: Arc<Shared>,
}

impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Account").field("account", &self.account).field("device", &self.device.id()).finish_non_exhaustive()
    }
}

pub(crate) fn normalize(email: &str) -> String {
    email.trim().to_lowercase()
}

/// Ask the server to mail a sign-in code to `email`.
pub async fn request_code(base: &str, email: &str) -> Result<()> {
    WsTransport::new(base, "").cbor("POST", "/auth/email/start", Some(&EmailStart { email: normalize(email) }), false).await
}

/// Check the code: the session and the device it is for ([`Place::new_device`] if another account was here).
async fn verify_code(base: &str, email: &str, code: &str, place: &Place, label: &str) -> Result<(SessionInfo, Arc<Device>)> {
    let t = WsTransport::new(base, "");
    let mut device = place.device()?;
    let mut again = true;
    loop {
        let req = EmailVerify { email: normalize(email), code: code.to_string(), device: device.id(), label: label.to_string(), device_key: device.public_key() };
        match t.cbor("POST", "/auth/email/verify", Some(&req), false).await {
            Ok(info) => return Ok((info, device)),
            Err(e) => match http_status(&e) {
                Some(409) if std::mem::take(&mut again) => device = place.new_device(&device)?,
                Some(401) => return Err(AccountError::WrongCode.into()),
                Some(410) => return Err(AccountError::CodeGone.into()),
                _ => return Err(e),
            },
        }
    }
}

/// The slot a password opens, sealed in each of the ways a server may take, the best one first.
pub(crate) type SlotsOf<'a> = &'a (dyn Fn(&ExportKey) -> Result<Vec<Vec<u8>>> + Send + Sync);

/// The slot of the account key: one that can be renewed ([`renew`]) and, for a server from before those, a plain one.
pub(crate) fn slots_of(ak: &AccountKey, new: impl Fn(&AccountKey) -> Result<Vec<u8>, KeyError>, plain: impl Fn(&[u8; 32]) -> Vec<u8>) -> Result<Vec<Vec<u8>>> {
    Ok(vec![new(ak).map_err(|e| anyhow!("sealing the account key: {e}"))?, plain(ak.bytes())])
}

fn opaque_slots(ek: &ExportKey, owner: &str, ak: &AccountKey) -> Result<Vec<Vec<u8>>> {
    slots_of(ak, |ak| renew::seal_opaque(ek, owner, ak), |k| acct::seal_opaque_slot(ek, Purpose::AccountKey, owner, k))
}

/// The first of `ways` the server takes.
async fn first_taken<W, F: Future<Output = Result<()>>>(ways: Vec<W>, put: impl Fn(W) -> F) -> Result<()> {
    let n = ways.len();
    for (i, w) in ways.into_iter().enumerate() {
        match put(w).await {
            Err(e) if http_status(&e) == Some(400) && i + 1 < n => {}
            r => return r,
        }
    }
    bail!("nothing to put")
}

/// Put one of the slots of the account key.
pub(crate) async fn put_slot(t: &WsTransport, kind: SlotKind, ways: Vec<Vec<u8>>, recovery_proof: Option<[u8; 32]>) -> Result<()> {
    let put = |wrapped| {
        let req = PutAccountSlots { slots: vec![Slot { kind: kind.clone(), wrapped }], recovery_proof };
        async move { t.cbor::<_, ()>("PUT", "/account/slots", Some(&req), true).await }
    };
    first_taken(ways, put).await
}

/// The slot that was just opened is one that cannot be renewed, and this server knows better: put another in its place.
/// It needs what proves it, so it is done whenever that is at hand; if it fails, the next time.
async fn better_slot(t: &WsTransport, keys: &AccountKeys, kind: SlotKind, sealed: Result<Vec<u8>, KeyError>, recovery_proof: Option<[u8; 32]>) {
    if !keys.renews || slot(&keys.slots, kind.clone()).is_none_or(renew::renews) {
        return;
    }
    let done = async { put_slot(t, kind, vec![sealed.map_err(|e| anyhow!("{e}"))?], recovery_proof).await };
    if let Err(e) = done.await {
        folio_log::warn("sync: a slot stays as it was", &[("error", folio_log::err(&e))]);
    }
}

/// Register a password. `replaces`: over an existing one, what its slot keeps: both change at once.
pub(crate) async fn opaque_register(t: &WsTransport, scope: OpaqueScope, owner: &str, password: &[u8], replaces: Option<SlotsOf<'_>>) -> Result<ExportKey> {
    let (req, st) = opaque::client_register_start(password).map_err(|e| anyhow!("{e}"))?;
    let r: OpaqueReply = t.cbor("POST", "/opaque/register/start", Some(&OpaqueStart { scope, message: req }), true).await?;
    let (upload, ek) = st.finish(password, owner, &r.message).map_err(|e| anyhow!("{e}"))?;
    let ways = match replaces {
        None => vec![None],
        Some(f) => f(&ek)?.into_iter().map(|wrapped| Some(Slot { kind: SlotKind::Opaque, wrapped })).collect(),
    };
    let put = |slot| {
        let req = OpaqueFinish { scope, login: None, message: upload.clone(), slot };
        async move { t.cbor::<_, ()>("POST", "/opaque/register/finish", Some(&req), true).await }
    };
    first_taken(ways, put).await?;
    Ok(ek)
}

async fn opaque_login(t: &WsTransport, scope: OpaqueScope, owner: &str, password: &[u8]) -> Result<ExportKey> {
    let (req, st) = opaque::client_login_start(password).map_err(|e| anyhow!("{e}"))?;
    let r: OpaqueReply = t.cbor("POST", "/opaque/login/start", Some(&OpaqueStart { scope, message: req }), true).await.map_err(|e| match rejected_locked(&e) {
        Some(ms) => AccountError::Locked { retry_after_ms: ms }.into(),
        None => e,
    })?;
    let wrong = AccountError::WrongPassword { left: r.tries_left };
    let (fin, ek) = st.finish(password, owner, &r.message).map_err(|_| wrong.clone())?;
    t.cbor::<_, ()>("POST", "/opaque/login/finish", Some(&OpaqueFinish { scope, login: r.login, message: fin, slot: None }), true).await.map_err(|e| match http_status(&e) {
        Some(401) => wrong.into(),
        _ => e,
    })?;
    Ok(ek)
}

/// Prove the account's recovery key to the server.
async fn prove_recovery(t: &WsTransport, proof: &[u8; 32]) -> Result<()> {
    t.cbor::<_, ()>("POST", "/account/recover", Some(&RecoveryProof { proof: *proof }), true).await.map_err(|e| match (rejected_locked(&e), http_status(&e)) {
        (Some(ms), _) => AccountError::Locked { retry_after_ms: ms }.into(),
        (_, Some(401)) => AccountError::WrongRecoveryKey.into(),
        _ => e,
    })
}

fn slot<'a>(slots: &'a [Slot], kind: SlotKind) -> Option<&'a [u8]> {
    slots.iter().find(|s| s.kind == kind).map(|s| s.wrapped.as_slice())
}

/// Create the account of `email` on its first device: the code just mailed, the encryption password
/// (required) and, if `with_recovery`, a recovery key to show once (the caller shows it; skipping
/// it means a forgotten password loses the account's data).
pub async fn create_account(base: &str, email: &str, code: &str, password: &[u8], with_recovery: bool, place: &Place, label: &str) -> Result<(Account, Option<RecoveryKey>)> {
    let (info, device) = verify_code(base, email, code, place, label).await?;
    if info.state != AccountState::New {
        bail!(AccountError::AccountExists);
    }
    let rk = with_recovery.then(RecoveryKey::generate);
    let a = create_with(base, email, info, device, password, rk.as_ref(), place).await?;
    Ok((a, rk))
}

/// Sign this device in to an existing account: the code just mailed, then the encryption password or
/// the recovery key. The device adds itself to the account's signed device list.
pub async fn sign_in(base: &str, email: &str, code: &str, unlock: Unlock<'_>, place: &Place, label: &str) -> Result<Account> {
    let (info, device) = verify_code(base, email, code, place, label).await?;
    if info.state != AccountState::Ready {
        bail!(AccountError::NoAccount);
    }
    sign_in_with(base, email, info, device, unlock, place).await
}

/// What the code just mailed led to.
#[derive(Debug)]
pub enum CodeChecked {
    /// No account yet: [`NewAccount::create`].
    New(NewAccount),
    /// There is one: [`SignedIn::unlock`] or [`SignedIn::start_link`].
    Ready(SignedIn),
}

/// An address checked with its code, waiting for its password.
pub struct NewAccount {
    base: String,
    pub email: String,
    info: SessionInfo,
    device: Arc<Device>,
    place: Place,
}

impl std::fmt::Debug for NewAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewAccount").field("account", &self.info.account).finish_non_exhaustive()
    }
}

/// Check the code just mailed to `email`, whether it has an account or not.
pub async fn check_code(base: &str, email: &str, code: &str, place: &Place, label: &str) -> Result<CodeChecked> {
    let (info, device) = verify_code(base, email, code, place, label).await?;
    Ok(match info.state {
        AccountState::New => CodeChecked::New(NewAccount { base: base.to_string(), email: normalize(email), info, device, place: place.clone() }),
        AccountState::Ready => CodeChecked::Ready(SignedIn::new(base, email, info, device, place)?),
    })
}

impl NewAccount {
    /// Make the account. `recovery`: a key already shown to the person ([`RecoveryKey::generate`]), or none.
    pub async fn create(&self, password: &[u8], recovery: Option<&RecoveryKey>) -> Result<Account> {
        create_with(&self.base, &self.email, self.info.clone(), self.device.clone(), password, recovery, &self.place).await
    }
}

/// Forget the account of this data folder: its session, its key and which one it was. Notebooks stay.
pub fn forget(place: &Place) -> Result<()> {
    let Some(s) = read_saved(&place.data_dir)? else { return Ok(()) };
    let _ = place.secrets.delete(&secrets::session_key(s.device));
    let _ = place.secrets.delete(&secrets::account_key(s.account));
    fs::remove_file(saved_path(&place.data_dir)).context("forgetting the account")
}

/// The account this data folder is signed in to: server and address (no network, no keys).
pub fn saved_account(data_dir: &Path) -> Result<Option<(String, String)>> {
    Ok(read_saved(data_dir)?.map(|s| (s.base, s.email)))
}

/// A session on this device whose account key is not open yet.
#[derive(Clone)]
pub struct SignedIn {
    base: String,
    pub email: String,
    pub(crate) info: SessionInfo,
    pub(crate) device: Arc<Device>,
    place: Place,
    pub(crate) t: WsTransport,
}

impl std::fmt::Debug for SignedIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignedIn").field("account", &self.info.account).finish_non_exhaustive()
    }
}

/// How far a passkey got.
#[derive(Debug)]
pub enum SignIn {
    Open(Account),
    /// The passkey signed in but does not open the keys: [`SignedIn::unlock`] or [`SignedIn::start_link`].
    Locked(SignedIn),
    /// The account's owner is deleting it: [`Leaving::keep`], or it goes.
    Deleting(Leaving),
}

/// A passkey of an account being deleted.
pub struct Leaving {
    /// When it goes.
    pub at_ms: i64,
    signed: SignedIn,
    credential: CredId,
    prf: PrfOutput,
}

impl std::fmt::Debug for Leaving {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Leaving").field("at_ms", &self.at_ms).finish_non_exhaustive()
    }
}

impl Leaving {
    pub fn email(&self) -> &str {
        &self.signed.email
    }

    /// Let it go: give the session up.
    pub async fn sign_out(self) {
        self.signed.sign_out().await;
    }

    pub async fn keep(self) -> Result<SignIn> {
        self.signed.keep().await?;
        open_with_passkey(self.signed, self.credential, self.prf).await
    }
}

impl SignedIn {
    fn new(base: &str, email: &str, info: SessionInfo, device: Arc<Device>, place: &Place) -> Result<SignedIn> {
        if info.state != AccountState::Ready {
            bail!(AccountError::NoAccount);
        }
        let t = WsTransport::new(base, &info.session);
        Ok(SignedIn { base: base.to_string(), email: normalize(email), info, device, place: place.clone(), t })
    }

    /// Open the account with the password or the recovery key. It can be tried again.
    pub async fn unlock(&self, unlock: Unlock<'_>) -> Result<Account> {
        sign_in_with(&self.base, &self.email, self.info.clone(), self.device.clone(), unlock, &self.place).await
    }

    /// Open the account with its key at hand.
    pub(crate) async fn open(&self, ak: AccountKey) -> Result<Account> {
        Account::open(&self.base, &self.email, self.info.account, self.info.session.clone(), self.device.clone(), ak, &self.place, self.t.clone()).await
    }

    /// Keep the account after all ([`AccountError::Deleting`]): this session must have proved itself, as the
    /// failed [`SignedIn::unlock`] did.
    pub async fn keep(&self) -> Result<()> {
        self.t.cbor::<(), ()>("POST", "/account/keep", None, true).await
    }

    /// Give the session up.
    pub async fn sign_out(self) {
        let _ = self.t.cbor::<(), ()>("POST", "/auth/logout", None, true).await;
    }
}

/// Sign in with the code just mailed, without opening the keys yet (to ask another device for them).
pub async fn sign_in_code(base: &str, email: &str, code: &str, place: &Place, label: &str) -> Result<SignedIn> {
    let (info, device) = verify_code(base, email, code, place, label).await?;
    SignedIn::new(base, email, info, device, place)
}

/// Run one ceremony on a blocking thread (the dialog waits for the person).
#[cfg(not(target_arch = "wasm32"))]
async fn ask(p: &Arc<dyn PasskeyProvider>, req: PasskeyRequest, create: bool) -> Result<PasskeyAnswer> {
    let p = p.clone();
    let r = rt::spawn_blocking(move || if create { p.create(&req) } else { p.get(&req) }).await.context("passkey task")?;
    r.map_err(|e| AccountError::from(e).into())
}

#[cfg(target_arch = "wasm32")]
async fn ask(_: &Arc<dyn PasskeyProvider>, req: PasskeyRequest, create: bool) -> Result<PasskeyAnswer> {
    passkey::web::answer(req, create).await.map_err(|e| AccountError::from(e).into())
}

/// Sign in with a passkey in the system's dialog ([`passkey::native`]). `window`: the window it belongs to.
pub async fn sign_in_with_passkey(base: &str, provider: &Arc<dyn PasskeyProvider>, window: isize, place: &Place, label: &str) -> Result<SignIn> {
    let mut device = place.device()?;
    let t = WsTransport::new(base, "");
    let o: PasskeyOptions = t.cbor::<(), _>("POST", "/auth/passkey/login/start", None, false).await.map_err(passkey_error)?;
    let a = ask(provider, passkey::request(base, &o, window)?, false).await?;
    let mut req = PasskeyLoginFinish { challenge: o.challenge, credential: a.credential, device: device.id(), label: label.to_string(), device_key: device.public_key() };
    let mut r = t.cbor("POST", "/auth/passkey/login/finish", Some(&req), false).await;
    if r.as_ref().is_err_and(|e| http_status(e) == Some(409)) {
        device = place.new_device(&device)?;
        (req.device, req.device_key) = (device.id(), device.public_key());
        r = t.cbor("POST", "/auth/passkey/login/finish", Some(&req), false).await;
    }
    let s: PasskeySession = r.map_err(passkey_error)?;
    after_passkey(base, s, a.prf, device, place).await
}

#[cfg(target_arch = "wasm32")]
pub use crate::passkey::page::sign_in_in_browser;

#[cfg(not(target_arch = "wasm32"))]
/// Sign in with a passkey in the server's page.
pub async fn sign_in_in_browser(base: &str, browser: &Browser<'_>, place: &Place, label: &str) -> Result<SignIn> {
    let mut device = place.device()?;
    let r = page::run(&WsTransport::new(base, ""), base, DesktopPurpose::Login, browser, &mut device, Some(place), label).await?;
    after_passkey(base, r.session.context("the server gave no session")?, r.prf, device, place).await
}

async fn after_passkey(base: &str, s: PasskeySession, prf: Option<PrfOutput>, device: Arc<Device>, place: &Place) -> Result<SignIn> {
    let signed = SignedIn::new(base, &s.email, s.session, device, place)?;
    match prf {
        Some(prf) => open_with_passkey(signed, s.credential, prf).await,
        None => Ok(SignIn::Locked(signed)),
    }
}

async fn open_with_passkey(signed: SignedIn, credential: CredId, prf: PrfOutput) -> Result<SignIn> {
    let keys: AccountKeys = match signed.t.cbor::<(), _>("GET", "/account/keys", None, true).await.map_err(deleting) {
        Ok(k) => k,
        Err(e) => match e.downcast_ref() {
            Some(AccountError::Deleting { at_ms }) => return Ok(SignIn::Deleting(Leaving { at_ms: *at_ms, signed, credential, prf })),
            _ => return Err(e),
        },
    };
    let owner = opaque::owner_account(signed.info.account);
    let opened = slot(&keys.slots, SlotKind::Prf(credential.clone())).and_then(|w| renew::open_prf(&prf, &credential, &owner, w).ok());
    let Some(ak) = opened else {
        folio_log::info("sync: signed in with a passkey that does not open the keys", &[]);
        return Ok(SignIn::Locked(signed));
    };
    better_slot(&signed.t, &keys, SlotKind::Prf(credential.clone()), renew::seal_prf(&prf, &credential, &owner, &ak), None).await;
    let a = signed.open(ak).await?;
    folio_log::info("sync: device signed in with a passkey", &[("account", folio_log::text(a.account.to_string())), ("device", folio_log::text(a.device.id().to_string()))]);
    Ok(SignIn::Open(a))
}

/// One code, then whichever applies: sign in with `password` if the address has an account, else
/// create it (development wiring and tests). `true` when it was created.
pub async fn sign_in_or_create(base: &str, email: &str, code: &str, password: &[u8], place: &Place, label: &str) -> Result<(Account, bool)> {
    let (info, device) = verify_code(base, email, code, place, label).await?;
    match info.state {
        AccountState::Ready => Ok((sign_in_with(base, email, info, device, Unlock::Password(password), place).await?, false)),
        AccountState::New => Ok((create_with(base, email, info, device, password, None, place).await?, true)),
    }
}

async fn create_with(base: &str, email: &str, info: SessionInfo, device: Arc<Device>, password: &[u8], recovery: Option<&RecoveryKey>, place: &Place) -> Result<Account> {
    let t = WsTransport::new(base, &info.session);
    let owner = opaque::owner_account(info.account);
    // Refused: the account got its keys meanwhile (another device, or an answer that was lost).
    let exists = |e: anyhow::Error| match (e.downcast_ref(), http_status(&e)) {
        (Some(Rejected(Reject::Unproven | Reject::ConfirmPassword)), _) | (_, Some(409)) => AccountError::AccountExists.into(),
        _ => e,
    };
    let ek = opaque_register(&t, OpaqueScope::Account, &owner, password, None).await.map_err(exists)?;
    let ak = AccountKey::generate();
    let identity = Identity::generate();
    let mut ways: Vec<Vec<Slot>> = opaque_slots(&ek, &owner, &ak)?.into_iter().map(|wrapped| vec![Slot { kind: SlotKind::Opaque, wrapped }]).collect();
    if let Some(rk) = recovery {
        let slots = slots_of(&ak, |ak| renew::seal_recovery(rk, &owner, ak), |k| acct::seal_recovery_slot(rk, Purpose::AccountKey, &owner, k))?;
        for (w, wrapped) in ways.iter_mut().zip(slots) {
            w.push(Slot { kind: SlotKind::Recovery, wrapped });
        }
    }
    let list = DeviceList { account: info.account, version: 1, devices: vec![acct::ListedDevice { id: device.id(), ed25519: device.public_key(), added_ms: folio_log::now_ms(), x25519: Some(device.pair().public()) }], removed: Vec::new() };
    let put = |slots| {
        let setup = AccountSetup {
            identity: identity.public(),
            sealed_identity: identity.seal(&ak, info.account),
            slots,
            device_list: list.sign(&identity.ed25519),
            recovery_proof: recovery.map(|rk| *rk.proof(info.account)),
        };
        let t = &t;
        async move { t.cbor::<_, ()>("PUT", "/account/setup", Some(&setup), true).await }
    };
    first_taken(ways, put).await.map_err(|e| if http_status(&e) == Some(409) { AccountError::AccountExists.into() } else { e.context("putting the account keys") })?;
    let a = Account { base: base.trim_end_matches('/').to_string(), email: normalize(email), account: info.account, session: info.session, device, ring: Ring::new(Keys::new(ak, identity, Vec::new())), place: place.clone(), t, shared: Arc::default() };
    a.save()?;
    folio_log::info("sync: account created", &[("account", folio_log::text(a.account.to_string())), ("recovery_key", recovery.is_some().into())]);
    Ok(a)
}

async fn sign_in_with(base: &str, email: &str, info: SessionInfo, device: Arc<Device>, unlock: Unlock<'_>, place: &Place) -> Result<Account> {
    let t = WsTransport::new(base, &info.session);
    let owner = opaque::owner_account(info.account);
    let mut recovered = None;
    let ak = match unlock {
        Unlock::Password(pw) => {
            let ek = opaque_login(&t, OpaqueScope::Account, &owner, pw).await?;
            let keys: AccountKeys = t.cbor::<(), _>("GET", "/account/keys", None, true).await.map_err(deleting)?;
            let s = slot(&keys.slots, SlotKind::Opaque).context("the account has no password slot")?;
            let ak = renew::open_opaque(&ek, &owner, s).map_err(|_| AccountError::WrongPassword { left: None })?;
            better_slot(&t, &keys, SlotKind::Opaque, renew::seal_opaque(&ek, &owner, &ak), None).await;
            ak
        }
        Unlock::Recovery(rk) => {
            // Proved first: before that the server gives nothing of the account.
            let proof = rk.proof(info.account);
            prove_recovery(&t, &proof).await?;
            let keys: AccountKeys = t.cbor::<(), _>("GET", "/account/keys", None, true).await.map_err(deleting)?;
            let s = slot(&keys.slots, SlotKind::Recovery).ok_or(AccountError::WrongRecoveryKey)?;
            let ak = renew::open_recovery(rk, &owner, s).map_err(|_| AccountError::WrongRecoveryKey)?;
            better_slot(&t, &keys, SlotKind::Recovery, renew::seal_recovery(rk, &owner, &ak), Some(*proof)).await;
            recovered = Some(proof);
            ak
        }
    };
    let a = Account::open(base, email, info.account, info.session, device, ak, place, t).await?;
    *a.shared.recovery.lock().unwrap_or_else(|e| e.into_inner()) = recovered;
    folio_log::info("sync: device signed in", &[("account", folio_log::text(a.account.to_string())), ("device", folio_log::text(a.device.id().to_string()))]);
    Ok(a)
}

impl Account {
    #[allow(clippy::too_many_arguments)]
    async fn open(base: &str, email: &str, account: Uuid, session: String, device: Arc<Device>, ak: AccountKey, place: &Place, t: WsTransport) -> Result<Account> {
        let keys: AccountKeys = t.cbor::<(), _>("GET", "/account/keys", None, true).await.map_err(deleting)?;
        if keys.account != account {
            bail!("the server answered for another account");
        }
        // A device that knew this account before must see the same identity, or one that comes from it.
        let known = read_saved(&place.data_dir)?.filter(|s| s.account == account).map(|s| s.identity()).transpose()?;
        let ring = Ring::new(open_keys(&keys, ak, &device, known)?);
        let a = Account { base: base.trim_end_matches('/').to_string(), email: normalize(email), account, session, device, ring, place: place.clone(), t, shared: Arc::default() };
        a.keeper().add_to(&keys.device_list).await?;
        a.save()?;
        Ok(a)
    }

    fn save(&self) -> Result<()> {
        let keys = self.keys();
        self.place.put(&secrets::account_key(self.account), keys.ak.bytes())?;
        self.place.put(&secrets::session_key(self.device.id()), self.session.as_bytes())?;
        let mut s = Saved {
            format: 2,
            base: self.base.clone(),
            email: self.email.clone(),
            account: self.account,
            device: self.device.id(),
            identity_x25519: String::new(),
            identity_ed25519: String::new(),
            sealed_identity: None,
            sealed_former: None,
        };
        s.put_keys(&keys);
        write_saved(&self.place.data_dir, &s)
    }

    pub(crate) fn keeper(&self) -> Keeper {
        Keeper { t: self.t.clone(), account: self.account, device: self.device.clone(), ring: self.ring.clone(), place: self.place.clone() }
    }

    /// The account this data folder signed in to before, if its session and keys are still good
    /// (`None`: sign in again).
    pub async fn resume(place: &Place, base: &str) -> Result<Option<Account>> {
        let Some(s) = read_saved(&place.data_dir)? else { return Ok(None) };
        if s.base != base.trim_end_matches('/') {
            return Ok(None);
        }
        let device = place.device()?;
        let Some((ak, session)) = kept_secrets(place, &s, &device)? else { return Ok(None) };
        let t = WsTransport::new(base, &session);
        if !t.session_valid().await? {
            return Ok(None);
        }
        Ok(Some(Account::open(base, &s.email, s.account, session, device, ak, place, t).await?))
    }

    /// The account this data folder signed in to, opened with what this device keeps: works with no
    /// connection (the engine then says it is offline, or [`crate::SyncEvent::SessionEnded`]).
    /// `None`: not signed in. A folder last used by an older version needs the connection once.
    pub async fn resume_local(place: &Place) -> Result<Option<Account>> {
        let Some(s) = read_saved(&place.data_dir)? else { return Ok(None) };
        let device = place.device()?;
        let Some((ak, session)) = kept_secrets(place, &s, &device)? else { return Ok(None) };
        let t = WsTransport::new(&s.base, &session);
        // (Cut short between the keychain and the file, the two are not of the same keys.)
        let public = s.identity()?;
        let Some(keys) = s.keys(&ak, &public)? else {
            return match Account::open(&s.base, &s.email, s.account, session, device, ak, place, t).await {
                Ok(a) => Ok(Some(a)),
                Err(e) if http_status(&e) == Some(401) => Ok(None),
                Err(e) => Err(e),
            };
        };
        Ok(Some(Account { base: s.base, email: s.email, account: s.account, session, device, ring: Ring::new(keys), place: place.clone(), t, shared: Arc::default() }))
    }

    /// Forget this device's session (here and on the server) and its account key.
    pub async fn sign_out(self) -> Result<()> {
        Arc::new(self).sign_out_shared().await
    }

    /// This is somebody else's computer: the session is to end by itself soon after nobody uses it. A server that knows
    /// nothing of this leaves it as any other.
    pub async fn brief(&self) -> Result<()> {
        match self.t.cbor::<(), ()>("POST", "/auth/brief", None, true).await {
            Err(e) if http_status(&e) != Some(404) => Err(e),
            _ => Ok(()),
        }
    }

    /// [`Account::sign_out`] for an account others still hold (they can do nothing more with it).
    pub async fn sign_out_shared(self: Arc<Self>) -> Result<()> {
        let _ = self.t.cbor::<(), ()>("POST", "/auth/logout", None, true).await;
        forget(&self.place)
    }

    pub fn transport(&self) -> WsTransport {
        self.t.clone()
    }

    pub fn identity_public(&self) -> IdentityPublic {
        self.keys().identity.public()
    }

    pub fn engine_config(&self) -> EngineConfig {
        EngineConfig { keeper: Some(Arc::new(self.keeper())), own: Some(self.ring.clone()), owners: self.shared.owners.clone(), ..EngineConfig::new(self.account, &self.session) }
    }

    /// Start the sync engine for this account (on the current tokio runtime), and finish the removal of a
    /// device that was cut short.
    pub fn start_engine(&self, cfg: EngineConfig) -> Engine {
        self.finish_later();
        Engine::start(self.transport(), self.device.clone(), cfg)
    }

    /// Register a new encryption password, and its slot, over the old one. The server allows it for ten minutes
    /// after proving the old one, signing in with the recovery key or a passkey, or being approved from another
    /// device ([`AccountError::ConfirmPassword`] later). Holding the account key is not enough: a stolen
    /// computer does.
    pub async fn reset_password(&self, password: &[u8]) -> Result<()> {
        let owner = opaque::owner_account(self.account);
        self.up_to_date().await?;
        let slots = |ek: &ExportKey| opaque_slots(ek, &owner, &self.keys().ak);
        let put = || async { opaque_register(&self.t, OpaqueScope::Account, &owner, password, Some(&slots)).await.map_err(needs_password) };
        let recovery = self.shared.recovery.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match (put().await, recovery) {
            // Someone who came in with the recovery key and took longer than that to choose.
            (Err(e), Some(proof)) if e.downcast_ref() == Some(&AccountError::ConfirmPassword) => {
                prove_recovery(&self.t, &proof).await?;
                put().await?;
            }
            (r, _) => drop(r?),
        }
        *self.shared.recovery.lock().unwrap_or_else(|e| e.into_inner()) = None;
        folio_log::info("sync: encryption password replaced", &[("account", folio_log::text(self.account.to_string()))]);
        Ok(())
    }

    // -------------------------------------------------------------- the account itself

    /// Move the account to `email`, first step: the code goes there. It needs the password proven
    /// ([`Account::confirm_password`]).
    pub async fn change_email_start(&self, email: &str) -> Result<()> {
        self.t.cbor::<_, ()>("POST", "/account/email/start", Some(&ChangeEmail { email: normalize(email) }), true).await.map_err(|e| match (rejected_locked(&e), http_status(&e)) {
            (Some(ms), _) => AccountError::Locked { retry_after_ms: ms }.into(),
            (_, Some(409)) => AccountError::AddressTaken.into(),
            _ => needs_password(e),
        })
    }

    /// Second step. The account as this device remembers it now has that address; [`Account::email`] is the one of when it was opened.
    pub async fn change_email_finish(&self, email: &str, code: &str) -> Result<()> {
        let req = ChangeEmailFinish { email: normalize(email), code: code.to_string() };
        self.t.cbor::<_, ()>("POST", "/account/email/finish", Some(&req), true).await.map_err(|e| match http_status(&e) {
            Some(401) => AccountError::WrongCode.into(),
            Some(409) => AccountError::AddressTaken.into(),
            Some(410) => AccountError::CodeGone.into(),
            _ => e,
        })?;
        self.remember_email(&req.email)
    }

    /// Keep the account's address of now (another device may have changed it).
    pub fn remember_email(&self, email: &str) -> Result<()> {
        let Some(mut s) = read_saved(&self.place.data_dir)?.filter(|s| s.account == self.account && s.email != email) else { return Ok(()) };
        s.email = email.to_string();
        write_saved(&self.place.data_dir, &s)
    }

    /// What the server knows of the account (JSON, to be saved as it is).
    pub async fn export(&self) -> Result<Vec<u8>> {
        let (s, b) = self.t.call("GET", "/account/export", None, true).await?;
        WsTransport::check(s, &b)?;
        Ok(b)
    }

    /// The notebooks this account owns and others use: they need another owner before [`Account::delete`].
    pub async fn shared_notebooks(&self) -> Result<Vec<Uuid>> {
        let v: serde_json::Value = serde_json::from_slice(&self.export().await?)?;
        let shared = |n: &&serde_json::Value| n["owner"] == true && n["other_members"].as_i64().is_some_and(|c| c > 0);
        let of = v["notebooks"].as_array().context("the export has no notebooks")?;
        Ok(of.iter().filter(shared).filter_map(|n| n["id"].as_str()?.parse().ok()).collect())
    }

    /// Delete the account; when it goes for good. Every device is signed out, this one too ([`forget`] it
    /// next). It needs the password proven ([`Account::confirm_password`]).
    pub async fn delete(&self) -> Result<i64> {
        let d: Deleting = match self.t.cbor::<(), _>("POST", "/account/delete", None, true).await {
            Ok(d) => d,
            Err(e) if http_status(&e) == Some(409) => {
                let admins = |t: &crate::Team| t.people.iter().filter(|p| p.role == TeamRole::Admin).count();
                let last = self.teams().await?.iter().any(|t| t.role == TeamRole::Admin && t.people.len() > 1 && admins(t) == 1);
                return Err(if last { AccountError::LastAdmin } else { AccountError::SharesNotebooks }.into());
            }
            Err(e) => return Err(needs_password(e)),
        };
        folio_log::info("sync: the account will be deleted", &[("account", folio_log::text(self.account.to_string()))]);
        Ok(d.at_ms)
    }

    // -------------------------------------------------------------- passkeys

    /// Prove the encryption password to the server: adding or removing a passkey, removing a device, a new
    /// recovery key and deleting a notebook need it ([`AccountError::ConfirmPassword`]).
    pub async fn confirm_password(&self, password: &[u8]) -> Result<()> {
        let owner = opaque::owner_account(self.account);
        let ek = opaque_login(&self.t, OpaqueScope::Account, &owner, password).await?;
        // At hand now: the account's key cannot change while the password opens a slot from before those that are renewed.
        match self.keeper().catch_up().await {
            Ok(keys) => better_slot(&self.t, &keys, SlotKind::Opaque, renew::seal_opaque(&ek, &owner, &self.keys().ak), None).await,
            Err(e) => folio_log::warn("sync: the password's slot was not looked at", &[("error", folio_log::err(&e))]),
        }
        Ok(())
    }

    pub async fn passkeys(&self) -> Result<Vec<PasskeyInfo>> {
        Ok(self.t.cbor::<(), PasskeyList>("GET", "/account/passkeys", None, true).await?.passkeys)
    }

    /// Make a passkey in the system's dialog; `label` names it in the list. Returns it and whether it also
    /// opens the keys. The dialog may show twice: many passkeys give their PRF output only when used.
    pub async fn add_passkey(&self, provider: &Arc<dyn PasskeyProvider>, window: isize, label: &str) -> Result<(CredId, bool)> {
        let o: PasskeyOptions = self.t.cbor::<(), _>("POST", "/auth/passkey/register/start", None, true).await.map_err(passkey_error)?;
        let req = passkey::request(&self.base, &o, window)?;
        let a = ask(provider, req.clone(), true).await?;
        let done = PasskeyRegisterFinish { challenge: o.challenge, credential: a.credential, label: label.to_string() };
        let added: PasskeyAdded = self.t.cbor("POST", "/auth/passkey/register/finish", Some(&done), true).await.map_err(passkey_error)?;
        let prf = match a.prf {
            None if a.prf_enabled => match ask(provider, passkey::follow_up(&req, &a.id)?, false).await {
                Ok(u) if u.id == a.id => u.prf,
                Ok(_) => None,
                Err(e) => {
                    folio_log::info("sync: the new passkey was not used a second time; it will not open the keys", &[("error", folio_log::err(&e))]);
                    None
                }
            },
            p => p,
        };
        let opens = self.keep_prf(&added.credential, prf).await;
        Ok((added.credential, opens))
    }

    #[cfg(not(target_arch = "wasm32"))]
    /// [`Account::add_passkey`] in the server's page.
    pub async fn add_passkey_in_browser(&self, browser: &Browser<'_>, label: &str) -> Result<(CredId, bool)> {
        let r = page::run(&self.t, &self.base, DesktopPurpose::Register { label: label.to_string() }, browser, &mut self.device.clone(), None, "").await?;
        let opens = self.keep_prf(&r.credential, r.prf).await;
        Ok((r.credential, opens))
    }

    /// Put the slot a new passkey opens. The passkey is registered already: without the slot it still
    /// signs in, so a failure is not an error of the whole.
    async fn keep_prf(&self, cred: &CredId, prf: Option<PrfOutput>) -> bool {
        let Some(prf) = prf else { return false };
        let owner = opaque::owner_account(self.account);
        let put = async {
            self.up_to_date().await?;
            let ways = slots_of(&self.keys().ak, |ak| renew::seal_prf(&prf, cred, &owner, ak), |k| prf::seal_prf_slot(&prf, cred, Purpose::AccountKey, &owner, k))?;
            put_slot(&self.t, SlotKind::Prf(cred.clone()), ways, None).await
        };
        match put.await {
            Ok(()) => true,
            Err(e) => {
                folio_log::warn("sync: could not store the new passkey's slot; it will not open the keys", &[("error", folio_log::err(&e))]);
                false
            }
        }
    }

    /// Take a passkey off the account, with the slot it opened. The person deletes the passkey itself in
    /// the system's settings.
    pub async fn remove_passkey(&self, cred: &CredId) -> Result<()> {
        self.t.cbor::<(), ()>("DELETE", &format!("/account/passkeys/{cred}"), None, true).await.map_err(passkey_error)
    }

    // -------------------------------------------------------------- notebooks

    fn identity_access(&self) -> NotebookAccess {
        let identity = &self.keys().identity;
        let x = X25519Pair::from_secret(identity.x25519.secret()).expect("own identity key");
        NotebookAccess { account: self.account, recipient: Arc::new(x), kind: Recipient::Identity, identity_ed25519: identity.ed25519.public() }
    }

    /// What opens `notebook`'s keys for this account: the identity (no own password), or the member
    /// key, from the keychain, else opened with `unlock` (the notebook's password or its recovery
    /// key) and then kept in the keychain.
    pub async fn access(&self, notebook: Uuid, unlock: Option<Unlock<'_>>) -> Result<NotebookAccess> {
        let (_, r) = Roster::peek(&self.t.roster(notebook).await?.roster).map_err(|e| anyhow!("{e}"))?;
        if !r.own_password {
            self.place.secrets.delete(&secrets::member_key(self.account, notebook))?;
            return Ok(self.identity_access());
        }
        // The one kept here may be of a password the notebook had before it was without one.
        let public = r.member(&self.account).and_then(|m| m.member_key);
        let kept = self.kept_member_key(notebook)?.filter(|k| X25519Pair::from_secret(k).is_ok_and(|p| Some(p.public()) == public));
        let secret: Zeroizing<[u8; 32]> = match kept {
            Some(k) => k,
            None => {
                let owner = opaque::owner_notebook(notebook, self.account);
                let mk: MemberKeys = self.t.member_keys(notebook).await?;
                let opened = match unlock.ok_or(AccountError::NeedsNotebookPassword)? {
                    Unlock::Password(pw) => {
                        let ek = opaque_login(&self.t, OpaqueScope::Notebook(notebook), &owner, pw).await?;
                        let s = slot(&mk.slots, SlotKind::Opaque).context("no password slot for this notebook")?;
                        acct::open_opaque_slot(&ek, Purpose::MemberKey, &owner, s).map_err(|_| AccountError::WrongPassword { left: None })?
                    }
                    Unlock::Recovery(rk) => {
                        let s = slot(&mk.slots, SlotKind::Recovery).ok_or(AccountError::WrongRecoveryKey)?;
                        acct::open_recovery_slot(rk, Purpose::MemberKey, &owner, s).map_err(|_| AccountError::WrongRecoveryKey)?
                    }
                };
                self.place.put(&secrets::member_key(self.account, notebook), &opened[..])?;
                opened
            }
        };
        self.member_access(&secret)
    }

    /// The member key of `notebook` from the keychain.
    pub(crate) fn kept_member_key(&self, notebook: Uuid) -> Result<Option<Zeroizing<[u8; 32]>>> {
        Ok(self.place.get(&secrets::member_key(self.account, notebook))?.filter(|v| v.len() == 32).map(|v| {
            let mut b = Zeroizing::new([0u8; 32]);
            b.copy_from_slice(&v);
            b
        }))
    }

    fn member_access(&self, secret: &[u8; 32]) -> Result<NotebookAccess> {
        let pair = X25519Pair::from_secret(secret).map_err(|e| anyhow!("member key: {e}"))?;
        Ok(NotebookAccess { account: self.account, recipient: Arc::new(pair), kind: Recipient::Member, identity_ed25519: self.keys().identity.ed25519.public() })
    }

    /// Put a local notebook in the cloud (this account as owner) and upload its first snapshot.
    /// `own_password`: the notebook's own password (an OPAQUE registration of its own; a recovery key
    /// for it is made if `with_recovery`). One that was of another account leaves it. Returns the cloud id, whether it was published now
    /// (false: it already was) and the notebook's recovery key to show once.
    pub async fn publish(&self, store: Arc<Mutex<Store>>, own_password: Option<&[u8]>, with_recovery: bool) -> Result<(Uuid, bool, Option<RecoveryKey>)> {
        let me = self.account;
        let already = blocking(&store, move |s| {
            if linked_notebook(s)?.is_some() && is_of_another(s, me)? {
                s.sync_unlink()?;
            }
            linked_notebook(s)
        })
        .await?;
        if let Some(id) = already {
            return Ok((id, false, None));
        }
        self.up_to_date().await?;
        let own = self.keys();
        let id = Uuid::new_v4();
        let nk = NotebookKey::generate();
        let mut slots = Vec::new();
        let mut rk_out = None;
        let (member_key, access) = match own_password {
            None => (None, self.identity_access()),
            Some(pw) => {
                let owner = opaque::owner_notebook(id, self.account);
                let ek = opaque_register(&self.t, OpaqueScope::Notebook(id), &owner, pw, None).await?;
                let mk = roster::member_key_generate();
                slots.push(Slot { kind: SlotKind::Opaque, wrapped: acct::seal_opaque_slot(&ek, Purpose::MemberKey, &owner, mk.secret()) });
                if with_recovery {
                    let rk = RecoveryKey::generate();
                    slots.push(Slot { kind: SlotKind::Recovery, wrapped: acct::seal_recovery_slot(&rk, Purpose::MemberKey, &owner, mk.secret()) });
                    rk_out = Some(rk);
                }
                self.place.put(&secrets::member_key(self.account, id), mk.secret())?;
                let public = mk.public();
                (Some(public), NotebookAccess { account: self.account, recipient: Arc::new(mk), kind: Recipient::Member, identity_ed25519: self.keys().identity.ed25519.public() })
            }
        };
        let r = Roster::new(id, self.account, own.identity.public(), member_key, &nk);
        let envelopes = roster::envelopes_for(&r, &nk, 1).map_err(|e| anyhow!("{e}"))?.into_iter().map(|(account, sealed)| EnvelopePut { account, epoch: 1, sealed }).collect();
        let create = CreateNotebook { notebook: id, roster: r.sign(self.account, &own.identity.ed25519), envelopes, slots };
        let kind = access.kind;
        if let Err(e) = crate::bootstrap::publish(&self.t, &self.device, &self.engine_config(), NotebookSync { notebook: id, access, store: store.clone() }, create).await {
            // Local again, as it was.
            let _ = self.place.secrets.delete(&secrets::member_key(self.account, id));
            if let Err(e) = blocking(&store, |s| Ok(s.sync_unlink()?)).await {
                folio_log::error("sync: a notebook that was not published could not be made local again", &[("error", folio_log::err(&e))]);
            }
            return Err(no_space(e));
        }
        remember_kind(&store, kind).await?;
        Ok((id, true, rk_out))
    }

    /// Build `notebook` at `path` on this device from the server.
    pub async fn join(&self, notebook: Uuid, unlock: Option<Unlock<'_>>, path: &Path, opts: StoreOptions) -> Result<Arc<Mutex<Store>>> {
        self.join_telling(notebook, unlock, path, opts, None).await
    }

    pub(crate) async fn join_telling(&self, notebook: Uuid, unlock: Option<Unlock<'_>>, path: &Path, opts: StoreOptions, got: Option<Arc<dyn Fn(u64) + Send + Sync>>) -> Result<Arc<Mutex<Store>>> {
        let p = path.to_path_buf();
        self.join_in(notebook, unlock, move || Store::create(&p, opts), got).await
    }

    /// [`Account::join`] in the empty notebook `make` creates (in a browser it has to be an encrypted one). `got`: told
    /// the bytes received since the last call.
    pub async fn join_in(&self, notebook: Uuid, unlock: Option<Unlock<'_>>, make: impl FnOnce() -> Result<Store> + Send + 'static, got: Option<Arc<dyn Fn(u64) + Send + Sync>>) -> Result<Arc<Mutex<Store>>> {
        let access = self.access(notebook, unlock).await?;
        let kind = access.kind;
        // Who invited this account is the owner it expects; otherwise, whoever the server says the first time.
        // One of a team this account is in, that team.
        let name = secrets::invited_by(self.account, notebook);
        let pin = self.place.get(&name)?;
        let expected = match &pin {
            Some(p) => Some(p.to_vec()),
            None => self.team_pin_of(notebook).await?.map(|p| serde_json::to_vec(&p)).transpose()?,
        };
        let make = move || {
            let mut s = make()?;
            if let Some(p) = expected {
                s.kv_set(crate::engine::KV_OWNER, &p)?;
            }
            Ok(s)
        };
        let store = crate::bootstrap::join(&self.t, &self.device, &self.engine_config(), notebook, access, make, got).await?;
        if pin.is_some() {
            self.place.secrets.delete(&name)?;
        }
        remember_kind(&store, kind).await?;
        Ok(store)
    }

    /// What opens `notebook` with what this device keeps, if that is enough: no connection.
    pub(crate) async fn kept_access(&self, notebook: Uuid, store: &Arc<Mutex<Store>>) -> Result<Option<NotebookAccess>> {
        let own = blocking(store, |s| s.kv_get(KV_OWN_PASSWORD)).await?;
        match own.as_deref() {
            Some(b"0") => Ok(Some(self.identity_access())),
            Some(b"1") => self.kept_member_key(notebook)?.map(|k| self.member_access(&k)).transpose(),
            _ => Ok(None),
        }
    }

    /// Keep a published or joined notebook in sync with `engine`. Returns its cloud id. It needs the
    /// connection only for a notebook with its own password whose key this device does not keep.
    pub async fn attach(&self, engine: &Engine, store: Arc<Mutex<Store>>, unlock: Option<Unlock<'_>>) -> Result<Uuid> {
        self.attach_as(engine, engine.ticket(), store, unlock).await
    }

    /// [`Account::attach`] with the ticket of whoever opened the store ([`Engine::attach_as`]).
    pub async fn attach_as(&self, engine: &Engine, ticket: crate::engine::Ticket, store: Arc<Mutex<Store>>, unlock: Option<Unlock<'_>>) -> Result<Uuid> {
        self.attach_boxed(engine, ticket, store, unlock, None).await
    }

    /// [`Account::attach_as`], first emptying the mailbox left in the notebook's folder when it was locked
    /// ([`crate::mailbox`]).
    pub async fn attach_boxed(&self, engine: &Engine, ticket: crate::engine::Ticket, store: Arc<Mutex<Store>>, unlock: Option<Unlock<'_>>, notebook_dir: Option<&Path>) -> Result<Uuid> {
        let id = cloud_notebook(&store).await?.context("this notebook was never published or joined")?;
        let access = match self.kept_access(id, &store).await? {
            Some(a) => a,
            None => {
                let a = self.access(id, unlock).await?;
                remember_kind(&store, a.kind).await?;
                a
            }
        };
        let ns = NotebookSync { notebook: id, access, store };
        #[cfg(not(target_arch = "wasm32"))]
        engine.attach_boxed(ticket, ns, notebook_dir).await?;
        #[cfg(target_arch = "wasm32")]
        {
            let _ = notebook_dir; // there is no mailbox in a browser
            engine.attach_as(ticket, ns).await?;
        }
        Ok(id)
    }

    /// The notebook's roster, verified against the owner this device pinned for it (`store`: the
    /// local copy, where the pin is kept; `None`: what the engine saw of it since Folio opened, or trust on first sight).
    pub(crate) async fn checked_roster(&self, notebook: Uuid, store: Option<&Arc<Mutex<Store>>>) -> Result<(Roster, u64)> {
        self.roster_of(notebook, store).await.map(|(r, head, _, _)| (r, head))
    }

    /// [`Account::checked_roster`], with it as signed and the identities its people have had.
    pub(crate) async fn roster_of(&self, notebook: Uuid, store: Option<&Arc<Mutex<Store>>>) -> Result<(Roster, u64, Vec<u8>, Lines)> {
        let b = self.t.roster(notebook).await?;
        let lines = Lines::open(&b.lines).map_err(|e| anyhow!("the identities of the members: {e}"))?;
        self.follow(&lines).await?;
        let pin: Option<OwnerPin> = match store {
            Some(s) => blocking(s, |s| Ok(s.kv_get("local.sync.owner")?.and_then(|v| serde_json::from_slice(&v).ok()))).await?,
            None => self.shared.owners.lock().unwrap().get(&notebook).cloned(),
        };
        let handovers: Vec<Vec<u8>> = b.handovers.iter().map(|h| h.to_vec()).collect();
        let (r, _) = Roster::verify_along(&b.roster, notebook, pin.as_ref(), &handovers, &lines).map_err(|e| anyhow!("{e}"))?;
        Ok((r, b.head, b.roster, lines))
    }

    /// [`Account::checked_roster`] of a notebook this account owns, to change it.
    pub(crate) async fn verified_roster(&self, notebook: Uuid, store: Option<&Arc<Mutex<Store>>>) -> Result<(Roster, u64)> {
        let (r, head, lead) = self.lead_roster(notebook, store, None).await?;
        if !matches!(lead, Lead::Mine(_)) {
            bail!("only the notebook's owner changes its roster");
        }
        Ok((r, head))
    }

    /// Every epoch key this account holds for `notebook` (opened from its envelopes).
    pub(crate) async fn epoch_keys(&self, notebook: Uuid, r: &Roster) -> Result<Vec<(u32, NotebookKey)>> {
        let access = self.access(notebook, None).await?;
        let mk = self.t.member_keys(notebook).await?;
        let mut out = Vec::new();
        for e in &mk.envelopes {
            let check = r.epoch_info(e.epoch).context("envelope of an unknown epoch")?.key_check;
            out.push((e.epoch, access.open(Some(&*self.keys()), notebook, e, &check).map_err(|e| anyhow!("{e}"))?));
        }
        Ok(out)
    }

    /// Add the account of `email` to a notebook this account owns (no own password: members of
    /// own-password notebooks need their own member key, C7), with `role` from the current epoch
    /// on. It gets the key of every epoch this account holds, so it reads the history too.
    pub async fn add_member(&self, notebook: Uuid, store: Option<&Arc<Mutex<Store>>>, email: &str, role: Role) -> Result<Uuid> {
        if role == Role::Owner {
            bail!("use transfer_ownership");
        }
        let card: AccountCard = self.t.cbor::<(), _>("GET", &format!("/accounts/lookup?email={}", url_escape(&normalize(email))), None, true).await?;
        let (r, _, lead) = self.lead_roster(notebook, store, None).await?;
        if r.own_password {
            bail!("the members of a notebook with its own password come in by invitation");
        }
        let mut next = r.next();
        next.set_role(card.account, card.identity, None, Some(role));
        let keys = self.lead_keys(&lead, notebook, &r).await?;
        let mut envelopes = Vec::new();
        for (e, nk) in &keys {
            let sealed = roster::seal_envelope(nk, notebook, *e, card.account, Recipient::Identity, &card.identity.x25519).map_err(|e| anyhow!("{e}"))?;
            envelopes.push(EnvelopePut { account: card.account, epoch: *e, sealed });
        }
        let req = PutRoster { roster: next.sign(r.owner, &lead.identity(&r.owner)?.ed25519), envelopes };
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
        self.new_epoch(notebook, store, None, removed).await
    }

    /// Of a notebook this account leads. Everybody goes on in it with the identity they have now.
    pub(crate) async fn new_epoch(&self, notebook: Uuid, store: Option<&Arc<Mutex<Store>>>, held: Option<&Arc<crate::team::Held>>, removed: &[Uuid]) -> Result<u32> {
        for attempt in 0..5 {
            let (r, head, lead, lines) = self.lead_roster_as_is(notebook, store, held).await?;
            let nk = NotebookKey::generate();
            let mut next = r.next();
            next.adopt(&lines);
            if removed.contains(&r.owner) {
                bail!("the owner cannot be removed");
            }
            next.rotate(&nk, head + 1, removed);
            let epoch = next.epoch();
            let envelopes = roster::envelopes_for(&next, &nk, epoch).map_err(|e| anyhow!("{e}"))?.into_iter().map(|(account, sealed)| EnvelopePut { account, epoch, sealed }).collect();
            match self.t.put_roster(notebook, PutRoster { roster: next.sign(r.owner, &lead.identity(&r.owner)?.ed25519), envelopes }).await {
                Ok(()) => {
                    folio_log::info("sync: key epoch started", &[("notebook", folio_log::text(notebook.to_string())), ("epoch", (epoch as i64).into()), ("removed", removed.len().into())]);
                    return Ok(epoch);
                }
                Err(e) if http_status(&e) == Some(409) && attempt < 4 => {
                    folio_log::debug("sync: roster moved on while rotating; retrying", &[("attempt", (attempt as i64).into())]);
                    rt::sleep(std::time::Duration::from_millis(50 << attempt)).await;
                }
                Err(e) => return Err(e),
            }
        }
        unreachable!("the loop returns")
    }

    /// Make the member `to` the notebook's owner; this account stays as an editor. Only `to` can undo it. Needs
    /// [`Account::confirm_password`] first, and `to` needs room for the notebook
    /// ([`AccountError::CannotTakeNotebook`]).
    pub async fn transfer_ownership(&self, notebook: Uuid, store: Option<&Arc<Mutex<Store>>>, to: Uuid) -> Result<()> {
        if to == self.account {
            bail!("already the owner");
        }
        for attempt in 0..5 {
            let (r, _) = self.verified_roster(notebook, store).await?;
            let new = r.member(&to).filter(|m| m.role_now(&r).is_some()).context("not a member of the notebook")?.identity;
            let mut next = r.next();
            next.owner = to;
            next.set_role(to, new, None, Some(Role::Owner));
            let own = self.keys();
            next.set_role(self.account, own.identity.public(), None, Some(Role::Editor));
            match self.t.put_roster(notebook, PutRoster { roster: next.sign(self.account, &own.identity.ed25519), envelopes: Vec::new() }).await {
                Ok(()) => {
                    folio_log::info("sync: notebook handed over", &[("notebook", folio_log::text(notebook.to_string())), ("to", folio_log::text(to.to_string()))]);
                    return Ok(());
                }
                Err(e) if http_status(&e) == Some(409) && attempt < 4 => rt::sleep(std::time::Duration::from_millis(50 << attempt)).await,
                Err(e) if http_status(&e) == Some(422) => return Err(AccountError::CannotTakeNotebook.into()),
                Err(e) => return Err(needs_password(e)),
            }
        }
        unreachable!("the loop returns")
    }

    /// Remove a member: a new epoch without it.
    pub async fn remove_member(&self, notebook: Uuid, store: Option<&Arc<Mutex<Store>>>, member: Uuid) -> Result<u32> {
        self.rotate_epoch(notebook, store, &[member]).await
    }
}

/// Whether the notebook has its own password, for opening it with no connection.
pub(crate) async fn remember_kind(store: &Arc<Mutex<Store>>, kind: Recipient) -> Result<()> {
    let v: &[u8] = if kind == Recipient::Member { b"1" } else { b"0" };
    blocking(store, move |s| s.kv_set(KV_OWN_PASSWORD, v)).await
}

/// The account key and the session this device keeps for `s`.
fn kept_secrets(place: &Place, s: &Saved, device: &Device) -> Result<Option<(AccountKey, String)>> {
    if device.id() != s.device {
        return Ok(None);
    }
    let (Some(ak), Some(session)) = (place.get(&secrets::account_key(s.account))?, place.get(&secrets::session_key(s.device))?) else { return Ok(None) };
    let ak: Zeroizing<[u8; 32]> = Zeroizing::new(ak.as_slice().try_into().context("stored account key is malformed")?);
    let session = String::from_utf8(session.to_vec()).context("stored session is malformed")?;
    Ok(Some((AccountKey::from_bytes(&ak), session)))
}

/// Keeps this device in the account's signed list.
pub(crate) struct Keeper {
    pub(crate) t: WsTransport,
    pub(crate) account: Uuid,
    pub(crate) device: Arc<Device>,
    pub(crate) ring: Arc<Ring>,
    pub(crate) place: Place,
}

impl std::fmt::Debug for Keeper {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keeper").field("account", &self.account).finish_non_exhaustive()
    }
}

impl Keeper {
    /// The list the server has now, verified.
    pub(crate) async fn list(&self) -> Result<DeviceList> {
        self.verify(&self.catch_up().await?.device_list)
    }

    pub(crate) fn verify(&self, signed: &[u8]) -> Result<DeviceList> {
        DeviceList::verify(signed, self.account, &self.ring.keys().identity.ed25519.public()).map_err(|e| anyhow!("the account's device list: {e}"))
    }

    pub(crate) async fn put(&self, list: &DeviceList) -> Result<()> {
        self.t.cbor("PUT", "/account/devices", Some(&PutDeviceList { signed: list.sign(&self.ring.keys().identity.ed25519) }), true).await
    }

    /// Add this device if it is not in `signed` (or has other keys there).
    async fn add_to(&self, signed: &[u8]) -> Result<()> {
        let mut list = self.verify(signed)?;
        for attempt in 0..5 {
            let x = self.device.pair().public();
            if list.device(&self.device.id()).is_some_and(|d| d.ed25519 == self.device.public_key() && d.x25519 == Some(x)) {
                return Ok(());
            }
            match self.put(&list.with_device(self.device.id(), self.device.public_key(), Some(x), folio_log::now_ms())).await {
                Ok(()) => return Ok(()),
                // Another device changed the list meanwhile.
                Err(e) if http_status(&e) == Some(409) && attempt < 4 => list = self.list().await?,
                Err(e) => return Err(e.context("adding this device to the account")),
            }
        }
        unreachable!("the loop returns")
    }

    pub(crate) async fn ensure_listed(&self) -> Result<()> {
        self.add_to(&self.catch_up().await?.device_list).await
    }
}

fn read_saved(data_dir: &Path) -> Result<Option<Saved>> {
    match fs::read(saved_path(data_dir)) {
        Ok(b) => Ok(serde_json::from_slice::<Saved>(&b).ok().filter(|s| (1..=2).contains(&s.format) && unhex(&s.identity_ed25519).is_some())),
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

/// The notebook at hand was put in the cloud with an account that is not `me`, which may be of another server too: for
/// `me` it is not synced. What is remembered of the other stays, for when that account comes back.
pub fn is_of_another(store: &Store, me: Uuid) -> Result<bool> {
    let member = store.kv_get(folio_store::KV_SYNC_MEMBER)?.and_then(|v| String::from_utf8(v).ok()).and_then(|v| v.parse::<Uuid>().ok());
    Ok(member.is_some_and(|m| m != me))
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
