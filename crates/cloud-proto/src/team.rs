//! A team (docs/FOLIO_CLOUD_EQUIPOS.md; docs/FOLIO_CLOUD_CRIPTO.md, «Equipos»). Its notebooks are its own: it has an
//! **identity** like an account's, which owns their rosters, signs them and is sealed their keys, but no session, no
//! address and no password. Who administrates the team holds the private half, sealed to them.
//!
//! - The **document** ([`TeamDoc`]) says who is in it, with which role, and who enters each notebook. It is signed by the
//!   team's identity and has a version, like a roster; clients pin the identity and refuse an older document.
//! - Each identity the team has had is an `owner` of its own (`TeamDoc::owner`, not the team's id): a roster never changes
//!   the key of a member it already has. When somebody stops administrating, the old identity signs the document that names
//!   the new one, and then each notebook's handover.
//! - The **team key** seals its name, its icon and the names of its notebooks; it changes when somebody goes. Both travel
//!   inside the document, sealed (HPKE) to each person; the earlier ones, wrapped with the newest.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_bytes::ByteBuf;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::account::{AccountKey, Identity, IdentityPublic, Signed, from_cbor, to_cbor};
use crate::crypto::{self, HPKE_OVERHEAD, KeyError, WRAP_OVERHEAD, X25519Pair};
use crate::invite::{Card, Refused, Secret, SignedBody, open_body};
use crate::renew::Lines;
use crate::roster::{OwnerPin, Signer};
use crate::wire::Role;
use crate::names;

const DOC_CTX: &[u8] = b"folio-cloud/team/v1\0";
const INVITE_CTX: &[u8] = b"folio-cloud/team-invite/v1\0";
const ACCEPT_CTX: &[u8] = b"folio-cloud/team-accept/v1\0";
const ASK_CTX: &[u8] = b"folio-cloud/team-ask/v1\0";
const SALT: &[u8] = b"folio-cloud/team-keys/v1";
const KEY_INFO: &[u8] = b"folio-cloud/team-key/v1";
const IDENTITY_INFO: &[u8] = b"folio-cloud/team-identity/v1";
const NAME_INFO: &[u8] = b"folio-cloud/team-notebook-name/v1";
const ABOUT_LEN: usize = 512;
/// The team's name and icon, sealed.
pub const SEALED_ABOUT: usize = ABOUT_LEN + WRAP_OVERHEAD;
const SEALED_KEY: usize = 32 + HPKE_OVERHEAD;
const SEALED_IDENTITY: usize = 64 + HPKE_OVERHEAD;

/// Largest signed document accepted.
pub const MAX_TEAM: usize = 1024 * 1024;
pub const MAX_PEOPLE: usize = 1000;
pub const MAX_BOOKS: usize = 4096;
/// Earlier identities and keys kept; the oldest go first.
const MAX_FORMER: usize = 256;
/// Longest icon, in bytes (an emoji may be several characters).
pub const MAX_ICON: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TeamRole {
    /// Writes, and changes the team.
    Admin,
    Editor,
    Reader,
}

impl TeamRole {
    pub fn as_str(self) -> &'static str {
        match self {
            TeamRole::Admin => "admin",
            TeamRole::Editor => "editor",
            TeamRole::Reader => "reader",
        }
    }

    pub fn parse(s: &str) -> Option<TeamRole> {
        [TeamRole::Admin, TeamRole::Editor, TeamRole::Reader].into_iter().find(|r| r.as_str() == s)
    }

    /// The most it may be in a notebook.
    pub fn in_notebook(self) -> Role {
        match self {
            TeamRole::Admin | TeamRole::Editor => Role::Editor,
            TeamRole::Reader => Role::Reader,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamMember {
    pub account: Uuid,
    pub identity: IdentityPublic,
    pub role: TeamRole,
    /// The invitations it came in with: each one works once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invites: Vec<Uuid>,
    /// The team key, sealed to its identity.
    #[serde(with = "serde_bytes")]
    pub key: Vec<u8>,
    /// The team's identity, sealed to it if it administrates.
    #[serde(default, with = "serde_bytes")]
    pub secret: Option<Vec<u8>>,
}

/// Who enters a notebook of the team.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Access {
    /// Everybody, each with their role.
    #[default]
    Team,
    /// Everybody, to read.
    TeamRead,
    /// Only the people added.
    Listed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamBook {
    pub notebook: Uuid,
    pub access: Access,
    /// People of the team with a role of their own in it (never more than theirs in the team).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<(Uuid, Role)>,
}

/// The document as signed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamDoc {
    pub team: Uuid,
    pub version: u64,
    /// The `owner` of the notebooks' rosters: the id of the identity the team has now.
    pub owner: Uuid,
    pub identity: IdentityPublic,
    /// The identities before it, the newest first, and their private halves wrapped with this one's: notebooks that have
    /// not been handed over yet need them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub former: Vec<Former>,
    /// The team keys before this one, the newest first, wrapped with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub older_keys: Vec<ByteBuf>,
    /// The name and the icon, sealed with the team key.
    #[serde(with = "serde_bytes")]
    pub about: Vec<u8>,
    pub members: Vec<TeamMember>,
    /// Who was in it: they stay in no notebook but by an invitation to it, and what they signed is still theirs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gone: Vec<Signer>,
    /// The identities its people had before: what they signed then is still theirs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub past: Vec<Signer>,
    /// The notebooks with something to say; any other of the team is [`Access::Team`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub books: Vec<TeamBook>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Former {
    pub owner: Uuid,
    pub identity: IdentityPublic,
    #[serde(with = "serde_bytes")]
    pub secret: Vec<u8>,
}

/// Why a document is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TeamError {
    Malformed(&'static str),
    /// Not signed by the identity the client knows.
    BadSigner,
    BadSignature,
    /// Older than one the client has seen.
    Rollback { seen: u64, got: u64 },
    WrongTeam,
    /// Nobody would be left to administrate it.
    NoAdmin,
}

impl std::fmt::Display for TeamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TeamError::Malformed(w) => write!(f, "malformed team: {w}"),
            TeamError::BadSigner => f.write_str("team not signed by its identity"),
            TeamError::BadSignature => f.write_str("team signature does not verify"),
            TeamError::Rollback { seen, got } => write!(f, "team version {got} is older than {seen}"),
            TeamError::WrongTeam => f.write_str("the document of another team"),
            TeamError::NoAdmin => f.write_str("a team needs somebody who administrates it"),
        }
    }
}

impl std::error::Error for TeamError {}

/// The team's symmetric keys, the newest first. Wiped on drop.
#[derive(Clone)]
pub struct TeamKeys(Vec<Zeroizing<[u8; 32]>>);

impl std::fmt::Debug for TeamKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TeamKeys(..)")
    }
}

fn older_key_ad(team: Uuid) -> Vec<u8> {
    [b"older-team-key".as_slice(), team.as_bytes()].concat()
}

fn sealed_to_ad(team: Uuid, owner: Uuid, account: Uuid, to: &IdentityPublic) -> Vec<u8> {
    [team.as_bytes().as_slice(), owner.as_bytes(), account.as_bytes(), &to.x25519].concat()
}

fn name_ad(team: Uuid, notebook: Uuid) -> Vec<u8> {
    [b"team-notebook-name".as_slice(), team.as_bytes(), notebook.as_bytes()].concat()
}

impl TeamKeys {
    fn generate() -> TeamKeys {
        TeamKeys(vec![crypto::random::<32>()])
    }

    fn sub(key: &[u8; 32], what: &[u8], team: Uuid) -> Zeroizing<[u8; 32]> {
        crypto::hkdf32(key, SALT, &[what, team.as_bytes()])
    }

    /// The name of one of its notebooks, for everybody in the team.
    pub fn seal_name(&self, team: Uuid, notebook: Uuid, name: &str) -> Vec<u8> {
        crypto::wrap(&Self::sub(&self.0[0], b"names", team), &name_ad(team, notebook), &names::pack(name))
    }

    pub fn open_name(&self, team: Uuid, notebook: Uuid, sealed: &[u8]) -> Result<String, KeyError> {
        if !names::valid_len(sealed.len()) {
            return Err(KeyError::Malformed);
        }
        let ad = name_ad(team, notebook);
        // It may be from before the key last changed.
        let open = |k: &Zeroizing<[u8; 32]>| crypto::unwrap(&Self::sub(k, b"names", team), &ad, sealed, sealed.len() - WRAP_OVERHEAD).ok();
        names::unpack(&self.0.iter().find_map(open).ok_or(KeyError::Open)?)
    }
}

/// The name of a notebook only some people enter, for one of them.
pub fn seal_name_to(team: Uuid, notebook: Uuid, account: Uuid, to: &IdentityPublic, name: &str) -> Result<Vec<u8>, KeyError> {
    crypto::hpke_seal(&to.x25519, NAME_INFO, &[name_ad(team, notebook).as_slice(), account.as_bytes()].concat(), &names::pack(name))
}

pub fn open_name_to(team: Uuid, notebook: Uuid, account: Uuid, me: &X25519Pair, sealed: &[u8]) -> Result<String, KeyError> {
    names::unpack(&crypto::hpke_open(me, NAME_INFO, &[name_ad(team, notebook).as_slice(), account.as_bytes()].concat(), sealed)?)
}

/// Whether a sealed name has one of the sizes there are ([`TeamKeys::seal_name`], [`seal_name_to`]).
pub fn valid_name_len(len: usize) -> bool {
    names::valid_len(len) || len.checked_sub(HPKE_OVERHEAD).is_some_and(|n| names::valid_len(n + WRAP_OVERHEAD))
}

/// Seals what the team keeps for any of its admins: the secrets of its invitations.
pub fn admin_key(identity: &Identity) -> AccountKey {
    AccountKey::from_bytes(&crypto::hkdf32(&identity.secrets()[..], SALT, &[b"admins"]))
}

fn former_key(identity: &Identity) -> Zeroizing<[u8; 32]> {
    crypto::hkdf32(&identity.secrets()[..], SALT, &[b"former-identities"])
}

fn former_ad(team: Uuid, owner: Uuid) -> Vec<u8> {
    [b"former-team-identity".as_slice(), team.as_bytes(), owner.as_bytes()].concat()
}

fn seal_about(keys: &TeamKeys, team: Uuid, name: &str, icon: &str) -> Result<Vec<u8>, KeyError> {
    // Two texts, each with its length before it.
    let mut plain = Vec::with_capacity(ABOUT_LEN);
    for s in [name, icon] {
        plain.extend_from_slice(&(s.len() as u16).to_be_bytes());
        plain.extend_from_slice(s.as_bytes());
    }
    if plain.len() > ABOUT_LEN || icon.len() > MAX_ICON {
        return Err(KeyError::Malformed);
    }
    plain.resize(ABOUT_LEN, 0);
    Ok(crypto::wrap(&TeamKeys::sub(&keys.0[0], b"about", team), team.as_bytes(), &plain))
}

impl TeamDoc {
    /// A new team with `account` alone, who administrates it. Its identity is made here.
    pub fn new(account: Uuid, me: &IdentityPublic, name: &str, icon: &str) -> Result<(TeamDoc, Identity, TeamKeys), KeyError> {
        let (team, identity, keys) = (Uuid::new_v4(), Identity::generate(), TeamKeys::generate());
        let mut d = TeamDoc {
            team,
            version: 1,
            owner: Uuid::new_v4(),
            identity: identity.public(),
            former: Vec::new(),
            older_keys: Vec::new(),
            about: seal_about(&keys, team, name, icon)?,
            members: Vec::new(),
            gone: Vec::new(),
            past: Vec::new(),
            books: Vec::new(),
        };
        d.put_member(account, me, TeamRole::Admin, &identity, &keys)?;
        Ok((d, identity, keys))
    }

    pub fn next(&self) -> TeamDoc {
        TeamDoc { version: self.version + 1, ..self.clone() }
    }

    pub fn member(&self, account: &Uuid) -> Option<&TeamMember> {
        self.members.iter().find(|m| m.account == *account)
    }

    pub fn admins(&self) -> impl Iterator<Item = &TeamMember> {
        self.members.iter().filter(|m| m.role == TeamRole::Admin)
    }

    pub fn book(&self, notebook: &Uuid) -> Option<&TeamBook> {
        self.books.iter().find(|b| b.notebook == *notebook)
    }

    pub fn access(&self, notebook: &Uuid) -> Access {
        self.book(notebook).map_or(Access::Team, |b| b.access)
    }

    /// What somebody of the team is in one of its notebooks (`None`: not of the team, or not in that one).
    pub fn role_in(&self, notebook: &Uuid, account: &Uuid) -> Option<Role> {
        let most = self.member(account)?.role.in_notebook();
        let book = self.book(notebook);
        if let Some((_, r)) = book.and_then(|b| b.people.iter().find(|(a, _)| a == account)) {
            return Some(if most == Role::Reader { Role::Reader } else { *r });
        }
        match book.map_or(Access::Team, |b| b.access) {
            Access::Team => Some(most),
            Access::TeamRead => Some(Role::Reader),
            Access::Listed => None,
        }
    }

    /// Who signs as the team, now or before.
    pub fn signer(&self, owner: &Uuid) -> Option<Signer> {
        let former = self.former.iter().map(|f| (f.owner, f.identity));
        former.chain([(self.owner, self.identity)]).find(|(o, _)| o == owner).map(|(account, i)| Signer { account, ed25519: i.ed25519 })
    }

    // ------------------------------------------------------------ changing it

    fn put_member(&mut self, account: Uuid, identity: &IdentityPublic, role: TeamRole, team: &Identity, keys: &TeamKeys) -> Result<(), KeyError> {
        let ad = sealed_to_ad(self.team, self.owner, account, identity);
        let key = crypto::hpke_seal(&identity.x25519, KEY_INFO, &ad, &keys.0[0][..])?;
        let secret = (role == TeamRole::Admin).then(|| crypto::hpke_seal(&identity.x25519, IDENTITY_INFO, &ad, &team.secrets()[..])).transpose()?;
        match self.members.iter_mut().find(|m| m.account == account) {
            Some(m) => (m.role, m.key, m.secret) = (role, key, secret),
            None => self.members.push(TeamMember { account, identity: *identity, role, invites: Vec::new(), key, secret }),
        }
        Ok(())
    }

    /// Bring in who accepted ([`TeamAcceptance::verify`]).
    pub fn admit(&mut self, a: &TeamAcceptance, role: TeamRole, team: &Identity, keys: &TeamKeys) -> Result<(), KeyError> {
        let left = self.gone.iter().filter(|g| g.account == a.account && g.ed25519 != a.identity.ed25519).cloned();
        self.past.extend(left);
        self.gone.retain(|g| g.account != a.account);
        self.put_member(a.account, &a.identity, role, team, keys)?;
        let m = self.members.iter_mut().find(|m| m.account == a.account).expect("just put");
        m.invites.push(a.invite);
        Ok(())
    }

    /// The people whose account has another identity now, known by the one listed.
    pub fn outdated(&self, lines: &Lines) -> Vec<&TeamMember> {
        self.members.iter().filter(|m| lines.now(&m.account, &m.identity) != m.identity).collect()
    }

    /// List everybody with the identity they have now. New keys go with it: [`TeamDoc::rotate`] if one of them
    /// administrates the team, [`TeamDoc::rekey`] if not.
    pub fn adopt(&mut self, lines: &Lines) {
        for m in &mut self.members {
            let now = lines.now(&m.account, &m.identity);
            if now != m.identity {
                self.past.push(Signer { account: m.account, ed25519: m.identity.ed25519 });
                m.identity = now;
            }
        }
        // (The oldest go first.)
        let over = self.past.len().saturating_sub(MAX_PEOPLE);
        self.past.drain(..over);
    }

    /// Who stops administrating keeps the identity it had: [`TeamDoc::rotate`] goes with it.
    pub fn set_role(&mut self, account: Uuid, role: TeamRole, team: &Identity, keys: &TeamKeys) -> Result<(), TeamError> {
        let m = self.member(&account).ok_or(TeamError::Malformed("not in the team"))?;
        let identity = m.identity;
        if role != TeamRole::Admin && !self.admins().any(|m| m.account != account) {
            return Err(TeamError::NoAdmin);
        }
        self.put_member(account, &identity, role, team, keys).map_err(|_| TeamError::Malformed("a member's key"))
    }

    /// Out of the team and of every notebook. New keys ([`TeamDoc::rekey`], or [`TeamDoc::rotate`] if it administrated)
    /// go with it.
    pub fn remove(&mut self, account: Uuid) -> Result<(), TeamError> {
        if !self.admins().any(|m| m.account != account) {
            return Err(TeamError::NoAdmin);
        }
        if let Some(i) = self.members.iter().position(|m| m.account == account) {
            let m = self.members.remove(i);
            self.gone.push(Signer { account, ed25519: m.identity.ed25519 });
            for b in &mut self.books {
                b.people.retain(|(a, _)| *a != account);
            }
        }
        Ok(())
    }

    pub fn set_about(&mut self, keys: &TeamKeys, name: &str, icon: &str) -> Result<(), KeyError> {
        self.about = seal_about(keys, self.team, name, icon)?;
        Ok(())
    }

    pub fn set_book(&mut self, notebook: Uuid, access: Access, mut people: Vec<(Uuid, Role)>) {
        people.retain(|(a, _)| self.member(a).is_some());
        self.books.retain(|b| b.notebook != notebook);
        if access != Access::Team || !people.is_empty() {
            self.books.push(TeamBook { notebook, access, people });
        }
    }

    /// A new team key, sealed to who is in it now.
    pub fn rekey(&mut self, team: &Identity, keys: &TeamKeys) -> Result<TeamKeys, KeyError> {
        let (name, icon) = self.about(keys)?;
        let mut all = keys.clone();
        all.0.insert(0, crypto::random::<32>());
        all.0.truncate(MAX_FORMER);
        let with = TeamKeys::sub(&all.0[0], b"older", self.team);
        self.older_keys = all.0[1..].iter().map(|k| ByteBuf::from(crypto::wrap(&with, &older_key_ad(self.team), &k[..]))).collect();
        self.set_about(&all, &name, &icon)?;
        for m in self.members.clone() {
            self.put_member(m.account, &m.identity, m.role, team, &all)?;
        }
        Ok(all)
    }

    /// A new identity and a new key: somebody stopped administrating. The old identity signs this document.
    pub fn rotate(&mut self, team: &TeamSecrets) -> Result<TeamSecrets, KeyError> {
        let new = Identity::generate();
        let with = former_key(&new);
        let old = team.all.iter().map(|(owner, i)| (*owner, i));
        self.former = old.take(MAX_FORMER).map(|(owner, i)| Former { owner, identity: i.public(), secret: crypto::wrap(&with, &former_ad(self.team, owner), &i.secrets()[..]) }).collect();
        self.owner = Uuid::new_v4();
        self.identity = new.public();
        let keys = self.rekey(&new, &team.keys)?;
        let mut all = vec![(self.owner, new)];
        for (owner, i) in team.all.iter().take(MAX_FORMER) {
            all.push((*owner, Identity::from_secrets(&i.secrets()[..], &i.public())?));
        }
        Ok(TeamSecrets { keys, all })
    }

    // ------------------------------------------------------------ reading it

    /// The team's keys, for one of its members.
    pub fn keys(&self, account: &Uuid, me: &X25519Pair) -> Result<TeamKeys, KeyError> {
        let m = self.member(account).ok_or(KeyError::Malformed)?;
        let ad = sealed_to_ad(self.team, self.owner, *account, &m.identity);
        let k: [u8; 32] = crypto::hpke_open(me, KEY_INFO, &ad, &m.key)?.as_slice().try_into().map_err(|_| KeyError::Malformed)?;
        let mut all = vec![Zeroizing::new(k)];
        let with = TeamKeys::sub(&k, b"older", self.team);
        for w in &self.older_keys {
            all.push(crypto::unwrap32(&with, &older_key_ad(self.team), w)?);
        }
        Ok(TeamKeys(all))
    }

    /// The name and the icon.
    pub fn about(&self, keys: &TeamKeys) -> Result<(String, String), KeyError> {
        let plain = crypto::unwrap(&TeamKeys::sub(&keys.0[0], b"about", self.team), self.team.as_bytes(), &self.about, ABOUT_LEN)?;
        let name = names::unpack(&plain)?;
        let icon = names::unpack(&plain[2 + name.len()..])?;
        Ok((name, icon))
    }

    /// What an admin holds: the team's identities and its keys.
    pub fn open(&self, account: &Uuid, me: &X25519Pair) -> Result<TeamSecrets, KeyError> {
        let m = self.member(account).ok_or(KeyError::Malformed)?;
        let sealed = m.secret.as_ref().ok_or(KeyError::Malformed)?;
        let plain = crypto::hpke_open(me, IDENTITY_INFO, &sealed_to_ad(self.team, self.owner, *account, &m.identity), sealed)?;
        let now = Identity::from_secrets(&plain, &self.identity)?;
        let with = former_key(&now);
        let mut all = vec![(self.owner, now)];
        for f in &self.former {
            let plain = crypto::unwrap(&with, &former_ad(self.team, f.owner), &f.secret, 64)?;
            all.push((f.owner, Identity::from_secrets(&plain, &f.identity)?));
        }
        Ok(TeamSecrets { keys: self.keys(account, me)?, all })
    }

    // ------------------------------------------------------------ signing and checking

    fn check_shape(&self) -> Result<(), TeamError> {
        use TeamError::Malformed as M;
        if self.version == 0 {
            return Err(M("version 0"));
        }
        if self.members.len() > MAX_PEOPLE || self.books.len() > MAX_BOOKS || self.former.len() > MAX_FORMER || self.older_keys.len() > MAX_FORMER || self.past.len() > MAX_PEOPLE {
            return Err(M("size"));
        }
        let mut seen = HashSet::new();
        for m in &self.members {
            if !seen.insert(m.account) {
                return Err(M("member twice"));
            }
            if m.key.len() != SEALED_KEY || m.secret.is_some() != (m.role == TeamRole::Admin) || m.secret.as_ref().is_some_and(|s| s.len() != SEALED_IDENTITY) {
                return Err(M("a member's keys"));
            }
        }
        if self.admins().next().is_none() {
            return Err(TeamError::NoAdmin);
        }
        if self.gone.iter().any(|g| seen.contains(&g.account)) {
            return Err(M("in the team and out of it"));
        }
        if self.about.len() != SEALED_ABOUT || self.former.iter().any(|f| f.owner == self.owner || f.identity == self.identity || f.secret.len() != 64 + WRAP_OVERHEAD) || self.older_keys.iter().any(|k| k.len() != 32 + WRAP_OVERHEAD) {
            return Err(M("keys"));
        }
        let mut books = HashSet::new();
        for b in &self.books {
            let mut who = HashSet::new();
            if !books.insert(b.notebook) || !b.people.iter().all(|(a, r)| who.insert(*a) && *r != Role::Owner && seen.contains(a)) {
                return Err(M("a notebook's people"));
            }
        }
        Ok(())
    }

    /// Sign with the team's identity (for a new one, the identity before it).
    pub fn sign(&self, signer: Uuid, identity: &Identity) -> Vec<u8> {
        let body = to_cbor(self);
        let sig = identity.ed25519.sign(DOC_CTX, &body).to_vec();
        to_cbor(&Signed { body, signer, sig })
    }

    /// Parse without trusting it.
    pub fn peek(signed: &[u8]) -> Result<(Uuid, TeamDoc), TeamError> {
        let s: Signed = from_cbor(signed, MAX_TEAM).map_err(|_| TeamError::Malformed("cbor"))?;
        let d: TeamDoc = from_cbor(&s.body, MAX_TEAM).map_err(|_| TeamError::Malformed("cbor"))?;
        d.check_shape()?;
        Ok((s.signer, d))
    }

    /// Check a signed document of `team`, as [`crate::roster::Roster::verify`] does a roster: `pin` is the identity this
    /// device knows (`None`: the first time, whoever signs is trusted), and `handovers` the documents where it changed,
    /// oldest first. Returns the pin to keep.
    pub fn verify(signed: &[u8], team: Uuid, pin: Option<&OwnerPin>, handovers: &[Vec<u8>]) -> Result<(TeamDoc, OwnerPin), TeamError> {
        let (signer, doc) = TeamDoc::peek(signed)?;
        if doc.team != team {
            return Err(TeamError::WrongTeam);
        }
        let mut pin = match pin {
            Some(p) => p.clone(),
            None => {
                let s = doc.signer(&signer).ok_or(TeamError::BadSigner)?;
                OwnerPin { account: s.account, ed25519: s.ed25519, version: 0, handed_by: None }
            }
        };
        for h in handovers {
            let (by, d) = TeamDoc::peek(h)?;
            if d.team == team && d.version > pin.version && d.version < doc.version && by == pin.account && d.owner != pin.account {
                check(h, &Signer { account: pin.account, ed25519: pin.ed25519 })?;
                pin = pin_after(&pin, &d);
            }
        }
        if doc.version < pin.version {
            return Err(TeamError::Rollback { seen: pin.version, got: doc.version });
        }
        let known = Signer { account: pin.account, ed25519: pin.ed25519 };
        if doc.version == pin.version {
            // The one already accepted, again.
            check(signed, pin.handed_by.as_ref().unwrap_or(&known))?;
            return if doc.owner == pin.account { Ok((doc, pin)) } else { Err(TeamError::BadSigner) };
        }
        check(signed, &known)?;
        if doc.owner == pin.account && doc.identity.ed25519 != pin.ed25519 {
            return Err(TeamError::BadSigner);
        }
        let pin = pin_after(&pin, &doc);
        Ok((doc, pin))
    }

    /// What to expect of the roster of one of its notebooks, signed by `signer` for `owner` as version `version`: `None` if
    /// they are not the team's nor one of its people's who handed it over. `is`: whether it is signed with a key (one of
    /// them may have had several).
    pub fn roster_pin(&self, signer: Uuid, owner: Uuid, version: u64, is: impl Fn(&[u8; 32]) -> bool) -> Option<OwnerPin> {
        let o = self.signer(&owner)?;
        if signer == owner {
            return Some(OwnerPin { account: owner, ed25519: o.ed25519, version: 0, handed_by: None });
        }
        let people = self.members.iter().map(|m| Signer { account: m.account, ed25519: m.identity.ed25519 }).chain(self.gone.iter().chain(&self.past).cloned());
        let by = self.signer(&signer).or_else(|| people.into_iter().find(|p| p.account == signer && is(&p.ed25519)))?;
        Some(OwnerPin { account: owner, ed25519: o.ed25519, version, handed_by: Some(by) })
    }
}

fn check(signed: &[u8], by: &Signer) -> Result<(), TeamError> {
    let s: Signed = from_cbor(signed, MAX_TEAM).map_err(|_| TeamError::Malformed("cbor"))?;
    if s.signer != by.account {
        return Err(TeamError::BadSigner);
    }
    crypto::verify(&by.ed25519, DOC_CTX, &s.body, &s.sig).map_err(|_| TeamError::BadSignature)
}

fn pin_after(pin: &OwnerPin, d: &TeamDoc) -> OwnerPin {
    let handed_by = (d.owner != pin.account).then(|| Signer { account: pin.account, ed25519: pin.ed25519 });
    OwnerPin { account: d.owner, ed25519: d.identity.ed25519, version: d.version, handed_by }
}

/// What an admin opens of the document.
pub struct TeamSecrets {
    pub keys: TeamKeys,
    /// The identity of now first, then the former ones.
    all: Vec<(Uuid, Identity)>,
}

impl std::fmt::Debug for TeamSecrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TeamSecrets(..)")
    }
}

impl TeamSecrets {
    pub fn identity(&self) -> &Identity {
        &self.all[0].1
    }

    /// The identity that owns a roster.
    pub fn identity_of(&self, owner: &Uuid) -> Option<&Identity> {
        self.all.iter().find(|(o, _)| o == owner).map(|(_, i)| i)
    }

    /// After a [`TeamDoc::rekey`].
    pub fn set_keys(&mut self, keys: TeamKeys) {
        self.keys = keys;
    }
}

// ------------------------------------------------------------------ invitations

/// An invitation to a team, signed by its identity. The secret and the card are those of [`crate::invite`], with the team
/// in the notebook's place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamInvite {
    pub id: Uuid,
    pub team: Uuid,
    /// The team's identity of the moment ([`TeamDoc::owner`]).
    pub owner: Uuid,
    pub role: TeamRole,
    pub expires_ms: i64,
}

impl TeamInvite {
    pub fn sign(&self, identity: &Identity) -> Vec<u8> {
        let body = crate::wire::encode(self);
        let sig = identity.ed25519.sign(INVITE_CTX, &body).to_vec();
        crate::wire::encode(&SignedBody { body, sig })
    }

    /// Read without trusting it.
    pub fn peek(signed: &[u8]) -> Result<TeamInvite, KeyError> {
        Ok(open_body(signed)?.1)
    }

    pub fn verify(signed: &[u8], team: &[u8; 32]) -> Result<TeamInvite, KeyError> {
        let (s, i): (_, TeamInvite) = open_body(signed)?;
        crypto::verify(team, INVITE_CTX, &s.body, &s.sig)?;
        Ok(i)
    }
}

/// The name and the icon of a team go together in the card.
pub fn card(name: &str, icon: &str, from: &str) -> Card {
    Card { notebook: format!("{icon}\n{name}"), from: from.into() }
}

/// (name, icon) of [`card`].
pub fn read_card(c: &Card) -> (&str, &str) {
    c.notebook.split_once('\n').map_or((c.notebook.as_str(), ""), |(i, n)| (n, i))
}

/// «Yes», from the account that comes into the team.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamAcceptance {
    pub invite: Uuid,
    pub team: Uuid,
    pub account: Uuid,
    pub identity: IdentityPublic,
    /// The team's identity it saw.
    pub owner: Signer,
    pub at_ms: i64,
    #[serde(with = "serde_bytes")]
    mac: [u8; 32],
}

impl TeamAcceptance {
    fn mac_of(&self, secret: &Secret) -> [u8; 32] {
        let blank = TeamAcceptance { mac: [0; 32], ..self.clone() };
        crypto::hmac(&secret.key(b"team-accept", self.invite, self.team), &crate::wire::encode(&blank))
    }

    pub fn sign(invite: &TeamInvite, team: &[u8; 32], secret: &Secret, account: Uuid, identity: &Identity, now_ms: i64) -> Vec<u8> {
        let mut a = TeamAcceptance {
            invite: invite.id,
            team: invite.team,
            account,
            identity: identity.public(),
            owner: Signer { account: invite.owner, ed25519: *team },
            at_ms: now_ms,
            mac: [0; 32],
        };
        a.mac = a.mac_of(secret);
        let body = crate::wire::encode(&a);
        let sig = identity.ed25519.sign(ACCEPT_CTX, &body).to_vec();
        crate::wire::encode(&SignedBody { body, sig })
    }

    /// Signed by the identity it names: all the server can check.
    pub fn peek(signed: &[u8]) -> Result<TeamAcceptance, KeyError> {
        let (s, a): (_, TeamAcceptance) = open_body(signed)?;
        crypto::verify(&a.identity.ed25519, ACCEPT_CTX, &s.body, &s.sig)?;
        Ok(a)
    }

    /// Everything an admin checks before it lets the account into `doc`.
    pub fn verify(signed: &[u8], invite: &TeamInvite, secret: &Secret, doc: &TeamDoc, lines: &Lines) -> Result<TeamAcceptance, Refused> {
        let a = TeamAcceptance::peek(signed).map_err(|_| Refused::Bad)?;
        let same = a.invite == invite.id && a.team == invite.team && invite.team == doc.team && invite.owner == doc.owner;
        if !same || a.owner != (Signer { account: doc.owner, ed25519: doc.identity.ed25519 }) || !crypto::ct_eq(&a.mac, &a.mac_of(secret)) {
            return Err(Refused::Bad);
        }
        if a.at_ms > invite.expires_ms {
            return Err(Refused::Expired);
        }
        if doc.members.iter().any(|m| m.invites.contains(&invite.id) || m.account == a.account) {
            return Err(Refused::Used);
        }
        // An account keeps the identity it was first in with, or one that came after it.
        let same = |g: &Signer| g.ed25519 == a.identity.ed25519 || lines.after(&a.account, &g.ed25519).any(|i| *i == a.identity);
        if doc.gone.iter().any(|g| g.account == a.account && !same(g)) {
            return Err(Refused::Bad);
        }
        Ok(a)
    }
}

/// Somebody of the team chose their password for one of its notebooks: the public half of their member key, for an admin to
/// let them in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub notebook: Uuid,
    pub account: Uuid,
    #[serde(with = "serde_bytes")]
    pub member_key: [u8; 32],
}

impl Ask {
    pub fn sign(&self, identity: &Identity) -> Vec<u8> {
        let body = crate::wire::encode(self);
        let sig = identity.ed25519.sign(ASK_CTX, &body).to_vec();
        crate::wire::encode(&SignedBody { body, sig })
    }

    pub fn verify(signed: &[u8], who: &[u8; 32]) -> Result<Ask, KeyError> {
        let (s, a): (_, Ask) = open_body(signed)?;
        crypto::verify(who, ASK_CTX, &s.body, &s.sig)?;
        Ok(a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invite::LASTS_MS;

    struct Person(Uuid, Identity);

    impl Person {
        fn new() -> Person {
            Person(Uuid::new_v4(), Identity::generate())
        }

        fn x(&self) -> &X25519Pair {
            &self.1.x25519
        }

        fn joins(&self, d: &mut TeamDoc, s: &TeamSecrets, role: TeamRole) {
            let (inv, secret) = (TeamInvite { id: Uuid::new_v4(), team: d.team, owner: d.owner, role, expires_ms: LASTS_MS }, Secret::generate());
            let team = d.identity.ed25519;
            let inv = TeamInvite::verify(&inv.sign(s.identity()), &team).unwrap();
            let yes = TeamAcceptance::sign(&inv, &team, &secret, self.0, &self.1, 5);
            assert_eq!(TeamAcceptance::verify(&yes, &inv, &Secret::generate(), d, &Lines::default()), Err(Refused::Bad), "without the secret");
            let a = TeamAcceptance::verify(&yes, &inv, &secret, d, &Lines::default()).unwrap();
            d.admit(&a, inv.role, s.identity(), &s.keys).unwrap();
            assert_eq!(TeamAcceptance::verify(&yes, &inv, &secret, d, &Lines::default()), Err(Refused::Used));
        }
    }

    fn team() -> (Person, TeamDoc, TeamSecrets) {
        let ana = Person::new();
        let (d, ..) = TeamDoc::new(ana.0, &ana.1.public(), "Estudio", "🌿").unwrap();
        let s = d.open(&ana.0, ana.x()).unwrap();
        (ana, d, s)
    }

    #[test]
    fn a_team_is_made_and_read_by_its_people() {
        let (_, d, s) = team();
        let (bea, caro) = (Person::new(), Person::new());
        let mut n = d.next();
        bea.joins(&mut n, &s, TeamRole::Admin);
        caro.joins(&mut n, &s, TeamRole::Reader);
        let first = d.sign(d.owner, s.identity());
        let (_, pin) = TeamDoc::verify(&first, d.team, None, &[]).unwrap();
        let (n, pin) = TeamDoc::verify(&n.sign(d.owner, s.identity()), d.team, Some(&pin), &[]).unwrap();
        assert_eq!((pin.version, pin.account), (2, d.owner));
        assert_eq!(n.about(&n.keys(&caro.0, &caro.1.x25519).unwrap()).unwrap(), ("Estudio".into(), "🌿".into()));
        assert!(n.open(&caro.0, caro.x()).is_err(), "a reader has no identity of the team");
        assert_eq!(n.open(&bea.0, bea.x()).unwrap().identity().public(), d.identity);
        assert!(n.keys(&caro.0, &bea.1.x25519).is_err());
        let nb = Uuid::new_v4();
        let name = s.keys.seal_name(d.team, nb, "Clientes");
        let keys = n.keys(&caro.0, &caro.1.x25519).unwrap();
        assert_eq!(keys.open_name(d.team, nb, &name).unwrap(), "Clientes");
        assert!(keys.open_name(d.team, Uuid::new_v4(), &name).is_err());
        let one = seal_name_to(d.team, nb, bea.0, &bea.1.public(), "Clientes").unwrap();
        assert_eq!(open_name_to(d.team, nb, bea.0, &bea.1.x25519, &one).unwrap(), "Clientes");
        assert!(valid_name_len(name.len()) && valid_name_len(one.len()) && !valid_name_len(100));
    }

    #[test]
    fn an_old_a_forged_and_another_teams_document_are_refused() {
        let (_, d, s) = team();
        let old = d.sign(d.owner, s.identity());
        let new = d.next().sign(d.owner, s.identity());
        let (_, pin) = TeamDoc::verify(&new, d.team, None, &[]).unwrap();
        assert_eq!(TeamDoc::verify(&old, d.team, Some(&pin), &[]), Err(TeamError::Rollback { seen: 2, got: 1 }));
        assert!(TeamDoc::verify(&new, d.team, Some(&pin), &[]).is_ok(), "the same again");
        let mallory = Identity::generate();
        assert_eq!(TeamDoc::verify(&d.next().next().sign(d.owner, &mallory), d.team, Some(&pin), &[]), Err(TeamError::BadSignature));
        assert_eq!(TeamDoc::verify(&d.next().next().sign(Uuid::new_v4(), &mallory), d.team, Some(&pin), &[]), Err(TeamError::BadSigner));
        // With its own identity in it, too.
        let forged = TeamDoc { identity: mallory.public(), ..d.next().next() };
        assert!(TeamDoc::verify(&forged.sign(d.owner, &mallory), d.team, Some(&pin), &[]).is_err());
        assert_eq!(TeamDoc::verify(&new, Uuid::new_v4(), Some(&pin), &[]), Err(TeamError::WrongTeam));
    }

    #[test]
    fn somebody_always_administrates_it() {
        let (ana, mut d, s) = team();
        let bea = Person::new();
        bea.joins(&mut d, &s, TeamRole::Editor);
        assert_eq!(d.clone().remove(ana.0), Err(TeamError::NoAdmin));
        assert_eq!(d.set_role(ana.0, TeamRole::Editor, s.identity(), &s.keys), Err(TeamError::NoAdmin));
        let mut none = d.next();
        none.members.retain(|m| m.account != ana.0);
        assert_eq!(TeamDoc::peek(&none.sign(d.owner, s.identity())), Err(TeamError::NoAdmin));
        d.set_role(bea.0, TeamRole::Admin, s.identity(), &s.keys).unwrap();
        d.remove(ana.0).unwrap();
        TeamDoc::peek(&d.sign(d.owner, s.identity())).unwrap();
    }

    #[test]
    fn who_administrated_opens_nothing_after_it_goes() {
        let (ana, mut d, s) = team();
        let (bea, caro) = (Person::new(), Person::new());
        bea.joins(&mut d, &s, TeamRole::Admin);
        caro.joins(&mut d, &s, TeamRole::Admin);
        let nb = Uuid::new_v4();
        let name = s.keys.seal_name(d.team, nb, "Clientes");
        let (_, pin) = TeamDoc::verify(&d.sign(d.owner, s.identity()), d.team, None, &[]).unwrap();
        // Bea goes, and then Caro stops administrating.
        let mut two = d.next();
        two.remove(bea.0).unwrap();
        let s2 = two.rotate(&s).unwrap();
        let h2 = two.sign(d.owner, s.identity());
        let mut three = two.next();
        three.set_role(caro.0, TeamRole::Reader, s2.identity(), &s2.keys).unwrap();
        let s3 = three.rotate(&s2).unwrap();
        let h3 = three.sign(two.owner, s2.identity());
        let four = three.next().sign(three.owner, s3.identity());
        // Who was away follows both.
        let (now, last) = TeamDoc::verify(&four, d.team, Some(&pin), &[h2.clone(), h3.clone()]).unwrap();
        assert_eq!((last.account, last.version), (three.owner, 4));
        assert_eq!(TeamDoc::verify(&four, d.team, Some(&pin), &[h3.clone()]), Err(TeamError::BadSigner), "a link is missing");
        let (_, p2) = TeamDoc::verify(&h2, d.team, Some(&pin), &[]).unwrap();
        assert!(TeamDoc::verify(&h2, d.team, Some(&p2), &[]).is_ok(), "the handover again");
        // The old identity signs nothing more.
        assert_eq!(TeamDoc::verify(&TeamDoc { version: 9, ..d.clone() }.sign(d.owner, s.identity()), d.team, Some(&last), &[]), Err(TeamError::BadSigner));
        assert!(now.open(&caro.0, caro.x()).is_err() && now.keys(&bea.0, &bea.1.x25519).is_err());
        let o = now.open(&ana.0, ana.x()).unwrap();
        assert_eq!(o.identity_of(&d.owner).unwrap().public(), d.identity, "the former ones are still there");
        assert_eq!(now.keys(&caro.0, &caro.1.x25519).unwrap().open_name(d.team, nb, &name).unwrap(), "Clientes", "sealed two keys ago");
        // Rosters: signed by an identity of the team, or handed over by one of its people.
        let p = now.roster_pin(d.owner, three.owner, 7, |_| true).unwrap();
        assert_eq!((p.version, p.handed_by.unwrap().account), (7, d.owner));
        assert!(now.roster_pin(bea.0, three.owner, 7, |_| true).is_some() && now.roster_pin(Uuid::new_v4(), three.owner, 7, |_| true).is_none());
    }

    #[test]
    fn who_enters_a_notebook() {
        let (ana, mut d, s) = team();
        let (bea, caro) = (Person::new(), Person::new());
        bea.joins(&mut d, &s, TeamRole::Editor);
        caro.joins(&mut d, &s, TeamRole::Reader);
        let nb = Uuid::new_v4();
        let all = |d: &TeamDoc| [ana.0, bea.0, caro.0].map(|a| d.role_in(&nb, &a));
        assert_eq!(all(&d), [Some(Role::Editor), Some(Role::Editor), Some(Role::Reader)]);
        d.set_book(nb, Access::TeamRead, vec![(bea.0, Role::Editor), (Uuid::new_v4(), Role::Editor)]);
        assert_eq!(all(&d), [Some(Role::Reader), Some(Role::Editor), Some(Role::Reader)]);
        d.set_book(nb, Access::Listed, vec![(caro.0, Role::Editor)]);
        assert_eq!(all(&d), [None, None, Some(Role::Reader)], "never more than in the team");
        TeamDoc::peek(&d.sign(d.owner, s.identity())).unwrap();
        d.remove(caro.0).unwrap();
        assert_eq!(all(&d), [None; 3]);
        d.set_book(nb, Access::Team, vec![]);
        assert!(d.books.is_empty());
        let ask = Ask { notebook: nb, account: bea.0, member_key: [7; 32] };
        let signed = ask.sign(&bea.1);
        assert_eq!(Ask::verify(&signed, &bea.1.public().ed25519).unwrap(), ask);
        assert!(Ask::verify(&signed, &ana.1.public().ed25519).is_err());
    }
}
