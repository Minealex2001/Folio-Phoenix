//! The account's keys (docs/PLAN_FOLIO_CLOUD.md 6.2; formats in docs/FOLIO_CLOUD_CRIPTO.md):
//!
//! - the **account key** AK: 32 random bytes made on the first device, never sent in clear;
//! - **slots**: a 32-byte secret (the AK, or a member key's private half, `roster.rs`) wrapped with
//!   a key from an OPAQUE export key, a recovery key or a passkey's PRF (`prf.rs`). The AD names the slot, its kind and its
//!   owner, so a slot moved to another account, notebook or kind does not open;
//! - the account **identity**: an X25519 pair (HPKE: notebook keys are sealed to it) and an Ed25519
//!   pair (signs the device list and, for an owner, the notebook rosters). The private halves are
//!   sealed with a key derived from the AK and kept on the server; the public halves are public;
//! - the **device list**: the devices of the account and their Ed25519 keys, versioned and signed by
//!   the identity. The server stores it and cannot add a device to it.

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::crypto::{self, Ed25519Pair, KeyError, X25519Pair};
use crate::opaque::ExportKey;
use crate::recovery::RecoveryKey;

const AK_SALT: &[u8] = b"folio-cloud/account-key/v1";
const IDENTITY_AD: &[u8] = b"folio-cloud/identity/v1\0";
const SLOT_AD: &[u8] = b"folio-cloud/slot/v1\0";
const OPAQUE_WRAP_SALT: &[u8] = b"folio-cloud/opaque-wrap/v1";
const DEVICE_LIST_CTX: &[u8] = b"folio-cloud/device-list/v1\0";
/// Largest signed device list accepted.
pub const MAX_DEVICE_LIST: usize = 64 * 1024;
/// Most devices in a list, and most removed ones it remembers.
pub const MAX_DEVICES: usize = 256;

/// The account key. Wiped on drop. It may carry the ones before it (`renew.rs`): what is opened with it is tried with
/// them too, and what is sealed never is.
#[derive(Clone)]
pub struct AccountKey(Zeroizing<[u8; 32]>, Vec<Zeroizing<[u8; 32]>>);

impl AccountKey {
    pub fn generate() -> AccountKey {
        AccountKey(crypto::random::<32>(), Vec::new())
    }

    pub fn from_bytes(b: &[u8; 32]) -> AccountKey {
        AccountKey(Zeroizing::new(*b), Vec::new())
    }

    /// With the ones before it, the newest first.
    pub fn with_former<'a>(self, former: impl IntoIterator<Item = &'a AccountKey>) -> AccountKey {
        AccountKey(self.0, former.into_iter().map(|k| k.0.clone()).collect())
    }

    /// The first thing one of the keys opens, the newest first.
    pub(crate) fn try_each<T>(&self, mut open: impl FnMut(&AccountKey) -> Result<T, KeyError>) -> Result<T, KeyError> {
        let e = match open(self) {
            Ok(t) => return Ok(t),
            Err(e) => e,
        };
        self.former().find_map(|k| open(&k).ok()).ok_or(e)
    }

    /// The keys before it, the newest first.
    pub(crate) fn former(&self) -> impl Iterator<Item = AccountKey> + '_ {
        self.1.iter().map(|k| AccountKey(k.clone(), Vec::new()))
    }

    /// The first key the account had.
    pub(crate) fn first(&self) -> AccountKey {
        AccountKey(self.1.last().unwrap_or(&self.0).clone(), Vec::new())
    }

    /// Wraps the public half of a slot's pair (`renew.rs`).
    pub(crate) fn slots_key(&self) -> Zeroizing<[u8; 32]> {
        crypto::hkdf32(&self.0[..], AK_SALT, &[b"slots"])
    }

    /// Seals the keys before this one (`renew.rs`).
    pub(crate) fn former_key(&self, account: Uuid) -> Zeroizing<[u8; 32]> {
        crypto::hkdf32(&self.0[..], AK_SALT, &[b"former-keys", account.as_bytes()])
    }

    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Seals the account's names for its notebooks (`names.rs`).
    pub(crate) fn names_key(&self, account: Uuid) -> Zeroizing<[u8; 32]> {
        crypto::hkdf32(&self.0[..], AK_SALT, &[b"notebook-names", account.as_bytes()])
    }

    /// Seals the secrets of the invitations the account has made (`invite.rs`).
    pub(crate) fn invites_key(&self) -> Zeroizing<[u8; 32]> {
        crypto::hkdf32(&self.0[..], AK_SALT, &[b"invites"])
    }

    /// Seals what a notebook keeps of this person only, Quill's conversations and memory (`folio-store`'s `crdt/own.rs`).
    pub fn own_key(&self, account: Uuid, notebook: Uuid) -> Zeroizing<[u8; 32]> {
        crypto::hkdf32(&self.0[..], AK_SALT, &[b"notebook-own", account.as_bytes(), notebook.as_bytes()])
    }

    /// [`AccountKey::own_key`] of the keys before this one, the newest first.
    pub fn former_own_keys(&self, account: Uuid, notebook: Uuid) -> Vec<Zeroizing<[u8; 32]>> {
        self.former().map(|k| k.own_key(account, notebook)).collect()
    }

    /// Seals the account's backups (`backup.rs`).
    pub(crate) fn backup_key(&self, account: Uuid, backup: Uuid) -> Zeroizing<[u8; 32]> {
        crypto::hkdf32(&self.0[..], AK_SALT, &[b"notebook-backup", account.as_bytes(), backup.as_bytes()])
    }

    /// Seals what the account keeps of a page it published (`page.rs`).
    pub(crate) fn page_key(&self, account: Uuid, page: Uuid) -> Zeroizing<[u8; 32]> {
        crypto::hkdf32(&self.0[..], AK_SALT, &[b"published-page", account.as_bytes(), page.as_bytes()])
    }

    /// Seals the settings the account's devices share (`settings.rs`).
    pub(crate) fn settings_key(&self, account: Uuid) -> Zeroizing<[u8; 32]> {
        crypto::hkdf32(&self.0[..], AK_SALT, &[b"account-settings", account.as_bytes()])
    }

    fn identity_key(&self, account: Uuid) -> Zeroizing<[u8; 32]> {
        crypto::hkdf32(&self.0[..], AK_SALT, &[b"identity", account.as_bytes()])
    }
}

impl std::fmt::Debug for AccountKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AccountKey(..)")
    }
}

/// What a slot keeps: the account key or a member key's private half.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    AccountKey,
    MemberKey,
}

impl Purpose {
    pub(crate) fn label(self) -> &'static [u8] {
        match self {
            Purpose::AccountKey => b"account-key",
            Purpose::MemberKey => b"member-key",
        }
    }
}

/// Longest passkey credential id accepted, in bytes (WebAuthn L3 5.4.7: at most 1023).
pub const MAX_CREDENTIAL_ID: usize = 1023;

/// A passkey's credential id as unpadded base64url, the form browsers use for `credential.id`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CredId(String);

impl CredId {
    pub fn from_bytes(b: &[u8]) -> Option<CredId> {
        (!b.is_empty() && b.len() <= MAX_CREDENTIAL_ID).then(|| CredId(crypto::b64url(b)))
    }

    /// Only the canonical text (so one credential has one slot name).
    pub fn parse(s: &str) -> Option<CredId> {
        if s.len() > MAX_CREDENTIAL_ID * 4 / 3 + 1 {
            return None;
        }
        CredId::from_bytes(&crypto::unb64url(s)?).filter(|c| c.0 == s)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn bytes(&self) -> Vec<u8> {
        crypto::unb64url(&self.0).expect("checked when made")
    }
}

impl std::fmt::Display for CredId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for CredId {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for CredId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<CredId, D::Error> {
        let s = String::deserialize(d)?;
        CredId::parse(&s).ok_or_else(|| serde::de::Error::custom("bad credential id"))
    }
}

/// How a slot opens. One text form everywhere (wire, database, AD): `opaque`, `recovery` or
/// `prf:<credential id>`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SlotKind {
    Opaque,
    Recovery,
    /// The PRF output of this passkey (account key only; `prf.rs`).
    Prf(CredId),
}

impl SlotKind {
    pub fn text(&self) -> String {
        match self {
            SlotKind::Opaque => "opaque".into(),
            SlotKind::Recovery => "recovery".into(),
            SlotKind::Prf(c) => format!("prf:{c}"),
        }
    }

    pub fn parse(s: &str) -> Option<SlotKind> {
        match s {
            "opaque" => Some(SlotKind::Opaque),
            "recovery" => Some(SlotKind::Recovery),
            _ => CredId::parse(s.strip_prefix("prf:")?).map(SlotKind::Prf),
        }
    }
}

impl Serialize for SlotKind {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.text())
    }
}

impl<'de> Deserialize<'de> for SlotKind {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<SlotKind, D::Error> {
        let s = String::deserialize(d)?;
        SlotKind::parse(&s).ok_or_else(|| serde::de::Error::custom("unknown slot kind"))
    }
}

pub(crate) fn slot_ad(purpose: Purpose, kind: &SlotKind, owner: &str) -> Vec<u8> {
    [SLOT_AD, purpose.label(), b"\0", kind.text().as_bytes(), b"\0", owner.as_bytes()].concat()
}

pub(crate) fn opaque_slot_key(export: &ExportKey, purpose: Purpose, owner: &str) -> Zeroizing<[u8; 32]> {
    crypto::hkdf32(&export[..], OPAQUE_WRAP_SALT, &[purpose.label(), b"\0", owner.as_bytes()])
}

pub(crate) fn recovery_slot_key(rk: &RecoveryKey, purpose: Purpose, owner: &str) -> Zeroizing<[u8; 32]> {
    rk.wrap_key(&[purpose.label(), b"\0", owner.as_bytes()])
}

/// Wrap `secret` in an OPAQUE slot of `owner` (the OPAQUE record's owner string).
pub fn seal_opaque_slot(export: &ExportKey, purpose: Purpose, owner: &str, secret: &[u8; 32]) -> Vec<u8> {
    crypto::wrap(&opaque_slot_key(export, purpose, owner), &slot_ad(purpose, &SlotKind::Opaque, owner), secret)
}

pub fn open_opaque_slot(export: &ExportKey, purpose: Purpose, owner: &str, slot: &[u8]) -> Result<Zeroizing<[u8; 32]>, KeyError> {
    crypto::unwrap32(&opaque_slot_key(export, purpose, owner), &slot_ad(purpose, &SlotKind::Opaque, owner), slot)
}

pub fn seal_recovery_slot(rk: &RecoveryKey, purpose: Purpose, owner: &str, secret: &[u8; 32]) -> Vec<u8> {
    crypto::wrap(&recovery_slot_key(rk, purpose, owner), &slot_ad(purpose, &SlotKind::Recovery, owner), secret)
}

pub fn open_recovery_slot(rk: &RecoveryKey, purpose: Purpose, owner: &str, slot: &[u8]) -> Result<Zeroizing<[u8; 32]>, KeyError> {
    crypto::unwrap32(&recovery_slot_key(rk, purpose, owner), &slot_ad(purpose, &SlotKind::Recovery, owner), slot)
}

/// The public halves of an account identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityPublic {
    #[serde(with = "serde_bytes")]
    pub x25519: [u8; 32],
    #[serde(with = "serde_bytes")]
    pub ed25519: [u8; 32],
}

impl IdentityPublic {
    /// A short fingerprint people can compare (C7 shows it in «Compartir»).
    pub fn fingerprint(&self) -> String {
        use sha2::Digest as _;
        let h = sha2::Sha256::new().chain_update(b"folio-cloud/fingerprint/v1").chain_update(self.x25519).chain_update(self.ed25519).finalize();
        crypto::hex(&h[..8])
    }
}

/// An account identity with its private halves (only on the account's devices, opened with the AK).
pub struct Identity {
    pub x25519: X25519Pair,
    pub ed25519: Ed25519Pair,
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Identity").field("x25519", &self.x25519).field("ed25519", &self.ed25519).finish()
    }
}

impl Identity {
    pub fn generate() -> Identity {
        Identity { x25519: X25519Pair::generate(), ed25519: Ed25519Pair::generate() }
    }

    pub fn public(&self) -> IdentityPublic {
        IdentityPublic { x25519: self.x25519.public(), ed25519: self.ed25519.public() }
    }

    /// `x25519 secret || ed25519 seed`.
    pub(crate) fn secrets(&self) -> Zeroizing<[u8; 64]> {
        let mut plain = Zeroizing::new([0u8; 64]);
        plain[..32].copy_from_slice(self.x25519.secret());
        plain[32..].copy_from_slice(&self.ed25519.seed()[..]);
        plain
    }

    /// From [`Identity::secrets`].
    pub(crate) fn read_secrets(plain: &[u8]) -> Result<Identity, KeyError> {
        if plain.len() != 64 {
            return Err(KeyError::Malformed);
        }
        let x: [u8; 32] = plain[..32].try_into().expect("32 bytes");
        let e: [u8; 32] = plain[32..].try_into().expect("32 bytes");
        Ok(Identity { x25519: X25519Pair::from_secret(&x)?, ed25519: Ed25519Pair::from_seed(&e) })
    }

    /// [`Identity::read_secrets`], if they are the private halves of `expected`.
    pub(crate) fn from_secrets(plain: &[u8], expected: &IdentityPublic) -> Result<Identity, KeyError> {
        let id = Identity::read_secrets(plain)?;
        if id.public() != *expected {
            return Err(KeyError::Signature);
        }
        Ok(id)
    }

    /// The private halves sealed with the AK (`x25519 secret || ed25519 seed`, 64 bytes).
    /// The same one again, for who has to keep it twice.
    pub fn again(&self) -> Identity {
        Identity::from_secrets(&self.secrets()[..], &self.public()).expect("its own secrets")
    }

    pub fn seal(&self, ak: &AccountKey, account: Uuid) -> Vec<u8> {
        let plain = self.secrets();
        crypto::wrap(&ak.identity_key(account), &[IDENTITY_AD, account.as_bytes()].concat(), &plain[..])
    }

    /// Open the sealed identity and check it is the one whose public halves are `expected` (what the
    /// server lists for the account): a server that swapped the public keys is caught here.
    pub fn open(ak: &AccountKey, account: Uuid, sealed: &[u8], expected: &IdentityPublic) -> Result<Identity, KeyError> {
        let plain = crypto::unwrap(&ak.identity_key(account), &[IDENTITY_AD, account.as_bytes()].concat(), sealed, 64)?;
        Identity::from_secrets(&plain, expected)
    }
}

/// One device in the signed list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedDevice {
    pub id: Uuid,
    #[serde(with = "serde_bytes")]
    pub ed25519: [u8; 32],
    pub added_ms: i64,
    /// What a new account key is sealed to for it (`renew.rs`). A device from before does not say.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    pub x25519: Option<[u8; 32]>,
}

/// A device taken out of the account. What it sealed before stays good (other devices may not have read it
/// yet), so its key stays, with the last counter the server had seen from it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemovedDevice {
    pub id: Uuid,
    #[serde(with = "serde_bytes")]
    pub ed25519: [u8; 32],
    pub removed_ms: i64,
    /// Batches with a higher counter are refused.
    pub last_counter: u64,
}

/// The devices of an account, signed by its identity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceList {
    pub account: Uuid,
    /// Grows by one with each change; clients refuse a version older than one they have seen.
    pub version: u64,
    pub devices: Vec<ListedDevice>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<RemovedDevice>,
}

/// A signed document: the CBOR body as signed, and the signature over it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Signed {
    #[serde(with = "serde_bytes")]
    pub body: Vec<u8>,
    pub signer: Uuid,
    #[serde(with = "serde_bytes")]
    pub sig: Vec<u8>,
}

pub(crate) fn to_cbor<T: Serialize>(v: &T) -> Vec<u8> {
    let mut out = Vec::new();
    ciborium::into_writer(v, &mut out).expect("CBOR into a Vec cannot fail");
    out
}

pub(crate) fn from_cbor<T: serde::de::DeserializeOwned>(b: &[u8], max: usize) -> Result<T, KeyError> {
    if b.len() > max {
        return Err(KeyError::Malformed);
    }
    ciborium::from_reader(b).map_err(|_| KeyError::Malformed)
}

impl DeviceList {
    pub fn device(&self, id: &Uuid) -> Option<&ListedDevice> {
        self.devices.iter().find(|d| d.id == *id)
    }

    /// This list plus `device` (or with its key replaced), one version up.
    pub fn with_device(&self, id: Uuid, ed25519: [u8; 32], x25519: Option<[u8; 32]>, now_ms: i64) -> DeviceList {
        let mut l = self.clone();
        l.version += 1;
        l.devices.retain(|d| d.id != id);
        l.removed.retain(|d| d.id != id);
        l.devices.push(ListedDevice { id, ed25519, added_ms: now_ms, x25519 });
        l
    }

    /// This list with `device` removed, one version up. The oldest removals are forgotten past
    /// [`MAX_DEVICES`].
    pub fn without_device(&self, id: &Uuid, last_counter: u64, now_ms: i64) -> DeviceList {
        let mut l = self.clone();
        l.version += 1;
        if let Some(d) = self.device(id) {
            l.devices.retain(|d| d.id != *id);
            l.removed.retain(|d| d.id != *id);
            l.removed.push(RemovedDevice { id: d.id, ed25519: d.ed25519, removed_ms: now_ms, last_counter });
            let over = l.removed.len().saturating_sub(MAX_DEVICES);
            l.removed.drain(..over);
        }
        l
    }

    pub fn sign(&self, identity: &Ed25519Pair) -> Vec<u8> {
        let body = to_cbor(self);
        let sig = identity.sign(DEVICE_LIST_CTX, &body).to_vec();
        to_cbor(&Signed { body, signer: self.account, sig })
    }

    /// Check a signed list against the account's identity key and open it.
    pub fn verify(signed: &[u8], account: Uuid, identity_ed25519: &[u8; 32]) -> Result<DeviceList, KeyError> {
        let s: Signed = from_cbor(signed, MAX_DEVICE_LIST)?;
        if s.signer != account {
            return Err(KeyError::Signature);
        }
        crypto::verify(identity_ed25519, DEVICE_LIST_CTX, &s.body, &s.sig)?;
        let l: DeviceList = from_cbor(&s.body, MAX_DEVICE_LIST)?;
        if l.account != account || l.devices.len() > MAX_DEVICES || l.removed.len() > MAX_DEVICES || l.version == 0 {
            return Err(KeyError::Malformed);
        }
        let mut ids: Vec<Uuid> = l.devices.iter().map(|d| d.id).chain(l.removed.iter().map(|d| d.id)).collect();
        ids.sort();
        ids.dedup();
        if ids.len() != l.devices.len() + l.removed.len() {
            return Err(KeyError::Malformed);
        }
        Ok(l)
    }

    /// The version of a signed list without checking it (the server, to order updates; clients
    /// always [`DeviceList::verify`]).
    pub fn peek_version(signed: &[u8]) -> Result<(Uuid, u64), KeyError> {
        let s: Signed = from_cbor(signed, MAX_DEVICE_LIST)?;
        let l: DeviceList = from_cbor(&s.body, MAX_DEVICE_LIST)?;
        Ok((l.account, l.version))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn slots_open_only_in_their_place() {
        let (a, b) = (Uuid::from_bytes([1; 16]), Uuid::from_bytes([2; 16]));
        let oa = crate::opaque::owner_account(a);
        let ob = crate::opaque::owner_account(b);
        let ek: ExportKey = Zeroizing::new(*crypto::random::<64>());
        let ak = AccountKey::generate();
        let s = seal_opaque_slot(&ek, Purpose::AccountKey, &oa, ak.bytes());
        assert_eq!(*open_opaque_slot(&ek, Purpose::AccountKey, &oa, &s).unwrap(), *ak.bytes());
        assert_eq!(open_opaque_slot(&ek, Purpose::AccountKey, &ob, &s).unwrap_err(), KeyError::Open, "another owner");
        assert_eq!(open_opaque_slot(&ek, Purpose::MemberKey, &oa, &s).unwrap_err(), KeyError::Open, "another purpose");
        let other: ExportKey = Zeroizing::new(*crypto::random::<64>());
        assert_eq!(open_opaque_slot(&other, Purpose::AccountKey, &oa, &s).unwrap_err(), KeyError::Open, "another export key");
        let rk = RecoveryKey::generate();
        let r = seal_recovery_slot(&rk, Purpose::AccountKey, &oa, ak.bytes());
        assert_eq!(*open_recovery_slot(&rk, Purpose::AccountKey, &oa, &r).unwrap(), *ak.bytes());
        assert_eq!(open_recovery_slot(&RecoveryKey::generate(), Purpose::AccountKey, &oa, &r).unwrap_err(), KeyError::Open);
        // A recovery slot is not an OPAQUE slot.
        assert!(open_opaque_slot(&ek, Purpose::AccountKey, &oa, &r).is_err());
    }

    #[test]
    fn slot_kinds_have_one_text() {
        let c = CredId::from_bytes(&[251, 255, 1, 2, 3]).unwrap();
        for k in [SlotKind::Opaque, SlotKind::Recovery, SlotKind::Prf(c.clone())] {
            assert_eq!(SlotKind::parse(&k.text()), Some(k.clone()));
            assert_eq!(crate::wire::decode::<SlotKind>(&crate::wire::encode(&k)).unwrap(), k);
        }
        assert_eq!(c.bytes(), [251, 255, 1, 2, 3]);
        // Padding, the other alphabet, empty, unused bits set, too long.
        for bad in ["prf:", "prf:+/8", "prf:AQ==", "prf:AR", "prf", "x"] {
            assert_eq!(SlotKind::parse(bad), None, "{bad}");
        }
        assert!(CredId::from_bytes(&[1; MAX_CREDENTIAL_ID]).is_some_and(|c| CredId::parse(c.as_str()).is_some()));
        assert!(CredId::from_bytes(&[1; MAX_CREDENTIAL_ID + 1]).is_none());
    }

    #[test]
    fn identity_seal_and_swap_detection() {
        let acc = Uuid::from_bytes([3; 16]);
        let ak = AccountKey::generate();
        let id = Identity::generate();
        let sealed = id.seal(&ak, acc);
        let back = Identity::open(&ak, acc, &sealed, &id.public()).unwrap();
        assert_eq!(back.public(), id.public());
        assert_eq!(Identity::open(&AccountKey::generate(), acc, &sealed, &id.public()).unwrap_err(), KeyError::Open);
        assert_eq!(Identity::open(&ak, Uuid::from_bytes([4; 16]), &sealed, &id.public()).unwrap_err(), KeyError::Open);
        // The server lists other public keys: refused.
        assert_eq!(Identity::open(&ak, acc, &sealed, &Identity::generate().public()).unwrap_err(), KeyError::Signature);
        assert_eq!(id.public().fingerprint().len(), 16);
    }

    #[test]
    fn device_list_signature() {
        let acc = Uuid::from_bytes([3; 16]);
        let id = Identity::generate();
        let l = DeviceList { account: acc, version: 1, devices: vec![], removed: vec![] }.with_device(Uuid::from_bytes([9; 16]), [1; 32], Some([7; 32]), 5);
        assert_eq!(l.version, 2);
        let s = l.sign(&id.ed25519);
        assert_eq!(DeviceList::verify(&s, acc, &id.public().ed25519).unwrap(), l);
        assert_eq!(DeviceList::peek_version(&s).unwrap(), (acc, 2));
        assert_eq!(DeviceList::verify(&s, acc, &Identity::generate().public().ed25519).unwrap_err(), KeyError::Signature);
        assert_eq!(DeviceList::verify(&s, Uuid::from_bytes([4; 16]), &id.public().ed25519).unwrap_err(), KeyError::Signature);
        // A list the server edited (a device added) no longer verifies.
        let mut forged: Signed = from_cbor(&s, MAX_DEVICE_LIST).unwrap();
        forged.body = to_cbor(&l.with_device(Uuid::from_bytes([8; 16]), [2; 32], Some([7; 32]), 6));
        assert_eq!(DeviceList::verify(&to_cbor(&forged), acc, &id.public().ed25519).unwrap_err(), KeyError::Signature);
        assert!(DeviceList::verify(&vec![0u8; MAX_DEVICE_LIST + 1], acc, &id.public().ed25519).is_err());
    }

    #[test]
    fn a_removed_device_is_remembered() {
        let acc = Uuid::from_bytes([3; 16]);
        let (d1, d2) = (Uuid::from_bytes([1; 16]), Uuid::from_bytes([2; 16]));
        let id = Identity::generate();
        let l = DeviceList { account: acc, version: 1, devices: vec![], removed: vec![] }.with_device(d1, [1; 32], Some([7; 32]), 5).with_device(d2, [2; 32], Some([7; 32]), 6);
        let r = l.without_device(&d2, 9, 7);
        assert_eq!((r.version, r.device(&d2)), (4, None));
        assert_eq!(r.removed, vec![RemovedDevice { id: d2, ed25519: [2; 32], removed_ms: 7, last_counter: 9 }]);
        assert_eq!(DeviceList::verify(&r.sign(&id.ed25519), acc, &id.public().ed25519).unwrap(), r);
        // Signed in again: only among the devices.
        let back = r.with_device(d2, [2; 32], Some([7; 32]), 8);
        assert!(back.removed.is_empty() && back.device(&d2).is_some());
        // Both at once is refused.
        let mut both = r.clone();
        both.devices.push(ListedDevice { id: d2, ed25519: [2; 32], added_ms: 0, x25519: None });
        assert_eq!(DeviceList::verify(&both.sign(&id.ed25519), acc, &id.public().ed25519).unwrap_err(), KeyError::Malformed);
        // A full history of removals still fits in a signed list.
        let mut full = l;
        for i in 0..600u32 {
            let d = Uuid::new_v4();
            full = full.with_device(d, [i as u8; 32], Some([7; 32]), i64::MAX).without_device(&d, u64::MAX, i64::MAX);
        }
        while full.devices.len() < MAX_DEVICES {
            full = full.with_device(Uuid::new_v4(), [0; 32], Some([7; 32]), i64::MAX);
        }
        assert_eq!(full.removed.len(), MAX_DEVICES);
        DeviceList::verify(&full.sign(&id.ed25519), acc, &id.public().ed25519).unwrap();
    }

    proptest! {
        #[test]
        fn parsers_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..2048)) {
            let k = [7u8; 32];
            let _ = DeviceList::verify(&bytes, Uuid::nil(), &k);
            let _ = DeviceList::peek_version(&bytes);
            let ak = AccountKey::from_bytes(&k);
            let _ = Identity::open(&ak, Uuid::nil(), &bytes, &IdentityPublic { x25519: k, ed25519: k });
            let ek: ExportKey = Zeroizing::new([1u8; 64]);
            let _ = open_opaque_slot(&ek, Purpose::AccountKey, "acct:x", &bytes);
        }

        #[test]
        fn flipped_bits_are_refused(i in 0usize..10_000, bit in 0u8..8) {
            let acc = Uuid::from_bytes([3; 16]);
            let id = Identity::generate();
            let l = DeviceList { account: acc, version: 1, devices: vec![ListedDevice { id: acc, ed25519: [1; 32], added_ms: 0, x25519: None }], removed: vec![] };
            let s = l.sign(&id.ed25519);
            let mut t = s.clone();
            let i = i % t.len();
            t[i] ^= 1 << bit;
            // Refused, or (a CBOR byte string read as an equal text string) the very same list.
            match DeviceList::verify(&t, acc, &id.public().ed25519) {
                Ok(got) => prop_assert_eq!(got, l),
                Err(_) => {}
            }
        }
    }
}
