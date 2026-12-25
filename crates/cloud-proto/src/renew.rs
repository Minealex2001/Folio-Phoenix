//! A new account key and a new identity when a device is taken out (docs/FOLIO_CLOUD_CRIPTO.md, «Clave nueva al
//! quitar un equipo»). Who kept that device's keys, even with a copy of the server's database, opens nothing of
//! what comes after:
//!
//! - **a slot that is renewed without its secret** ([`seal_opaque`], [`seal_recovery`], [`seal_prf`]): the AK sealed
//!   (HPKE) to a pair made from the slot's own key. The pair's public half goes with it, wrapped with the AK, so that
//!   only who holds the AK reads it and nobody can put another in its place. [`renew`] seals the next AK to it;
//! - a **box** per device that stays ([`seal_box`]): the next AK, to a pair made from that device's seed, which its
//!   signed list says;
//! - the **former** keys ([`seal_former`]): the AKs and identities before this one, sealed with it. What was sealed with
//!   them is still read, and nothing new is sealed with them;
//! - a **succession** ([`Succession`]): the old identity and the new one sign that one follows the other. Who knew the
//!   account by an identity follows them ([`Lines`]) to the one it has now.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_bytes::ByteBuf;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::account::{self, AccountKey, CredId, Identity, IdentityPublic, Purpose, SlotKind, from_cbor, slot_ad, to_cbor};
use crate::crypto::{self, HPKE_OVERHEAD, KeyError, WRAP_OVERHEAD, X25519Pair};
use crate::opaque::ExportKey;
use crate::prf::{self, PrfOutput};
use crate::recovery::RecoveryKey;

const SLOT_SALT: &[u8] = b"folio-cloud/slot-pair/v2";
const SLOT_INFO: &[u8] = b"folio-cloud/slot/v2";
const DEVICE_SALT: &[u8] = b"folio-cloud/device-box/v1";
const BOX_INFO: &[u8] = b"folio-cloud/account-key-box/v1";
const FORMER_AD: &[u8] = b"folio-cloud/former-keys/v1\0";
const SUCCESSION_CTX: &[u8] = b"folio-cloud/identity-succession/v1\0";

const SLOT_VERSION: u8 = 2;
const PUBLIC_LEN: usize = 32 + WRAP_OVERHEAD;
/// A slot that can be renewed.
pub const SLOT_LEN: usize = 1 + PUBLIC_LEN + 32 + HPKE_OVERHEAD;
/// A slot as they were before (and a member key's still are).
pub const PLAIN_SLOT_LEN: usize = 32 + WRAP_OVERHEAD;
pub const BOX_LEN: usize = 32 + HPKE_OVERHEAD;
/// Former keys an account keeps, and successions a client follows.
pub const MAX_FORMER: usize = 256;
/// Each one: the AK and the identity's private halves.
const FORMER_ONE: usize = 32 + 64;
/// Largest succession accepted.
pub const MAX_SUCCESSION: usize = 1024;

// ------------------------------------------------------------------ slots

fn slot_pair(kek: &[u8; 32]) -> Result<X25519Pair, KeyError> {
    X25519Pair::from_secret(&crypto::hkdf32(kek, SLOT_SALT, &[]))
}

fn seal_to(public: &[u8; 32], ad: &[u8], ak: &AccountKey) -> Result<Vec<u8>, KeyError> {
    let mut out = Vec::with_capacity(SLOT_LEN);
    out.push(SLOT_VERSION);
    out.extend_from_slice(&crypto::wrap(&ak.slots_key(), ad, public));
    out.extend_from_slice(&crypto::hpke_seal(public, SLOT_INFO, ad, ak.bytes())?);
    Ok(out)
}

fn parts(slot: &[u8]) -> Result<(&[u8], &[u8]), KeyError> {
    if slot.len() != SLOT_LEN || slot[0] != SLOT_VERSION {
        return Err(KeyError::Malformed);
    }
    Ok(slot[1..].split_at(PUBLIC_LEN))
}

fn open_with(kek: &[u8; 32], ad: &[u8], slot: &[u8]) -> Result<AccountKey, KeyError> {
    let (public, sealed) = parts(slot)?;
    let pair = slot_pair(kek)?;
    let ak: [u8; 32] = crypto::hpke_open(&pair, SLOT_INFO, ad, sealed)?[..].try_into().map_err(|_| KeyError::Malformed)?;
    let ak = AccountKey::from_bytes(&Zeroizing::new(ak));
    // Anybody can seal something to a public key: only who has the AK says whose it is.
    if !crypto::ct_eq(&crypto::unwrap32(&ak.slots_key(), ad, public)?[..], &pair.public()) {
        return Err(KeyError::Open);
    }
    Ok(ak)
}

/// Whether [`renew`] can do anything with it.
pub fn renews(slot: &[u8]) -> bool {
    parts(slot).is_ok()
}

/// The same slot with the next AK in it, for who holds the one it has now.
pub fn renew(slot: &[u8], kind: &SlotKind, owner: &str, now: &AccountKey, next: &AccountKey) -> Result<Vec<u8>, KeyError> {
    let ad = slot_ad(Purpose::AccountKey, kind, owner);
    let public = crypto::unwrap32(&now.slots_key(), &ad, parts(slot)?.0)?;
    seal_to(&public, &ad, next)
}

pub fn seal_opaque(export: &ExportKey, owner: &str, ak: &AccountKey) -> Result<Vec<u8>, KeyError> {
    let pair = slot_pair(&account::opaque_slot_key(export, Purpose::AccountKey, owner))?;
    seal_to(&pair.public(), &slot_ad(Purpose::AccountKey, &SlotKind::Opaque, owner), ak)
}

pub fn seal_recovery(rk: &RecoveryKey, owner: &str, ak: &AccountKey) -> Result<Vec<u8>, KeyError> {
    let pair = slot_pair(&account::recovery_slot_key(rk, Purpose::AccountKey, owner))?;
    seal_to(&pair.public(), &slot_ad(Purpose::AccountKey, &SlotKind::Recovery, owner), ak)
}

pub fn seal_prf(out: &PrfOutput, cred: &CredId, owner: &str, ak: &AccountKey) -> Result<Vec<u8>, KeyError> {
    let pair = slot_pair(&prf::slot_key(out, cred, Purpose::AccountKey, owner))?;
    seal_to(&pair.public(), &slot_ad(Purpose::AccountKey, &SlotKind::Prf(cred.clone()), owner), ak)
}

/// Open the account's slot, of either kind.
pub fn open_opaque(export: &ExportKey, owner: &str, slot: &[u8]) -> Result<AccountKey, KeyError> {
    if slot.len() == PLAIN_SLOT_LEN {
        return account::open_opaque_slot(export, Purpose::AccountKey, owner, slot).map(|k| AccountKey::from_bytes(&k));
    }
    open_with(&account::opaque_slot_key(export, Purpose::AccountKey, owner), &slot_ad(Purpose::AccountKey, &SlotKind::Opaque, owner), slot)
}

pub fn open_recovery(rk: &RecoveryKey, owner: &str, slot: &[u8]) -> Result<AccountKey, KeyError> {
    if slot.len() == PLAIN_SLOT_LEN {
        return account::open_recovery_slot(rk, Purpose::AccountKey, owner, slot).map(|k| AccountKey::from_bytes(&k));
    }
    open_with(&account::recovery_slot_key(rk, Purpose::AccountKey, owner), &slot_ad(Purpose::AccountKey, &SlotKind::Recovery, owner), slot)
}

pub fn open_prf(out: &PrfOutput, cred: &CredId, owner: &str, slot: &[u8]) -> Result<AccountKey, KeyError> {
    if slot.len() == PLAIN_SLOT_LEN {
        return prf::open_prf_slot(out, cred, Purpose::AccountKey, owner, slot).map(|k| AccountKey::from_bytes(&k));
    }
    open_with(&prf::slot_key(out, cred, Purpose::AccountKey, owner), &slot_ad(Purpose::AccountKey, &SlotKind::Prf(cred.clone()), owner), slot)
}

// ------------------------------------------------------------------ the other devices

/// What a device opens its box with. Its public half goes in the account's signed list.
pub fn device_pair(seed: &[u8; 32]) -> X25519Pair {
    X25519Pair::from_secret(&crypto::hkdf32(seed, DEVICE_SALT, &[])).expect("any 32 bytes are an X25519 key")
}

fn box_aad(account: Uuid, device: Uuid, next: &IdentityPublic) -> Vec<u8> {
    [account.as_bytes().as_slice(), device.as_bytes(), &next.ed25519].concat()
}

/// The next AK for `device`. `next`: the identity that comes with it.
pub fn seal_box(ak: &AccountKey, account: Uuid, device: Uuid, public: &[u8; 32], next: &IdentityPublic) -> Result<Vec<u8>, KeyError> {
    crypto::hpke_seal(public, BOX_INFO, &box_aad(account, device, next), ak.bytes())
}

/// Anybody could have sealed it: what says that it is the account's is the identity it opens.
pub fn open_box(sealed: &[u8], pair: &X25519Pair, account: Uuid, device: Uuid, next: &IdentityPublic) -> Result<AccountKey, KeyError> {
    if sealed.len() != BOX_LEN {
        return Err(KeyError::Malformed);
    }
    let ak: [u8; 32] = crypto::hpke_open(pair, BOX_INFO, &box_aad(account, device, next), sealed)?[..].try_into().map_err(|_| KeyError::Malformed)?;
    Ok(AccountKey::from_bytes(&Zeroizing::new(ak)))
}

// ------------------------------------------------------------------ the keys before

/// Seal the account's former keys, the newest first. Past [`MAX_FORMER`] the first of all stays (what a device notes of
/// the settings is made with it) and the ones after it go.
pub fn seal_former(ak: &AccountKey, account: Uuid, former: &[(AccountKey, Identity)]) -> Vec<u8> {
    let mut plain = Zeroizing::new(Vec::with_capacity(former.len().min(MAX_FORMER) * FORMER_ONE));
    let skip = former.len().saturating_sub(MAX_FORMER);
    for (i, (k, id)) in former.iter().enumerate() {
        if i + 1 < MAX_FORMER || i + 1 == former.len() || skip == 0 {
            plain.extend_from_slice(k.bytes());
            plain.extend_from_slice(&id.secrets()[..]);
        }
    }
    crypto::wrap(&ak.former_key(account), &[FORMER_AD, account.as_bytes()].concat(), &plain)
}

pub fn valid_former_len(len: usize) -> bool {
    len.checked_sub(WRAP_OVERHEAD).is_some_and(|n| n > 0 && n % FORMER_ONE == 0 && n / FORMER_ONE <= MAX_FORMER)
}

pub fn open_former(ak: &AccountKey, account: Uuid, sealed: &[u8]) -> Result<Vec<(AccountKey, Identity)>, KeyError> {
    if !valid_former_len(sealed.len()) {
        return Err(KeyError::Malformed);
    }
    let plain = crypto::unwrap(&ak.former_key(account), &[FORMER_AD, account.as_bytes()].concat(), sealed, sealed.len() - WRAP_OVERHEAD)?;
    plain
        .chunks_exact(FORMER_ONE)
        .map(|c| Ok((AccountKey::from_bytes(c[..32].try_into().expect("32 bytes")), Identity::read_secrets(&c[32..])?)))
        .collect()
}

// ------------------------------------------------------------------ one identity after another

/// `to` is `account`'s identity after `from`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Succession {
    pub account: Uuid,
    pub from: IdentityPublic,
    pub to: IdentityPublic,
    pub at_ms: i64,
}

#[derive(Serialize, Deserialize)]
struct SignedSuccession {
    #[serde(with = "serde_bytes")]
    body: Vec<u8>,
    #[serde(with = "serde_bytes")]
    from: Vec<u8>,
    #[serde(with = "serde_bytes")]
    to: Vec<u8>,
}

impl Succession {
    pub fn sign(account: Uuid, from: &Identity, to: &Identity, at_ms: i64) -> Vec<u8> {
        let body = to_cbor(&Succession { account, from: from.public(), to: to.public(), at_ms });
        let by = |i: &Identity| i.ed25519.sign(SUCCESSION_CTX, &body).to_vec();
        let (a, b) = (by(from), by(to));
        to_cbor(&SignedSuccession { body, from: a, to: b })
    }

    pub fn verify(signed: &[u8], account: Uuid) -> Result<Succession, KeyError> {
        let s: SignedSuccession = from_cbor(signed, MAX_SUCCESSION)?;
        let u: Succession = from_cbor(&s.body, MAX_SUCCESSION)?;
        if u.account != account || u.from.ed25519 == u.to.ed25519 || u.from.x25519 == u.to.x25519 {
            return Err(KeyError::Malformed);
        }
        crypto::verify(&u.from.ed25519, SUCCESSION_CTX, &s.body, &s.from)?;
        crypto::verify(&u.to.ed25519, SUCCESSION_CTX, &s.body, &s.to)?;
        Ok(u)
    }
}

/// An account's successions, oldest first (as the server gives them).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub account: Uuid,
    pub signed: Vec<ByteBuf>,
}

/// The identities some accounts have had, checked.
#[derive(Clone, Debug, Default)]
pub struct Lines(HashMap<Uuid, Vec<Succession>>);

impl Lines {
    /// Each one follows the one before it, and none comes back.
    pub fn open(all: &[Line]) -> Result<Lines, KeyError> {
        let mut out = HashMap::new();
        for l in all.iter().filter(|l| !l.signed.is_empty()) {
            if l.signed.len() > MAX_FORMER {
                return Err(KeyError::Malformed);
            }
            let links = l.signed.iter().map(|s| Succession::verify(s, l.account)).collect::<Result<Vec<_>, _>>()?;
            let back = links.iter().enumerate().any(|(i, s)| links[..=i].iter().any(|b| b.from.ed25519 == s.to.ed25519));
            if back || links.windows(2).any(|w| w[0].to != w[1].from) || out.insert(l.account, links).is_some() {
                return Err(KeyError::Malformed);
            }
        }
        Ok(Lines(out))
    }

    /// The identities that came after the one that signs with `ed25519`, in their order.
    pub fn after<'a>(&'a self, account: &Uuid, ed25519: &[u8; 32]) -> impl Iterator<Item = &'a IdentityPublic> + use<'a> {
        let links = self.0.get(account).map_or(&[][..], Vec::as_slice);
        let at = links.iter().position(|s| s.from.ed25519 == *ed25519).unwrap_or(links.len());
        links[at..].iter().map(|s| &s.to)
    }

    /// The identity the account has now, known by `id`.
    pub fn now(&self, account: &Uuid, id: &IdentityPublic) -> IdentityPublic {
        self.after(account, &id.ed25519).last().copied().unwrap_or(*id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn acc() -> Uuid {
        Uuid::from_bytes([1; 16])
    }

    fn line(ids: &[&Identity]) -> Line {
        Line { account: acc(), signed: ids.windows(2).map(|w| ByteBuf::from(Succession::sign(acc(), w[0], w[1], 5))).collect() }
    }

    #[test]
    fn a_slot_is_renewed_without_its_secret() {
        let owner = crate::opaque::owner_account(acc());
        let (a, b) = (AccountKey::generate(), AccountKey::generate());
        let ek: ExportKey = Zeroizing::new(*crypto::random::<64>());
        let rk = RecoveryKey::generate();
        let (cred, out) = (CredId::from_bytes(&[3; 20]).unwrap(), PrfOutput::from_slice(&crypto::random::<32>()[..]).unwrap());
        let slots = [
            (SlotKind::Opaque, seal_opaque(&ek, &owner, &a).unwrap()),
            (SlotKind::Recovery, seal_recovery(&rk, &owner, &a).unwrap()),
            (SlotKind::Prf(cred.clone()), seal_prf(&out, &cred, &owner, &a).unwrap()),
        ];
        let open = |k: &SlotKind, s: &[u8]| match k {
            SlotKind::Opaque => open_opaque(&ek, &owner, s),
            SlotKind::Recovery => open_recovery(&rk, &owner, s),
            SlotKind::Prf(c) => open_prf(&out, c, &owner, s),
        };
        for (k, s) in &slots {
            assert!(s.len() == SLOT_LEN && renews(s));
            assert_eq!(open(k, s).unwrap().bytes(), a.bytes());
            let n = renew(s, k, &owner, &a, &b).unwrap();
            assert_eq!(open(k, &n).unwrap().bytes(), b.bytes());
            // Who only has the key before gets nothing from the new slot, and cannot renew it.
            assert_eq!(renew(&n, k, &owner, &a, &b).unwrap_err(), KeyError::Open);
            assert_eq!(renew(s, k, "account/other", &a, &b).unwrap_err(), KeyError::Open);
            // A key of the server's making, sealed to the right pair, is not taken.
            let mut fake = n.clone();
            let public = crypto::unwrap32(&b.slots_key(), &slot_ad(Purpose::AccountKey, k, &owner), &n[1..1 + PUBLIC_LEN]).unwrap();
            let ad = slot_ad(Purpose::AccountKey, k, &owner);
            fake[1 + PUBLIC_LEN..].copy_from_slice(&crypto::hpke_seal(&public, SLOT_INFO, &ad, AccountKey::generate().bytes()).unwrap());
            assert!(open(k, &fake).is_err());
        }
        assert!(open(&SlotKind::Recovery, &slots[0].1).is_err() && open(&SlotKind::Opaque, &slots[1].1).is_err());
        // The slots from before still open, and cannot be renewed.
        let old = account::seal_opaque_slot(&ek, Purpose::AccountKey, &owner, a.bytes());
        assert!(!renews(&old) && old.len() == PLAIN_SLOT_LEN);
        assert_eq!(open_opaque(&ek, &owner, &old).unwrap().bytes(), a.bytes());
        assert_eq!(renew(&old, &SlotKind::Opaque, &owner, &a, &b).unwrap_err(), KeyError::Malformed);
    }

    #[test]
    fn a_box_is_for_one_device() {
        let seed = crypto::random::<32>();
        let pair = device_pair(&seed);
        let (d, id, ak) = (Uuid::from_bytes([2; 16]), Identity::generate().public(), AccountKey::generate());
        let b = seal_box(&ak, acc(), d, &pair.public(), &id).unwrap();
        assert_eq!(b.len(), BOX_LEN);
        assert_eq!(open_box(&b, &device_pair(&seed), acc(), d, &id).unwrap().bytes(), ak.bytes());
        assert!(open_box(&b, &device_pair(&crypto::random::<32>()), acc(), d, &id).is_err());
        assert!(open_box(&b, &pair, acc(), Uuid::nil(), &id).is_err() && open_box(&b, &pair, Uuid::nil(), d, &id).is_err());
        assert!(open_box(&b, &pair, acc(), d, &Identity::generate().public()).is_err());
    }

    #[test]
    fn the_former_keys_open_with_the_new_one() {
        let (a, b, c) = (AccountKey::generate(), AccountKey::generate(), AccountKey::generate());
        let (ia, ib) = (Identity::generate(), Identity::generate());
        let (pa, pb) = (ia.public(), ib.public());
        let s = seal_former(&c, acc(), &[(b.clone(), ib), (a.clone(), ia)]);
        let got = open_former(&c, acc(), &s).unwrap();
        assert_eq!(got.iter().map(|(k, i)| (*k.bytes(), i.public())).collect::<Vec<_>>(), [(*b.bytes(), pb), (*a.bytes(), pa)]);
        assert!(open_former(&b, acc(), &s).is_err() && open_former(&c, Uuid::nil(), &s).is_err());
        assert!(open_former(&c, acc(), &s[..s.len() - 1]).is_err());
        // Full: the first and the newest stay.
        let many: Vec<_> = (0..MAX_FORMER + 3).map(|_| (AccountKey::generate(), Identity::generate())).collect();
        let s = seal_former(&c, acc(), &many);
        let got = open_former(&c, acc(), &s).unwrap();
        assert!(got.len() == MAX_FORMER && got[0].0.bytes() == many[0].0.bytes() && got.last().unwrap().0.bytes() == many.last().unwrap().0.bytes());
    }

    #[test]
    fn identities_follow_each_other() {
        let (a, b, c, x) = (Identity::generate(), Identity::generate(), Identity::generate(), Identity::generate());
        let l = Lines::open(&[line(&[&a, &b, &c])]).unwrap();
        assert_eq!(l.now(&acc(), &a.public()), c.public());
        assert_eq!(l.now(&acc(), &b.public()), c.public());
        assert_eq!(l.now(&acc(), &c.public()), c.public());
        assert_eq!(l.now(&acc(), &x.public()), x.public(), "somebody else's");
        assert_eq!(l.now(&Uuid::nil(), &a.public()), a.public());
        assert_eq!(l.after(&acc(), &a.public().ed25519).count(), 2);
        // A gap, a circle, twice the same account, another account's.
        let mut gap = line(&[&a, &b, &c]);
        gap.signed.extend(line(&[&x, &a]).signed);
        assert!(Lines::open(&[gap]).is_err());
        assert!(Lines::open(&[line(&[&a, &b, &a])]).is_err());
        assert!(Lines::open(&[line(&[&a, &b]), line(&[&a, &x])]).is_err());
        assert!(Lines::open(&[Line { account: Uuid::nil(), ..line(&[&a, &b]) }]).is_err());
        // Both have to sign.
        let s = Succession::sign(acc(), &a, &b, 1);
        let mut t: SignedSuccession = from_cbor(&s, MAX_SUCCESSION).unwrap();
        t.from = t.to.clone();
        assert_eq!(Succession::verify(&to_cbor(&t), acc()).unwrap_err(), KeyError::Signature);
        let mut t: SignedSuccession = from_cbor(&s, MAX_SUCCESSION).unwrap();
        t.to = t.from.clone();
        assert_eq!(Succession::verify(&to_cbor(&t), acc()).unwrap_err(), KeyError::Signature);
    }

    proptest! {
        #[test]
        fn garbage_is_refused_without_panicking(b in proptest::collection::vec(any::<u8>(), 0..400), k in any::<[u8; 32]>()) {
            let (ak, owner) = (AccountKey::from_bytes(&k), "account/x");
            let ek: ExportKey = Zeroizing::new([7; 64]);
            prop_assert!(open_opaque(&ek, owner, &b).is_err());
            prop_assert!(renew(&b, &SlotKind::Opaque, owner, &ak, &ak).is_err());
            prop_assert!(open_box(&b, &device_pair(&k), acc(), acc(), &Identity::generate().public()).is_err());
            prop_assert!(open_former(&ak, acc(), &b).is_err());
            prop_assert!(Succession::verify(&b, acc()).is_err());
            let l = Line { account: acc(), signed: vec![ByteBuf::from(b)] };
            prop_assert!(Lines::open(&[l]).is_err());
        }

        #[test]
        fn a_changed_byte_is_noticed(at in any::<prop::sample::Index>(), bit in 0u8..8) {
            let (a, b) = (Identity::generate(), Identity::generate());
            let mut s = Succession::sign(acc(), &a, &b, 9);
            let good = Succession::verify(&s, acc()).unwrap();
            let i = at.index(s.len());
            s[i] ^= 1 << bit;
            if let Ok(g) = Succession::verify(&s, acc()) {
                prop_assert_eq!(g, good);
            }
            let (ak, ek): (_, ExportKey) = (AccountKey::generate(), Zeroizing::new([7; 64]));
            let mut s = seal_opaque(&ek, "account/x", &ak).unwrap();
            let i = at.index(s.len());
            s[i] ^= 1 << bit;
            prop_assert!(open_opaque(&ek, "account/x", &s).is_err());
        }
    }
}
