//! Inviting someone to a notebook (C7; docs/FOLIO_CLOUD_CRIPTO.md, «Invitaciones»). Nobody is in the roster until
//! they accept, and only a device of the owner puts them there:
//!
//! 1. The owner makes an [`Invite`] (which notebook, which role, until when), signed with its identity, and a random
//!    **secret** the server never sees: it travels in the part of a link a browser does not send (after `#`) or sealed
//!    to the identity of the account invited. The **card** (the notebook's name, who invites) is sealed with it.
//! 2. Whoever accepts answers with an [`Acceptance`]: its identity (and its member key, if the notebook has a password)
//!    signed with that identity and with a MAC of the secret. So the server cannot put another identity in its place.
//! 3. A device of the owner checks both, adds the member with the role **it** signed, and seals the notebook's keys.
//!
//! An invitation is for one account, once: the roster remembers it ([`RosterMember::invite`]), so a server that keeps an
//! old acceptance cannot bring back somebody who was removed.

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::account::{AccountKey, Identity, IdentityPublic};
use crate::crypto::{self, KeyError, WRAP_OVERHEAD, X25519Pair};
use crate::renew::Lines;
use crate::roster::{Roster, Signer};
use crate::wire::Role;

const SALT: &[u8] = b"folio-cloud/invite/v1";
const INVITE_CTX: &[u8] = b"folio-cloud/invite-body/v1\0";
const ACCEPT_CTX: &[u8] = b"folio-cloud/invite-accept/v1\0";
const SECRET_INFO: &[u8] = b"folio-cloud/invite-secret/v1";
const CARD_LEN: usize = 1024;
/// A sealed card: always this long, so it does not say how long the names are.
pub const SEALED_CARD: usize = CARD_LEN + WRAP_OVERHEAD;
/// The owner's own copy of the secret ([`Secret::keep`]).
pub const KEPT_SECRET: usize = 32 + WRAP_OVERHEAD;
/// Most bytes of a signed invitation or acceptance.
pub const MAX_SIGNED: usize = 1024;
/// How long an invitation lasts.
pub const LASTS_MS: i64 = 7 * 86_400_000;

/// What opens an invitation. Never sent to the server.
#[derive(Clone)]
pub struct Secret(Zeroizing<[u8; 32]>);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

fn ids(invite: Uuid, notebook: Uuid) -> Vec<u8> {
    [invite.as_bytes().as_slice(), notebook.as_bytes()].concat()
}

impl Secret {
    pub fn generate() -> Secret {
        Secret(crypto::random::<32>())
    }

    /// As it goes in a link.
    pub fn text(&self) -> Zeroizing<String> {
        Zeroizing::new(crypto::b64url(&self.0[..]))
    }

    pub fn parse(s: &str) -> Option<Secret> {
        let b = Zeroizing::new(crypto::unb64url(s)?);
        Some(Secret(Zeroizing::new(b.as_slice().try_into().ok()?)))
    }

    pub(crate) fn key(&self, what: &[u8], invite: Uuid, notebook: Uuid) -> Zeroizing<[u8; 32]> {
        crypto::hkdf32(&self.0[..], SALT, &[what, invite.as_bytes(), notebook.as_bytes()])
    }

    /// For the account invited, whose identity the server gave.
    pub fn seal_to(&self, invite: Uuid, notebook: Uuid, account: Uuid, to: &IdentityPublic) -> Result<Vec<u8>, KeyError> {
        crypto::hpke_seal(&to.x25519, SECRET_INFO, &[ids(invite, notebook).as_slice(), account.as_bytes()].concat(), &self.0[..])
    }

    pub fn open_sealed(sealed: &[u8], me: &X25519Pair, invite: Uuid, notebook: Uuid, account: Uuid) -> Result<Secret, KeyError> {
        let b = crypto::hpke_open(me, SECRET_INFO, &[ids(invite, notebook).as_slice(), account.as_bytes()].concat(), sealed)?;
        Ok(Secret(Zeroizing::new(b.as_slice().try_into().map_err(|_| KeyError::Malformed)?)))
    }

    /// For the owner's other devices: any of them may finish the invitation.
    pub fn keep(&self, ak: &AccountKey, invite: Uuid, notebook: Uuid) -> Vec<u8> {
        crypto::wrap(&ak.invites_key(), &ids(invite, notebook), &self.0[..])
    }

    pub fn open_kept(kept: &[u8], ak: &AccountKey, invite: Uuid, notebook: Uuid) -> Result<Secret, KeyError> {
        Ok(Secret(ak.try_each(|ak| crypto::unwrap32(&ak.invites_key(), &ids(invite, notebook), kept))?))
    }
}

/// What the person invited reads before accepting. The server cannot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    /// The notebook's name.
    pub notebook: String,
    /// Who invites (its address).
    pub from: String,
}

fn cut(s: &str, most: usize) -> &str {
    let mut end = s.len().min(most);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

impl Card {
    pub fn seal(&self, secret: &Secret, invite: Uuid, notebook: Uuid) -> Vec<u8> {
        // Two texts, each with its length before it.
        let mut plain = Vec::with_capacity(CARD_LEN);
        for s in [cut(&self.notebook, 600), cut(&self.from, 400)] {
            plain.extend_from_slice(&(s.len() as u16).to_be_bytes());
            plain.extend_from_slice(s.as_bytes());
        }
        plain.resize(CARD_LEN, 0);
        crypto::wrap(&secret.key(b"card", invite, notebook), &ids(invite, notebook), &plain)
    }

    pub fn open(sealed: &[u8], secret: &Secret, invite: Uuid, notebook: Uuid) -> Result<Card, KeyError> {
        let plain = crypto::unwrap(&secret.key(b"card", invite, notebook), &ids(invite, notebook), sealed, CARD_LEN)?;
        let mut at = 0;
        let mut text = || {
            let n = u16::from_be_bytes(plain.get(at..at + 2)?.try_into().ok()?) as usize;
            let s = String::from_utf8(plain.get(at + 2..at + 2 + n)?.to_vec()).ok()?;
            at += 2 + n;
            Some(s)
        };
        let (notebook, from) = (text().ok_or(KeyError::Malformed)?, text().ok_or(KeyError::Malformed)?);
        Ok(Card { notebook, from })
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SignedBody {
    #[serde(with = "serde_bytes")]
    pub body: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub sig: Vec<u8>,
}

pub(crate) fn open_body<T: serde::de::DeserializeOwned>(signed: &[u8]) -> Result<(SignedBody, T), KeyError> {
    if signed.len() > MAX_SIGNED {
        return Err(KeyError::Malformed);
    }
    let s: SignedBody = crate::wire::decode(signed).map_err(|_| KeyError::Malformed)?;
    let t = crate::wire::decode(&s.body).map_err(|_| KeyError::Malformed)?;
    Ok((s, t))
}

/// An invitation, as its owner signs it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invite {
    pub id: Uuid,
    pub notebook: Uuid,
    /// Who invites: the notebook's owner.
    pub owner: Uuid,
    pub role: Role,
    pub expires_ms: i64,
}

impl Invite {
    pub fn sign(&self, identity: &Identity) -> Vec<u8> {
        let body = crate::wire::encode(self);
        let sig = identity.ed25519.sign(INVITE_CTX, &body).to_vec();
        crate::wire::encode(&SignedBody { body, sig })
    }

    /// Read without trusting it (the server, which checks it with the owner's key next).
    pub fn peek(signed: &[u8]) -> Result<Invite, KeyError> {
        Ok(open_body(signed)?.1)
    }

    pub fn verify(signed: &[u8], owner: &[u8; 32]) -> Result<Invite, KeyError> {
        let (s, i): (_, Invite) = open_body(signed)?;
        crypto::verify(owner, INVITE_CTX, &s.body, &s.sig)?;
        // Nobody is invited to own a notebook: that is a handover.
        if i.role == Role::Owner {
            return Err(KeyError::Malformed);
        }
        Ok(i)
    }
}

/// «Yes», from the account that comes in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Acceptance {
    pub invite: Uuid,
    pub notebook: Uuid,
    pub account: Uuid,
    pub identity: IdentityPublic,
    /// The public half of its member key, if the notebook has a password.
    #[serde(default, with = "serde_bytes")]
    pub member_key: Option<[u8; 32]>,
    /// Who it believes the owner is.
    pub owner: Signer,
    pub at_ms: i64,
    /// HMAC of all the above with the invitation's secret.
    #[serde(with = "serde_bytes")]
    mac: [u8; 32],
}

/// Why an acceptance does not bring anybody in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It does not check: tampered with, for another invitation, or its secret is another.
    Bad,
    /// The invitation was over when it was accepted.
    Expired,
    /// The invitation has been used already.
    Used,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Refused::Bad => "the acceptance does not check",
            Refused::Expired => "the invitation had expired",
            Refused::Used => "the invitation was used before",
        })
    }
}

impl std::error::Error for Refused {}

impl Acceptance {
    fn mac_of(&self, secret: &Secret) -> [u8; 32] {
        let blank = Acceptance { mac: [0; 32], ..self.clone() };
        crypto::hmac(&secret.key(b"accept", self.invite, self.notebook), &crate::wire::encode(&blank))
    }

    /// `owner`: who signed the invitation ([`Invite::verify`]).
    pub fn sign(invite: &Invite, owner: &[u8; 32], secret: &Secret, account: Uuid, identity: &Identity, member_key: Option<[u8; 32]>, now_ms: i64) -> Vec<u8> {
        let mut a = Acceptance {
            invite: invite.id,
            notebook: invite.notebook,
            account,
            identity: identity.public(),
            member_key,
            owner: Signer { account: invite.owner, ed25519: *owner },
            at_ms: now_ms,
            mac: [0; 32],
        };
        a.mac = a.mac_of(secret);
        let body = crate::wire::encode(&a);
        let sig = identity.ed25519.sign(ACCEPT_CTX, &body).to_vec();
        crate::wire::encode(&SignedBody { body, sig })
    }

    /// Signed by the identity it names. All the server can check; it does not have the secret.
    pub fn peek(signed: &[u8]) -> Result<Acceptance, KeyError> {
        let (s, a): (_, Acceptance) = open_body(signed)?;
        crypto::verify(&a.identity.ed25519, ACCEPT_CTX, &s.body, &s.sig)?;
        Ok(a)
    }

    /// Everything the owner checks before it adds the account to `roster`.
    pub fn verify(signed: &[u8], invite: &Invite, secret: &Secret, roster: &Roster, lines: &Lines) -> Result<Acceptance, Refused> {
        let a = Acceptance::peek(signed).map_err(|_| Refused::Bad)?;
        let owner = roster.member(&roster.owner).ok_or(Refused::Bad)?;
        let same = a.invite == invite.id && a.notebook == invite.notebook && invite.notebook == roster.notebook && invite.owner == roster.owner && a.account != roster.owner;
        if !same || a.owner != (Signer { account: roster.owner, ed25519: owner.identity.ed25519 }) || !crypto::ct_eq(&a.mac, &a.mac_of(secret)) || a.member_key.is_some() != roster.own_password {
            return Err(Refused::Bad);
        }
        if a.at_ms > invite.expires_ms {
            return Err(Refused::Expired);
        }
        if roster.members.iter().any(|m| m.invites.contains(&invite.id)) {
            return Err(Refused::Used);
        }
        // An account keeps the identity it was first in with, or one that came after it: what it wrote is checked against it.
        if roster.member(&a.account).is_some_and(|m| m.identity != a.identity && !lines.after(&a.account, &m.identity.ed25519).any(|i| *i == a.identity)) {
            return Err(Refused::Bad);
        }
        Ok(a)
    }
}

/// `<id>.<secret>`, what goes after `#` in a link.
pub fn link_part(invite: Uuid, secret: &Secret) -> Zeroizing<String> {
    Zeroizing::new(format!("{}.{}", invite.simple(), secret.text().as_str()))
}

pub fn parse_link_part(s: &str) -> Option<(Uuid, Secret)> {
    let (id, secret) = s.trim().split_once('.')?;
    Some((Uuid::try_parse(id).ok()?, Secret::parse(secret)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roster::NotebookKey;
    use proptest::prelude::*;

    struct Case {
        owner: Identity,
        guest: Identity,
        roster: Roster,
        invite: Invite,
        secret: Secret,
        guest_id: Uuid,
    }

    fn case(own_password: bool) -> Case {
        let (nb, a, b) = (Uuid::from_bytes([1; 16]), Uuid::from_bytes([2; 16]), Uuid::from_bytes([3; 16]));
        let (owner, guest) = (Identity::generate(), Identity::generate());
        let mk = own_password.then(|| X25519Pair::generate().public());
        let roster = Roster::new(nb, a, owner.public(), mk, &NotebookKey::generate());
        let invite = Invite { id: Uuid::from_bytes([4; 16]), notebook: nb, owner: a, role: Role::Editor, expires_ms: 1000 };
        Case { owner, guest, roster, invite, secret: Secret::generate(), guest_id: b }
    }

    impl Case {
        fn yes(&self, secret: &Secret, who: &Identity, mk: Option<[u8; 32]>, at: i64) -> Vec<u8> {
            Acceptance::sign(&self.invite, &self.owner.public().ed25519, secret, self.guest_id, who, mk, at)
        }
        fn check(&self, signed: &[u8]) -> Result<Acceptance, Refused> {
            Acceptance::verify(signed, &self.invite, &self.secret, &self.roster, &Lines::default())
        }
    }

    #[test]
    fn an_invitation_brings_in_who_accepts_it() {
        let c = case(false);
        let signed = c.invite.sign(&c.owner);
        assert!(signed.len() <= MAX_SIGNED);
        assert_eq!(Invite::verify(&signed, &c.owner.public().ed25519).unwrap(), c.invite);
        assert!(Invite::verify(&signed, &c.guest.public().ed25519).is_err(), "only the owner invites");
        let yes = c.yes(&c.secret, &c.guest, None, 1000);
        assert!(yes.len() <= MAX_SIGNED);
        assert_eq!(c.check(&yes).unwrap().identity, c.guest.public());
        assert!(Invite::verify(&Invite { role: Role::Owner, ..c.invite.clone() }.sign(&c.owner), &c.owner.public().ed25519).is_err());
    }

    #[test]
    fn nobody_else_gets_in() {
        let c = case(false);
        // The server, which does not have the secret, with an identity of its own.
        assert_eq!(c.check(&c.yes(&Secret::generate(), &Identity::generate(), None, 1)).unwrap_err(), Refused::Bad);
        // Late, for another owner, or without the member key a password needs.
        assert_eq!(c.check(&c.yes(&c.secret, &c.guest, None, 1001)).unwrap_err(), Refused::Expired);
        let other = Acceptance::sign(&c.invite, &c.guest.public().ed25519, &c.secret, c.guest_id, &c.guest, None, 1);
        assert_eq!(c.check(&other).unwrap_err(), Refused::Bad);
        assert_eq!(case(true).check(&c.yes(&c.secret, &c.guest, None, 1)).unwrap_err(), Refused::Bad);
        let locked = case(true);
        assert!(locked.check(&locked.yes(&locked.secret, &locked.guest, Some([9; 32]), 1)).is_ok());
        assert_eq!(locked.check(&locked.yes(&locked.secret, &locked.guest, None, 1)).unwrap_err(), Refused::Bad);
        // One byte changed anywhere.
        let yes = c.yes(&c.secret, &c.guest, None, 1);
        for i in 0..yes.len() {
            let mut bad = yes.clone();
            bad[i] ^= 1;
            assert!(c.check(&bad).is_err(), "byte {i}");
        }
    }

    #[test]
    fn an_old_acceptance_does_not_bring_back_who_was_removed() {
        let mut c = case(false);
        let yes = c.yes(&c.secret, &c.guest, None, 1);
        let a = c.check(&yes).unwrap();
        c.roster.admit(&a, c.invite.role);
        assert_eq!(c.roster.member(&c.guest_id).unwrap().role_now(&c.roster), Some(Role::Editor));
        assert_eq!(c.check(&yes).unwrap_err(), Refused::Used);
        c.roster.rotate(&NotebookKey::generate(), 5, &[c.guest_id]);
        assert_eq!(c.check(&yes).unwrap_err(), Refused::Used);
        // The same secret with another account does not work either.
        c.guest_id = Uuid::from_bytes([8; 16]);
        assert_eq!(c.check(&c.yes(&c.secret, &Identity::generate(), None, 1)).unwrap_err(), Refused::Used);
        // Invited again, it comes back; and the first invitation stays used.
        c.guest_id = a.account;
        let old = std::mem::replace(&mut c.invite.id, Uuid::from_bytes([5; 16]));
        let again = c.check(&c.yes(&c.secret, &c.guest, None, 1)).unwrap();
        c.roster.admit(&again, Role::Reader);
        assert_eq!(c.roster.member(&c.guest_id).unwrap().role_now(&c.roster), Some(Role::Reader));
        c.invite.id = old;
        assert_eq!(c.check(&yes).unwrap_err(), Refused::Used);
    }

    #[test]
    fn the_secret_and_the_card() {
        let c = case(false);
        let (id, nb) = (c.invite.id, c.invite.notebook);
        let card = Card { notebook: "Cometa ñ".into(), from: "ana@ejemplo.es".into() };
        let s = card.seal(&c.secret, id, nb);
        assert_eq!(s.len(), SEALED_CARD);
        assert_eq!(Card::open(&s, &c.secret, id, nb).unwrap(), card);
        assert!(Card::open(&s, &Secret::generate(), id, nb).is_err());
        assert!(Card::open(&s, &c.secret, nb, id).is_err());
        let long = Card { notebook: "ñ".repeat(900), from: "x".repeat(900) };
        let got = Card::open(&long.seal(&c.secret, id, nb), &c.secret, id, nb).unwrap();
        assert!(got.notebook.len() == 600 && got.from.len() == 400);
        // By link, sealed to an account, and kept by the owner.
        let (i2, s2) = parse_link_part(&link_part(id, &c.secret)).unwrap();
        assert!(i2 == id && s2.0 == c.secret.0);
        assert!(parse_link_part("x").is_none() && parse_link_part(&format!("{}.AAAA", id.simple())).is_none());
        let to = c.secret.seal_to(id, nb, c.guest_id, &c.guest.public()).unwrap();
        assert!(Secret::open_sealed(&to, &c.guest.x25519, id, nb, c.guest_id).unwrap().0 == c.secret.0);
        assert!(Secret::open_sealed(&to, &c.owner.x25519, id, nb, c.guest_id).is_err());
        let ak = AccountKey::generate();
        let kept = c.secret.keep(&ak, id, nb);
        assert_eq!(kept.len(), KEPT_SECRET);
        assert!(Secret::open_kept(&kept, &ak, id, nb).unwrap().0 == c.secret.0);
        assert!(Secret::open_kept(&kept, &AccountKey::generate(), id, nb).is_err());
    }

    proptest! {
        #[test]
        fn never_panics(b in proptest::collection::vec(any::<u8>(), 0..1200), s in "\\PC{0,80}") {
            let _ = Invite::peek(&b);
            let _ = Acceptance::peek(&b);
            let _ = Card::open(&b, &Secret(Zeroizing::new([1; 32])), Uuid::nil(), Uuid::nil());
            let _ = parse_link_part(&s);
        }
    }
}
