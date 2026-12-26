//! A notebook's members and keys (docs/PLAN_FOLIO_CLOUD.md 6.3–6.5; formats in
//! docs/FOLIO_CLOUD_CRIPTO.md):
//!
//! - the **notebook key** NK of each epoch: 32 random bytes; [`crate::NotebookKeys::derive`] makes
//!   the batch, snapshot and attachment keys from it;
//! - an **envelope** per member and epoch: NK sealed with HPKE to the member's identity X25519 key
//!   (notebook without its own password) or to the member key of that notebook (own password);
//! - the **member key** MK (own-password notebooks): an X25519 pair per member and notebook whose
//!   private half lives in that member's slots of the notebook (OPAQUE of the notebook's password,
//!   and the notebook's recovery key);
//! - the **roster**: members, their identity keys, MK public halves, role per epoch, and for each
//!   epoch where it starts (`from_seq`) and a commitment to its NK (`key_check`). Signed by the
//!   owner's identity, versioned. A client pins the owner the first time (TOFU) and refuses rosters
//!   that are unsigned, signed by someone else, or older than one it has seen. Handing the notebook
//!   to another owner is a roster whose `owner` changes, signed by the old owner.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::account::{IdentityPublic, Signed, from_cbor, to_cbor};
use crate::crypto::{self, KeyError, X25519Pair};
use crate::renew::Lines;
use crate::wire::Role;

const ROSTER_CTX: &[u8] = b"folio-cloud/roster/v1\0";
const NK_INFO: &[u8] = b"folio-cloud/notebook-key/v1";
const NK_CHECK_SALT: &[u8] = b"folio-cloud/notebook-key-check/v1";
/// Largest signed roster accepted.
pub const MAX_ROSTER: usize = 512 * 1024;
pub const MAX_MEMBERS: usize = 1024;
pub const MAX_EPOCHS: usize = 4096;
/// Largest envelope (HPKE of 32 bytes).
pub const ENVELOPE_LEN: usize = crypto::HPKE_OVERHEAD + 32;

/// The notebook key of one epoch. Wiped on drop.
#[derive(Clone)]
pub struct NotebookKey(Zeroizing<[u8; 32]>);

impl NotebookKey {
    pub fn generate() -> NotebookKey {
        NotebookKey(crypto::random::<32>())
    }

    pub fn from_bytes(b: &[u8; 32]) -> NotebookKey {
        NotebookKey(Zeroizing::new(*b))
    }

    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// The commitment published in the roster: a key from the server that does not match it is
    /// refused, so a server cannot hand a member a key of its own making.
    pub fn check(&self, notebook: Uuid, epoch: u32) -> [u8; 32] {
        *crypto::hkdf32(&self.0[..], NK_CHECK_SALT, &[notebook.as_bytes(), &epoch.to_be_bytes()])
    }

    /// The batch, snapshot and attachment keys of this epoch.
    pub fn keys(&self, notebook: Uuid, epoch: u32) -> crate::NotebookKeys {
        crate::NotebookKeys::derive(&self.0, notebook, epoch)
    }
}

impl std::fmt::Debug for NotebookKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NotebookKey(..)")
    }
}

/// Who an envelope is sealed to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Recipient {
    /// The member's account identity (notebook without its own password).
    Identity,
    /// The member's key of this notebook (own password).
    Member,
}

fn envelope_aad(notebook: Uuid, epoch: u32, account: Uuid, to: Recipient, public: &[u8; 32]) -> Vec<u8> {
    let kind: &[u8] = match to {
        Recipient::Identity => b"identity",
        Recipient::Member => b"member",
    };
    [notebook.as_bytes().as_slice(), &epoch.to_be_bytes(), account.as_bytes(), kind, public].concat()
}

/// Seal `nk` of `epoch` to a member.
pub fn seal_envelope(nk: &NotebookKey, notebook: Uuid, epoch: u32, account: Uuid, to: Recipient, public: &[u8; 32]) -> Result<Vec<u8>, KeyError> {
    crypto::hpke_seal(public, NK_INFO, &envelope_aad(notebook, epoch, account, to, public), nk.bytes())
}

/// Open an envelope and check it against the roster's commitment for that epoch.
pub fn open_envelope(sealed: &[u8], pair: &X25519Pair, notebook: Uuid, epoch: u32, account: Uuid, to: Recipient, key_check: &[u8; 32]) -> Result<NotebookKey, KeyError> {
    if sealed.len() != ENVELOPE_LEN {
        return Err(KeyError::Malformed);
    }
    let pt = crypto::hpke_open(pair, NK_INFO, &envelope_aad(notebook, epoch, account, to, &pair.public()), sealed)?;
    let b: [u8; 32] = pt[..].try_into().map_err(|_| KeyError::Malformed)?;
    let nk = NotebookKey::from_bytes(&b);
    if !crypto::ct_eq(&nk.check(notebook, epoch), key_check) {
        return Err(KeyError::Signature);
    }
    Ok(nk)
}

const MEMBER_PROOF_INFO: &[u8] = b"folio-cloud/member-proof/v1";

fn proof_aad(notebook: Uuid, account: Uuid, public: &[u8; 32]) -> Vec<u8> {
    [notebook.as_bytes().as_slice(), account.as_bytes(), public].concat()
}

/// A random value only the holder of the member key can read (`api::MemberChallenge`). Its own HPKE info:
/// an envelope passed off as a challenge does not open.
pub fn seal_member_challenge(notebook: Uuid, account: Uuid, public: &[u8; 32], value: &[u8; 32]) -> Result<Vec<u8>, KeyError> {
    crypto::hpke_seal(public, MEMBER_PROOF_INFO, &proof_aad(notebook, account, public), value)
}

pub fn open_member_challenge(sealed: &[u8], pair: &X25519Pair, notebook: Uuid, account: Uuid) -> Result<Vec<u8>, KeyError> {
    if sealed.len() != ENVELOPE_LEN {
        return Err(KeyError::Malformed);
    }
    Ok(crypto::hpke_open(pair, MEMBER_PROOF_INFO, &proof_aad(notebook, account, &pair.public()), sealed)?.to_vec())
}

/// One epoch of the notebook.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpochInfo {
    pub epoch: u32,
    /// The first server `seq` of this epoch: a batch of an older epoch stored at or after it is
    /// refused (a removed member keeps the old key, not the right to write).
    pub from_seq: u64,
    #[serde(with = "serde_bytes")]
    pub key_check: [u8; 32],
}

/// A role from an epoch on; `None`: removed from that epoch on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleSpan {
    pub from_epoch: u32,
    pub role: Option<Role>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RosterMember {
    pub account: Uuid,
    pub identity: IdentityPublic,
    /// The member key's public half (own-password notebooks). A team that owns one has none.
    #[serde(default, with = "serde_bytes")]
    pub member_key: Option<[u8; 32]>,
    /// Ordered by `from_epoch`.
    pub roles: Vec<RoleSpan>,
    /// The invitations it came in with (`invite.rs`): each one works once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invites: Vec<Uuid>,
}

impl RosterMember {
    /// The role at `epoch` (None: not a member then).
    pub fn role_at(&self, epoch: u32) -> Option<Role> {
        self.roles.iter().rev().find(|s| s.from_epoch <= epoch).and_then(|s| s.role)
    }

    /// The member's current role (at the roster's last epoch).
    pub fn role_now(&self, roster: &Roster) -> Option<Role> {
        self.role_at(roster.epoch())
    }
}

/// The roster as signed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Roster {
    pub notebook: Uuid,
    pub version: u64,
    pub owner: Uuid,
    pub own_password: bool,
    /// Ordered by epoch, from 1, without gaps.
    pub epochs: Vec<EpochInfo>,
    pub members: Vec<RosterMember>,
}

/// Why a roster is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RosterError {
    Malformed(&'static str),
    /// Not signed by the owner the client knows.
    BadSigner,
    BadSignature,
    /// Older than one the client has seen.
    Rollback { seen: u64, got: u64 },
    /// For another notebook.
    WrongNotebook,
}

impl std::fmt::Display for RosterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RosterError::Malformed(w) => write!(f, "malformed roster: {w}"),
            RosterError::BadSigner => f.write_str("roster not signed by the notebook's owner"),
            RosterError::BadSignature => f.write_str("roster signature does not verify"),
            RosterError::Rollback { seen, got } => write!(f, "roster version {got} is older than {seen}"),
            RosterError::WrongNotebook => f.write_str("roster of another notebook"),
        }
    }
}

impl std::error::Error for RosterError {}

/// What a client remembers of a notebook's owner (device-local, first seen wins).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerPin {
    pub account: Uuid,
    #[serde(with = "serde_bytes")]
    pub ed25519: [u8; 32],
    /// The newest roster version accepted.
    pub version: u64,
    /// Who signed that version when it was not `account`: the owner that handed the notebook over in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handed_by: Option<Signer>,
}

/// An account and its signing key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signer {
    pub account: Uuid,
    #[serde(with = "serde_bytes")]
    pub ed25519: [u8; 32],
}

impl Roster {
    /// A first roster: the owner alone, epoch 1.
    pub fn new(notebook: Uuid, owner: Uuid, identity: IdentityPublic, member_key: Option<[u8; 32]>, nk: &NotebookKey) -> Roster {
        Roster {
            notebook,
            version: 1,
            owner,
            own_password: member_key.is_some(),
            epochs: vec![EpochInfo { epoch: 1, from_seq: 0, key_check: nk.check(notebook, 1) }],
            members: vec![RosterMember { account: owner, identity, member_key, roles: vec![RoleSpan { from_epoch: 1, role: Some(Role::Owner) }], invites: Vec::new() }],
        }
    }

    pub fn epoch(&self) -> u32 {
        self.epochs.last().map_or(0, |e| e.epoch)
    }

    pub fn epoch_info(&self, epoch: u32) -> Option<&EpochInfo> {
        self.epochs.iter().find(|e| e.epoch == epoch)
    }

    pub fn member(&self, account: &Uuid) -> Option<&RosterMember> {
        self.members.iter().find(|m| m.account == *account)
    }

    /// Accounts that may write at `epoch`.
    pub fn writers_at(&self, epoch: u32) -> HashSet<Uuid> {
        self.members.iter().filter(|m| m.role_at(epoch).is_some_and(Role::may_write)).map(|m| m.account).collect()
    }

    /// Accounts that may write at some epoch up to `epoch` (the authors a snapshot may contain).
    pub fn writers_up_to(&self, epoch: u32) -> HashSet<Uuid> {
        self.epochs.iter().filter(|e| e.epoch <= epoch).flat_map(|e| self.writers_at(e.epoch)).collect()
    }

    /// Accounts that were members, readers included, at some epoch up to `epoch`: those who may have said something.
    pub fn members_up_to(&self, epoch: u32) -> HashSet<Uuid> {
        self.members.iter().filter(|m| self.epochs.iter().any(|e| e.epoch <= epoch && m.role_at(e.epoch).is_some())).map(|m| m.account).collect()
    }

    /// Whether a batch sealed at `epoch` and stored as `seq` is in its epoch's window.
    pub fn in_window(&self, epoch: u32, seq: u64) -> bool {
        let Some(i) = self.epochs.iter().position(|e| e.epoch == epoch) else { return false };
        self.epochs.get(i + 1).is_none_or(|next| seq < next.from_seq)
    }

    /// Members at the current epoch.
    pub fn current_members(&self) -> impl Iterator<Item = &RosterMember> {
        let e = self.epoch();
        self.members.iter().filter(move |m| m.role_at(e).is_some())
    }

    /// The next roster: same members, `version + 1`.
    pub fn next(&self) -> Roster {
        let mut r = self.clone();
        r.version += 1;
        r
    }

    /// Add `member` (or give it a new role) from the current epoch on.
    pub fn set_role(&mut self, account: Uuid, identity: IdentityPublic, member_key: Option<[u8; 32]>, role: Option<Role>) {
        let e = self.epoch();
        match self.members.iter_mut().find(|m| m.account == account) {
            Some(m) => {
                m.roles.retain(|s| s.from_epoch < e);
                m.roles.push(RoleSpan { from_epoch: e, role });
                if member_key.is_some() {
                    m.member_key = member_key;
                }
            }
            None => self.members.push(RosterMember { account, identity, member_key, roles: vec![RoleSpan { from_epoch: e, role }], invites: Vec::new() }),
        }
    }

    /// Bring in who accepted an invitation ([`crate::invite::Acceptance::verify`]), from the current epoch on.
    pub fn admit(&mut self, a: &crate::invite::Acceptance, role: Role) {
        self.set_role(a.account, a.identity, a.member_key, Some(role));
        if let Some(m) = self.members.iter_mut().find(|m| m.account == a.account) {
            m.identity = a.identity;
            m.invites.push(a.invite);
        }
    }

    /// The members whose account has another identity now, known by the one listed.
    pub fn outdated(&self, lines: &Lines) -> Vec<Uuid> {
        self.current_members().filter(|m| lines.now(&m.account, &m.identity) != m.identity).map(|m| m.account).collect()
    }

    /// List every member with the identity it has now. A new epoch ([`Roster::rotate`]) goes with it: who has the
    /// identity before could open the keys there were.
    pub fn adopt(&mut self, lines: &Lines) {
        for m in &mut self.members {
            m.identity = lines.now(&m.account, &m.identity);
        }
    }

    /// Start epoch `current + 1` at `from_seq` with `nk`, and remove `removed` from it on.
    pub fn rotate(&mut self, nk: &NotebookKey, from_seq: u64, removed: &[Uuid]) {
        let e = self.epoch() + 1;
        self.epochs.push(EpochInfo { epoch: e, from_seq, key_check: nk.check(self.notebook, e) });
        for m in &mut self.members {
            let role = if removed.contains(&m.account) { None } else { m.role_at(e - 1) };
            if m.role_at(e) != role || removed.contains(&m.account) {
                m.roles.push(RoleSpan { from_epoch: e, role });
            }
        }
    }

    fn check_shape(&self) -> Result<(), RosterError> {
        use RosterError::Malformed as M;
        if self.version == 0 {
            return Err(M("version 0"));
        }
        if self.epochs.is_empty() || self.epochs.len() > MAX_EPOCHS || self.members.is_empty() || self.members.len() > MAX_MEMBERS {
            return Err(M("size"));
        }
        for (i, e) in self.epochs.iter().enumerate() {
            if e.epoch as usize != i + 1 {
                return Err(M("epochs not 1..n"));
            }
            if i > 0 && e.from_seq < self.epochs[i - 1].from_seq {
                return Err(M("epoch windows out of order"));
            }
        }
        let mut seen = HashSet::new();
        for m in &self.members {
            if !seen.insert(m.account) {
                return Err(M("member twice"));
            }
            if m.roles.is_empty() || m.roles.windows(2).any(|w| w[0].from_epoch >= w[1].from_epoch) {
                return Err(M("role spans"));
            }
            // (a team that owns the notebook has no password: its envelopes are sealed to its identity)
            if self.own_password && m.role_now(self).is_some() && m.member_key.is_none() && m.account != self.owner {
                return Err(M("member key missing"));
            }
        }
        let owners: Vec<&RosterMember> = self.members.iter().filter(|m| m.role_now(self) == Some(Role::Owner)).collect();
        if owners.len() != 1 || owners[0].account != self.owner {
            return Err(M("exactly the owner must have the owner role"));
        }
        Ok(())
    }

    /// Sign with the owner's identity (or, for a handover, the previous owner's).
    pub fn sign(&self, signer: Uuid, identity: &crypto::Ed25519Pair) -> Vec<u8> {
        let body = to_cbor(self);
        let sig = identity.sign(ROSTER_CTX, &body).to_vec();
        to_cbor(&Signed { body, signer, sig })
    }

    /// Parse a signed roster without trusting it (the server, to order versions; clients use
    /// [`Roster::verify`]).
    pub fn peek(signed: &[u8]) -> Result<(Uuid, Roster), RosterError> {
        let s: Signed = from_cbor(signed, MAX_ROSTER).map_err(|_| RosterError::Malformed("cbor"))?;
        let r: Roster = from_cbor(&s.body, MAX_ROSTER).map_err(|_| RosterError::Malformed("cbor"))?;
        r.check_shape()?;
        Ok((s.signer, r))
    }

    pub fn verify_with(signed: &[u8], key: &[u8; 32]) -> Result<(Uuid, Roster), RosterError> {
        let s: Signed = from_cbor(signed, MAX_ROSTER).map_err(|_| RosterError::Malformed("cbor"))?;
        crypto::verify(key, ROSTER_CTX, &s.body, &s.sig).map_err(|_| RosterError::BadSignature)?;
        let r: Roster = from_cbor(&s.body, MAX_ROSTER).map_err(|_| RosterError::Malformed("cbor"))?;
        r.check_shape()?;
        Ok((s.signer, r))
    }

    /// Check a signed roster for `notebook`.
    ///
    /// - `pin`: the owner this device knows (None the first time: the roster's own owner is trusted
    ///   and pinned, TOFU).
    /// - `handovers`: signed rosters where the owner changed, oldest first (the server keeps them so a
    ///   device that missed one can follow the chain).
    ///
    /// Returns the roster and the pin to store.
    pub fn verify(signed: &[u8], notebook: Uuid, pin: Option<&OwnerPin>, handovers: &[Vec<u8>]) -> Result<(Roster, OwnerPin), RosterError> {
        Roster::verify_along(signed, notebook, pin, handovers, &Lines::default())
    }

    /// Signed by the identity `by` had when it was known, or by one that came after it. The key that signed.
    fn verify_by(signed: &[u8], by: &Signer, lines: &Lines) -> Result<(Uuid, Roster, [u8; 32]), RosterError> {
        let mut e = match Roster::verify_with(signed, &by.ed25519) {
            Ok((s, r)) => return Ok((s, r, by.ed25519)),
            Err(e) => e,
        };
        for i in lines.after(&by.account, &by.ed25519) {
            match Roster::verify_with(signed, &i.ed25519) {
                Ok((s, r)) => return Ok((s, r, i.ed25519)),
                Err(other) => e = other,
            }
        }
        Err(e)
    }

    /// [`Roster::verify`], where the accounts may have changed their identity since they were known. The pin goes on
    /// with them: once a roster signed by the new one is accepted, the old one signs nothing more.
    pub fn verify_along(signed: &[u8], notebook: Uuid, pin: Option<&OwnerPin>, handovers: &[Vec<u8>], lines: &Lines) -> Result<(Roster, OwnerPin), RosterError> {
        let (signer, unverified) = Roster::peek(signed)?;
        if unverified.notebook != notebook {
            return Err(RosterError::WrongNotebook);
        }
        let mut pin = match pin {
            Some(p) => {
                // Follow handovers signed by the owner of the moment. Those this device is already past were
                // signed by owners it no longer knows (so may be those from before the one it expects); the last may be the roster itself, checked below.
                let mut pin = p.clone();
                for h in handovers {
                    let (by, old) = Roster::peek(h)?;
                    if by != pin.account || old.notebook != notebook || old.version <= pin.version || old.version >= unverified.version {
                        continue;
                    }
                    let (by, r, key) = Roster::verify_by(h, &Signer { account: pin.account, ed25519: pin.ed25519 }, lines)?;
                    pin.ed25519 = key;
                    if by == pin.account && r.owner != pin.account {
                        pin = pin.handed_over(&r)?;
                    }
                }
                pin
            }
            // First sight: whoever signed it is trusted.
            None => {
                let m = unverified.member(&signer).ok_or(RosterError::Malformed("signer not a member"))?;
                OwnerPin { account: signer, ed25519: m.identity.ed25519, version: 0, handed_by: None }
            }
        };
        if unverified.version < pin.version {
            return Err(RosterError::Rollback { seen: pin.version, got: unverified.version });
        }
        // The version already accepted, again: signed by who signed it then.
        let by = match &pin.handed_by {
            Some(s) if unverified.version == pin.version => s.clone(),
            _ => Signer { account: pin.account, ed25519: pin.ed25519 },
        };
        let (signer, r, key) = Roster::verify_by(signed, &by, lines).map_err(|e| if e == RosterError::BadSignature { RosterError::BadSigner } else { e })?;
        if signer != by.account {
            return Err(RosterError::BadSigner);
        }
        if r.version == pin.version {
            return if r.owner == pin.account { Ok((r, pin)) } else { Err(RosterError::BadSigner) };
        }
        pin.ed25519 = key;
        if r.owner != pin.account {
            // This roster itself hands the notebook over.
            pin = pin.handed_over(&r)?;
        } else {
            pin.version = r.version;
            pin.handed_by = None;
        }
        Ok((r, pin))
    }
}

impl OwnerPin {
    /// The pin after `r`, signed by this owner, gave the notebook to another.
    fn handed_over(&self, r: &Roster) -> Result<OwnerPin, RosterError> {
        let m = r.member(&r.owner).ok_or(RosterError::Malformed("new owner not a member"))?;
        Ok(OwnerPin { account: r.owner, ed25519: m.identity.ed25519, version: r.version, handed_by: Some(Signer { account: self.account, ed25519: self.ed25519 }) })
    }
}

/// The member key's pair, made by the member (own-password notebooks).
pub fn member_key_generate() -> X25519Pair {
    X25519Pair::generate()
}

/// Envelopes of one epoch for every current member of `roster`.
pub fn envelopes_for(roster: &Roster, nk: &NotebookKey, epoch: u32) -> Result<BTreeMap<Uuid, Vec<u8>>, KeyError> {
    let mut out = BTreeMap::new();
    for m in roster.members.iter().filter(|m| m.role_at(epoch).is_some()) {
        let (to, public) = match (roster.own_password, m.member_key) {
            (true, Some(k)) => (Recipient::Member, k),
            (true, None) if m.account != roster.owner => return Err(KeyError::Malformed),
            _ => (Recipient::Identity, m.identity.x25519),
        };
        out.insert(m.account, seal_envelope(nk, roster.notebook, epoch, m.account, to, &public)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::Identity;
    use proptest::prelude::*;

    fn nb() -> Uuid {
        Uuid::from_bytes([1; 16])
    }

    #[test]
    fn envelopes_open_for_their_member_and_epoch_only() {
        let (a, b) = (Uuid::from_bytes([2; 16]), Uuid::from_bytes([3; 16]));
        let (ia, ib) = (Identity::generate(), Identity::generate());
        let nk = NotebookKey::generate();
        let mut r = Roster::new(nb(), a, ia.public(), None, &nk);
        r.set_role(b, ib.public(), None, Some(Role::Editor));
        let env = envelopes_for(&r, &nk, 1).unwrap();
        let check = r.epoch_info(1).unwrap().key_check;
        let got = open_envelope(&env[&b], &ib.x25519, nb(), 1, b, Recipient::Identity, &check).unwrap();
        assert_eq!(got.bytes(), nk.bytes());
        // Another member, epoch, notebook or kind: refused.
        assert!(open_envelope(&env[&b], &ia.x25519, nb(), 1, b, Recipient::Identity, &check).is_err());
        assert!(open_envelope(&env[&b], &ib.x25519, nb(), 2, b, Recipient::Identity, &check).is_err());
        assert!(open_envelope(&env[&b], &ib.x25519, Uuid::nil(), 1, b, Recipient::Identity, &check).is_err());
        assert!(open_envelope(&env[&b], &ib.x25519, nb(), 1, b, Recipient::Member, &check).is_err());
        assert!(open_envelope(&env[&b], &ib.x25519, nb(), 1, a, Recipient::Identity, &check).is_err());
        // A key the server made itself, sealed correctly to b, does not match the commitment.
        let fake = seal_envelope(&NotebookKey::generate(), nb(), 1, b, Recipient::Identity, &ib.public().x25519).unwrap();
        assert_eq!(open_envelope(&fake, &ib.x25519, nb(), 1, b, Recipient::Identity, &check).unwrap_err(), KeyError::Signature);
    }

    #[test]
    fn roles_per_epoch_and_windows() {
        let (a, b) = (Uuid::from_bytes([2; 16]), Uuid::from_bytes([3; 16]));
        let (ia, ib) = (Identity::generate(), Identity::generate());
        let nk1 = NotebookKey::generate();
        let mut r = Roster::new(nb(), a, ia.public(), None, &nk1);
        r.set_role(b, ib.public(), None, Some(Role::Editor));
        assert_eq!(r.writers_at(1), HashSet::from([a, b]));
        let mut r2 = r.next();
        r2.rotate(&NotebookKey::generate(), 10, &[b]);
        assert_eq!(r2.epoch(), 2);
        assert_eq!(r2.writers_at(1), HashSet::from([a, b]), "b's old changes stay valid");
        assert_eq!(r2.writers_at(2), HashSet::from([a]));
        assert_eq!(r2.writers_up_to(2), HashSet::from([a, b]));
        assert!(r2.in_window(1, 9) && !r2.in_window(1, 10) && r2.in_window(2, 10) && r2.in_window(2, 99));
        assert!(!r2.in_window(3, 1));
        assert_eq!(r2.current_members().count(), 1);
        let env = envelopes_for(&r2, &NotebookKey::generate(), 2).unwrap();
        assert!(env.contains_key(&a) && !env.contains_key(&b));
    }

    #[test]
    fn the_owner_and_a_member_change_their_identity() {
        use crate::renew::{Line, Succession};
        let (a, b) = (Uuid::from_bytes([2; 16]), Uuid::from_bytes([3; 16]));
        let (ia, ia2, ib, ib2) = (Identity::generate(), Identity::generate(), Identity::generate(), Identity::generate());
        let line = |account, x: &Identity, y: &Identity| Line { account, signed: vec![serde_bytes::ByteBuf::from(Succession::sign(account, x, y, 1))] };
        let lines = Lines::open(&[line(a, &ia, &ia2), line(b, &ib, &ib2)]).unwrap();
        let mut r1 = Roster::new(nb(), a, ia.public(), None, &NotebookKey::generate());
        r1.set_role(b, ib.public(), None, Some(Role::Editor));
        let s1 = r1.sign(a, &ia.ed25519);
        let (_, pin) = Roster::verify_along(&s1, nb(), None, &[], &lines).unwrap();
        assert_eq!(pin.ed25519, ia.public().ed25519, "still signed by the one before");
        let mut out = r1.outdated(&lines);
        out.sort();
        assert_eq!(out, [a, b]);
        // The new identity signs the next one, with everybody's of now and new keys.
        let mut r2 = r1.next();
        r2.adopt(&lines);
        let nk = NotebookKey::generate();
        r2.rotate(&nk, 9, &[]);
        assert!(r2.outdated(&lines).is_empty() && r2.member(&b).unwrap().identity == ib2.public());
        let s2 = r2.sign(a, &ia2.ed25519);
        assert_eq!(Roster::verify(&s2, nb(), Some(&pin), &[]).unwrap_err(), RosterError::BadSigner, "nobody said that one follows the other");
        let (_, pin2) = Roster::verify_along(&s2, nb(), Some(&pin), &[], &lines).unwrap();
        assert_eq!(pin2.ed25519, ia2.public().ed25519);
        let env = envelopes_for(&r2, &nk, 2).unwrap();
        let check = r2.epoch_info(2).unwrap().key_check;
        assert!(open_envelope(&env[&b], &ib.x25519, nb(), 2, b, Recipient::Identity, &check).is_err());
        assert!(open_envelope(&env[&b], &ib2.x25519, nb(), 2, b, Recipient::Identity, &check).is_ok());
        // From then on the old one signs nothing.
        assert_eq!(Roster::verify_along(&r2.next().sign(a, &ia.ed25519), nb(), Some(&pin2), &[], &lines).unwrap_err(), RosterError::BadSigner);
        // A handover signed by the new one, for who only knew the old one; and then b, by its new one.
        let mut r3 = r2.next();
        r3.owner = b;
        r3.set_role(a, ia2.public(), None, Some(Role::Editor));
        r3.set_role(b, ib2.public(), None, Some(Role::Owner));
        let (s3, s4) = (r3.sign(a, &ia2.ed25519), r3.next().sign(b, &ib2.ed25519));
        let (_, p) = Roster::verify_along(&s4, nb(), Some(&pin), std::slice::from_ref(&s3), &lines).unwrap();
        assert_eq!((p.account, p.ed25519), (b, ib2.public().ed25519));
    }

    #[test]
    fn signature_pin_rollback_and_handover() {
        let (a, b, c) = (Uuid::from_bytes([2; 16]), Uuid::from_bytes([3; 16]), Uuid::from_bytes([4; 16]));
        let (ia, ib) = (Identity::generate(), Identity::generate());
        let nk = NotebookKey::generate();
        let mut r1 = Roster::new(nb(), a, ia.public(), None, &nk);
        r1.set_role(b, ib.public(), None, Some(Role::Editor));
        let s1 = r1.sign(a, &ia.ed25519);
        let (got, pin) = Roster::verify(&s1, nb(), None, &[]).unwrap();
        assert_eq!(got, r1);
        assert_eq!(pin, OwnerPin { account: a, ed25519: ia.public().ed25519, version: 1, handed_by: None });
        // The server swaps in a roster signed by a member (b) adding c: refused.
        let mut forged = r1.next();
        forged.set_role(c, Identity::generate().public(), None, Some(Role::Editor));
        assert_eq!(Roster::verify(&forged.sign(a, &ib.ed25519), nb(), Some(&pin), &[]).unwrap_err(), RosterError::BadSigner);
        assert_eq!(Roster::verify(&forged.sign(b, &ib.ed25519), nb(), Some(&pin), &[]).unwrap_err(), RosterError::BadSigner);
        // A whole new roster with another owner, for a device that already pinned a: refused.
        let ix = Identity::generate();
        let other = Roster::new(nb(), c, ix.public(), None, &nk).next().next();
        assert_eq!(Roster::verify(&other.sign(c, &ix.ed25519), nb(), Some(&pin), &[]).unwrap_err(), RosterError::BadSigner);
        // Rollback.
        let s2 = r1.next().sign(a, &ia.ed25519);
        let (_, pin2) = Roster::verify(&s2, nb(), Some(&pin), &[]).unwrap();
        assert_eq!(Roster::verify(&s1, nb(), Some(&pin2), &[]).unwrap_err(), RosterError::Rollback { seen: 2, got: 1 });
        // Wrong notebook.
        assert_eq!(Roster::verify(&s1, Uuid::nil(), None, &[]).unwrap_err(), RosterError::WrongNotebook);
        // Handover a → b, signed by a (version 3), then b signs version 4.
        let mut r3 = r1.next().next();
        r3.owner = b;
        r3.set_role(b, ib.public(), None, Some(Role::Owner));
        r3.set_role(a, ia.public(), None, Some(Role::Editor));
        let s3 = r3.sign(a, &ia.ed25519);
        let (_, pin3) = Roster::verify(&s3, nb(), Some(&pin2), &[]).unwrap();
        assert_eq!(pin3.account, b);
        let s4 = r3.next().sign(b, &ib.ed25519);
        Roster::verify(&s4, nb(), Some(&pin3), &[]).unwrap();
        // A device that missed version 3 follows the handover chain.
        Roster::verify(&s4, nb(), Some(&pin2), std::slice::from_ref(&s3)).unwrap();
        assert_eq!(Roster::verify(&s4, nb(), Some(&pin2), &[]).unwrap_err(), RosterError::BadSigner);
        // The chain stays there: devices past it, and those that see the notebook for the first time.
        Roster::verify(&s4, nb(), Some(&pin3), std::slice::from_ref(&s3)).unwrap();
        assert_eq!(Roster::verify(&s4, nb(), None, std::slice::from_ref(&s3)).unwrap().1.account, b);
        // And who only knows its owner of now, by an invitation.
        let invited = OwnerPin { account: b, ed25519: ib.public().ed25519, version: 0, handed_by: None };
        assert_eq!(Roster::verify(&s4, nb(), Some(&invited), std::slice::from_ref(&s3)).unwrap().1.version, 4);
        // The roster that hands it over, fetched again before there is another, and at first sight.
        let (_, again) = Roster::verify(&s3, nb(), Some(&pin3), std::slice::from_ref(&s3)).unwrap();
        assert_eq!(again, pin3);
        assert_eq!(Roster::verify(&s3, nb(), None, std::slice::from_ref(&s3)).unwrap().1, pin3);
        let stored: OwnerPin = from_cbor(&to_cbor(&pin3), 4096).unwrap();
        assert_eq!(stored, pin3);
        // The same version by anyone else, or one the old owner signs later: refused.
        let ix = Identity::generate();
        let mut forged = r3.clone();
        forged.members.push(RosterMember { account: Uuid::from_bytes([9; 16]), identity: ix.public(), member_key: None, roles: vec![RoleSpan { from_epoch: 1, role: Some(Role::Editor) }], invites: Vec::new() });
        assert_eq!(Roster::verify(&forged.sign(Uuid::from_bytes([9; 16]), &ix.ed25519), nb(), Some(&pin3), &[]).unwrap_err(), RosterError::BadSigner);
        assert_eq!(Roster::verify(&r3.next().sign(a, &ia.ed25519), nb(), Some(&pin3), &[]).unwrap_err(), RosterError::BadSigner);
        // And back to a, signed by b.
        let mut r5 = r3.next().next();
        r5.owner = a;
        r5.set_role(a, ia.public(), None, Some(Role::Owner));
        r5.set_role(b, ib.public(), None, Some(Role::Editor));
        let s5 = r5.sign(b, &ib.ed25519);
        assert_eq!(Roster::verify(&s5, nb(), Some(&pin2), &[s3.clone(), s5.clone()]).unwrap().1.account, a);
        // A handover signed by the new owner itself (not the old one): refused.
        let s3b = r3.sign(b, &ib.ed25519);
        assert_eq!(Roster::verify(&s3b, nb(), Some(&pin2), &[]).unwrap_err(), RosterError::BadSigner);
    }

    #[test]
    fn own_password_rosters_need_member_keys() {
        let a = Uuid::from_bytes([2; 16]);
        let ia = Identity::generate();
        let mk = member_key_generate();
        let nk = NotebookKey::generate();
        let r = Roster::new(nb(), a, ia.public(), Some(mk.public()), &nk);
        assert!(r.own_password);
        let env = envelopes_for(&r, &nk, 1).unwrap();
        let check = r.epoch_info(1).unwrap().key_check;
        assert_eq!(open_envelope(&env[&a], &mk, nb(), 1, a, Recipient::Member, &check).unwrap().bytes(), nk.bytes());
        assert!(open_envelope(&env[&a], &ia.x25519, nb(), 1, a, Recipient::Identity, &check).is_err(), "the identity alone does not open it");
        // Everybody but the owner, which may be a team: it has no password, and is sealed the keys to its identity.
        let (team, it) = (Uuid::from_bytes([3; 16]), Identity::generate());
        let mut moved = r.next();
        moved.owner = team;
        moved.set_role(team, it.public(), None, Some(Role::Owner));
        moved.set_role(a, ia.public(), None, Some(Role::Editor));
        Roster::peek(&moved.sign(a, &ia.ed25519)).unwrap();
        let env = envelopes_for(&moved, &nk, 1).unwrap();
        assert!(open_envelope(&env[&team], &it.x25519, nb(), 1, team, Recipient::Identity, &check).is_ok());
        assert!(open_envelope(&env[&a], &mk, nb(), 1, a, Recipient::Member, &check).is_ok());
        let mut bad = moved.clone();
        bad.members[0].member_key = None;
        assert!(Roster::peek(&bad.sign(a, &ia.ed25519)).is_err());
        assert!(envelopes_for(&bad, &nk, 1).is_err());
    }

    proptest! {
        #[test]
        fn parsers_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..4096)) {
            let _ = Roster::peek(&bytes);
            let _ = Roster::verify(&bytes, nb(), None, &[]);
            let pin = OwnerPin { account: nb(), ed25519: [9; 32], version: 1, handed_by: None };
            let _ = Roster::verify(&bytes, nb(), Some(&pin), std::slice::from_ref(&bytes));
            let pair = X25519Pair::generate();
            let _ = open_envelope(&bytes, &pair, nb(), 1, nb(), Recipient::Identity, &[0; 32]);
        }

        #[test]
        fn flipped_bits_are_refused(i in 0usize..100_000, bit in 0u8..8) {
            let a = Uuid::from_bytes([2; 16]);
            let ia = Identity::generate();
            let r = Roster::new(nb(), a, ia.public(), None, &NotebookKey::generate());
            let s = r.sign(a, &ia.ed25519);
            let pin = OwnerPin { account: a, ed25519: ia.public().ed25519, version: 1, handed_by: None };
            let mut t = s.clone();
            let i = i % t.len();
            t[i] ^= 1 << bit;
            // Refused, or (a CBOR byte string read as an equal text string) the very same roster.
            match Roster::verify(&t, nb(), Some(&pin), &[]) {
                Ok((got, _)) => prop_assert_eq!(got, r),
                Err(_) => {}
            }
        }
    }
}
