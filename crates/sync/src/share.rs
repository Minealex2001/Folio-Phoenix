//! Sharing a notebook (C7; `folio_cloud_proto::invite`, docs/FOLIO_CLOUD_CRIPTO.md «Invitaciones»). Its owner
//! invites, by address or with a link; who is invited says yes; and any device of the owner, seeing that, signs the
//! roster that lets them in ([`Account::settle_sharing`]). The server decides nothing of it.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use folio_cloud_proto::account::{self as acct, Purpose, SlotKind};
use folio_cloud_proto::api::{AcceptInvite, AccountCard, EnvelopePut, InviteGot, InviteSent, Invites, OpaqueScope, People, PutInvite, PutInviteSecret, PutRoster, Slot};
use folio_cloud_proto::invite::{self, Acceptance, Card, Invite, Secret};
use folio_cloud_proto::recovery::RecoveryKey;
use folio_cloud_proto::renew::Lines;
use folio_cloud_proto::roster::{self, NotebookKey, OwnerPin, Recipient, Roster};
use folio_cloud_proto::wire::Role;
use folio_cloud_proto::{Uuid, opaque};
use folio_store::Store;

use crate::account::{Account, AccountError, opaque_register, url_escape};
use crate::rt;
use crate::secrets;
use crate::team::{Held, Lead};
use crate::transport::{Transport as _, http_status};

/// Somebody in the notebook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedWith {
    pub account: Uuid,
    /// `None`: the server does not say (an account being deleted).
    pub email: Option<String>,
    /// How they want to be called.
    pub name: Option<String>,
    pub role: Role,
    /// To compare with what that person's Folio shows of itself.
    pub fingerprint: String,
}

/// The name of `p`, if it said one that can be shown (the server is not trusted to have cleaned it).
pub(crate) fn named(p: &folio_cloud_proto::api::Person) -> Option<String> {
    folio_cloud_proto::api::tidy_name(p.name.as_deref()?).filter(|n| !n.is_empty())
}

/// An invitation that nobody has used yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub id: Uuid,
    /// `None`: for whoever has the link.
    pub email: Option<String>,
    pub role: Role,
    pub expires_ms: i64,
    /// `None`: made with another account key, or altered.
    pub link: Option<String>,
    /// Somebody said yes: the next [`Account::settle_sharing`] lets them in.
    pub accepted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sharing {
    /// The owner first. (A team that owns it is not somebody.)
    pub people: Vec<SharedWith>,
    /// Only for the owner.
    pub pending: Vec<Pending>,
    /// This account decides: it owns the notebook, or administrates the team that does.
    pub owned: bool,
    /// The team it is of, if this account is in it.
    pub team: Option<Uuid>,
}

/// An invitation to this account.
#[derive(Clone)]
pub struct Invitation {
    pub id: Uuid,
    pub notebook: Uuid,
    /// The notebook's name and who invites, as they wrote it.
    pub name: String,
    pub from: String,
    pub role: Role,
    pub expires_ms: i64,
    /// The notebook has a password: this account chooses its own to open it.
    pub own_password: bool,
    pub members: u32,
    pub bytes: u64,
    /// Accepted; the owner's Folio has to open to finish.
    pub waiting: bool,
    /// Of who invites, to compare.
    pub fingerprint: String,
    invite: Invite,
    owner: AccountCard,
    secret: Secret,
}

impl std::fmt::Debug for Invitation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Invitation").field("id", &self.id).field("notebook", &self.notebook).field("waiting", &self.waiting).finish_non_exhaustive()
    }
}

/// What [`Account::settle_sharing`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settled {
    pub came: Vec<Uuid>,
    pub left: Vec<Uuid>,
}

type Kept = Arc<Mutex<Store>>;

/// Tries when the notebook moves on in between.
const TRIES: u32 = 5;

/// `<server>/i#<id>.<secret>`: a browser never sends what goes after the `#`.
fn link_of(base: &str, id: Uuid, secret: &Secret) -> String {
    format!("{}/i#{}", base.trim_end_matches('/'), invite::link_part(id, secret).as_str())
}

/// The server and the invitation a link names.
pub fn read_link(link: &str) -> Option<(String, Uuid, Secret)> {
    let (base, part) = link.trim().split_once("/i#")?;
    let (id, secret) = invite::parse_link_part(part)?;
    (base.starts_with("https://") || base.starts_with("http://")).then(|| (base.to_string(), id, secret))
}

pub(crate) fn invite_error(e: anyhow::Error) -> anyhow::Error {
    match http_status(&e) {
        Some(404) => AccountError::InvitationGone.into(),
        Some(409) => AccountError::AlreadyMember.into(),
        _ => e,
    }
}

impl Account {
    /// What another person compares to know this account is who it says.
    pub fn fingerprint(&self) -> String {
        self.identity_public().fingerprint()
    }

    pub(crate) async fn people_of(&self, notebook: Uuid) -> Result<People> {
        self.t.cbor::<(), _>("GET", &format!("/notebooks/{notebook}/people"), None, true).await
    }

    /// Who is in `notebook`, by its signed roster, and its invitations. `store`: the copy here, which knows the owner.
    pub async fn sharing(&self, notebook: Uuid, store: Option<&Kept>) -> Result<Sharing> {
        let (r, _) = self.checked_roster(notebook, store).await?;
        let p = self.people_of(notebook).await?;
        let team = if r.owner == self.account { None } else { self.holds().await?.into_iter().find(|h| h.doc.signer(&r.owner).is_some()) };
        let lead = match &team {
            None => (r.owner == self.account).then(|| Lead::Mine(self.keys())),
            Some(h) => h.admin().is_ok().then(|| Lead::Team(h.clone())),
        };
        let mut people: Vec<SharedWith> = r
            .current_members()
            .filter(|m| !p.leaving.contains(&m.account) && (team.is_none() || m.account != r.owner))
            .filter_map(|m| {
                Some(SharedWith {
                    account: m.account,
                    email: p.people.iter().find(|x| x.account == m.account).map(|x| x.email.clone()),
                    name: p.people.iter().find(|x| x.account == m.account).and_then(named),
                    role: m.role_now(&r)?,
                    fingerprint: m.identity.fingerprint(),
                })
            })
            .collect();
        people.sort_by(|a, b| (a.role != Role::Owner, &a.email).cmp(&(b.role != Role::Owner, &b.email)));
        let pending = lead.iter().flat_map(|l| p.invites.iter().filter_map(|i| self.pending(notebook, l, &r.owner, i))).collect();
        Ok(Sharing { people, pending, owned: lead.is_some(), team: team.map(|h| h.doc.team) })
    }

    /// One of the owner's own invitations, or `None` if it did not sign it.
    fn pending(&self, notebook: Uuid, lead: &Lead, owner: &Uuid, i: &InviteSent) -> Option<Pending> {
        let v = self.own_invite(notebook, lead, owner, i)?;
        let link = Secret::open_kept(&i.kept, &lead.kept(owner).ok()?, i.id, notebook).ok().map(|s| link_of(&self.base, i.id, &s));
        Some(Pending { id: i.id, email: i.email.clone(), role: v.role, expires_ms: v.expires_ms, link, accepted: i.accepted.is_some() })
    }

    fn own_invite(&self, notebook: Uuid, lead: &Lead, owner: &Uuid, i: &InviteSent) -> Option<Invite> {
        Invite::verify(&i.invite, &lead.identity(owner).ok()?.ed25519.public()).ok().filter(|v| v.id == i.id && v.notebook == notebook && v.owner == *owner)
    }

    /// Invite `email` (the server writes to it), or whoever has the link if `None`, as an editor or a reader. `name`:
    /// the notebook's, for the invitation. Returns the link.
    pub async fn invite(&self, notebook: Uuid, name: &str, email: Option<&str>, role: Role) -> Result<String> {
        if role == Role::Owner {
            return Err(anyhow!("nobody is invited to own a notebook"));
        }
        let (r, _, lead) = self.lead_roster(notebook, None, None).await?;
        let (id, secret) = (Uuid::new_v4(), Secret::generate());
        let v = Invite { id, notebook, owner: r.owner, role, expires_ms: folio_log::now_ms() + invite::LASTS_MS };
        let email = email.map(crate::account::normalize);
        let sealed = match &email {
            None => None,
            Some(e) => match self.t.cbor::<(), AccountCard>("GET", &format!("/accounts/lookup?email={}", url_escape(e)), None, true).await {
                Ok(c) if c.account == self.account => return Err(AccountError::AlreadyMember.into()),
                Ok(c) => Some(secret.seal_to(id, notebook, c.account, &c.identity).map_err(|e| anyhow!("{e}"))?),
                // It is sealed to it when it has an account (`settle_sharing`).
                Err(e) if http_status(&e) == Some(404) => None,
                Err(e) => return Err(e),
            },
        };
        let req = PutInvite {
            invite: v.sign(lead.identity(&r.owner)?),
            card: Card { notebook: name.trim().into(), from: self.email.clone() }.seal(&secret, id, notebook),
            kept: secret.keep(&lead.kept(&r.owner)?, id, notebook),
            email,
            sealed,
        };
        self.t.cbor::<_, ()>("POST", &format!("/notebooks/{notebook}/invites"), Some(&req), true).await.map_err(|e| match http_status(&e) {
            Some(403) => AccountError::CannotInvite.into(),
            _ => invite_error(e),
        })?;
        folio_log::info("sync: invited to a notebook", &[("notebook", folio_log::text(notebook.to_string())), ("by_link", req.email.is_none().into())]);
        Ok(link_of(&self.base, id, &secret))
    }

    pub async fn withdraw_invite(&self, notebook: Uuid, invite: Uuid) -> Result<()> {
        self.t.cbor::<(), ()>("DELETE", &format!("/notebooks/{notebook}/invites/{invite}"), None, true).await
    }

    /// The invitations to this account. One whose secret has not come yet, or that does not check, is not shown.
    pub async fn invitations(&self) -> Result<Vec<Invitation>> {
        let all = self.t.cbor::<(), Invites>("GET", "/invites", None, true).await?.invites;
        Ok(all
            .into_iter()
            .filter_map(|g| {
                let sealed = g.sealed.as_deref()?;
                let secret = self.keys().pairs().find_map(|p| Secret::open_sealed(sealed, p, g.id, g.notebook, self.account).ok())?;
                let id = g.id;
                self.invitation(g, secret).inspect_err(|e| folio_log::warn("sync: an invitation does not check", &[("invite", folio_log::text(id.to_string())), ("error", folio_log::err(e))])).ok()
            })
            .collect())
    }

    /// The invitation of a link.
    pub async fn invitation_of(&self, link: &str) -> Result<Invitation> {
        let (_, id, secret) = read_link(link).ok_or(AccountError::BadInvitation)?;
        let g: InviteGot = self.t.cbor::<(), _>("GET", &format!("/invites/{id}"), None, true).await.map_err(invite_error)?;
        if g.id != id {
            return Err(AccountError::BadInvitation.into());
        }
        self.invitation(g, secret)
    }

    fn invitation(&self, g: InviteGot, secret: Secret) -> Result<Invitation> {
        let bad = |_| AccountError::BadInvitation;
        let v = Invite::verify(&g.invite, &g.owner.identity.ed25519).map_err(bad)?;
        if v.id != g.id || v.notebook != g.notebook || v.owner != g.owner.account {
            return Err(AccountError::BadInvitation.into());
        }
        let c = Card::open(&g.card, &secret, g.id, g.notebook).map_err(bad)?;
        Ok(Invitation {
            id: g.id,
            notebook: g.notebook,
            name: c.notebook,
            from: c.from,
            role: v.role,
            expires_ms: v.expires_ms,
            own_password: g.own_password,
            members: g.members,
            bytes: g.bytes,
            waiting: g.waiting,
            fingerprint: g.owner.identity.fingerprint(),
            invite: v,
            owner: g.owner,
            secret,
        })
    }

    /// Say yes. `password`: the one this account will open the notebook with, if the notebook has one
    /// ([`Invitation::own_password`]; each member has its own); `with_recovery` makes a recovery key for it, to show
    /// once. The notebook comes when a device of its owner sees it.
    pub async fn accept(&self, i: &Invitation, password: Option<&[u8]>, with_recovery: bool) -> Result<Option<RecoveryKey>> {
        let mut slots = Vec::new();
        let mut recovery = None;
        let mut member = None;
        if i.own_password {
            let pw = password.ok_or(AccountError::NeedsNotebookPassword)?;
            let (s, public, rk) = self.new_member_key(i.notebook, pw, with_recovery).await?;
            (slots, member, recovery) = (s, Some(public), rk);
        }
        self.up_to_date().await?;
        let ed = i.owner.identity.ed25519;
        let acceptance = Acceptance::sign(&i.invite, &ed, &i.secret, self.account, &self.keys().identity, member, folio_log::now_ms());
        self.t.cbor::<_, ()>("POST", &format!("/invites/{}/accept", i.id), Some(&AcceptInvite { acceptance, slots }), true).await.map_err(invite_error)?;
        // Whoever the server says owns it when this device joins, it has to come from this one.
        let pin = OwnerPin { account: i.owner.account, ed25519: ed, version: 0, handed_by: None };
        self.place.put(&secrets::invited_by(self.account, i.notebook), &serde_json::to_vec(&pin)?)?;
        folio_log::info("sync: invitation accepted", &[("notebook", folio_log::text(i.notebook.to_string()))]);
        Ok(recovery)
    }

    /// The password this account will open `notebook` with once it is let in: the slots for the server, the public half of
    /// the member key (this device keeps the other) and the recovery key.
    pub(crate) async fn new_member_key(&self, notebook: Uuid, password: &[u8], with_recovery: bool) -> Result<(Vec<Slot>, [u8; 32], Option<RecoveryKey>)> {
        let owner = opaque::owner_notebook(notebook, self.account);
        let ek = opaque_register(&self.t, OpaqueScope::Notebook(notebook), &owner, password, None).await?;
        let mk = roster::member_key_generate();
        let recovery = with_recovery.then(RecoveryKey::generate);
        let mut slots = vec![Slot { kind: SlotKind::Opaque, wrapped: acct::seal_opaque_slot(&ek, Purpose::MemberKey, &owner, mk.secret()) }];
        slots.extend(recovery.as_ref().map(|rk| Slot { kind: SlotKind::Recovery, wrapped: acct::seal_recovery_slot(rk, Purpose::MemberKey, &owner, mk.secret()) }));
        self.place.put(&secrets::member_key(self.account, notebook), mk.secret())?;
        Ok((slots, mk.public(), recovery))
    }

    /// Say no, or take back a yes nobody has answered.
    pub async fn decline(&self, i: &Invitation) -> Result<()> {
        self.t.cbor::<(), ()>("POST", &format!("/invites/{}/decline", i.id), None, true).await?;
        for k in [secrets::invited_by(self.account, i.notebook), secrets::member_key(self.account, i.notebook)] {
            self.place.secrets.delete(&k)?;
        }
        Ok(())
    }

    /// Leave a notebook of somebody else. It stops coming at once; the copy here is the caller's to keep or delete.
    pub async fn leave_notebook(&self, notebook: Uuid) -> Result<()> {
        self.t.cbor::<(), ()>("POST", &format!("/notebooks/{notebook}/leave"), None, true).await?;
        for k in [secrets::invited_by(self.account, notebook), secrets::member_key(self.account, notebook)] {
            self.place.secrets.delete(&k)?;
        }
        folio_log::info("sync: left a notebook", &[("notebook", folio_log::text(notebook.to_string()))]);
        Ok(())
    }

    /// Finish what waits for the owner of `notebook`: new keys without who left, the secret of an invitation for who
    /// has made an account since, and in with who said yes. Any device of the owner; again if it fails.
    pub async fn settle_sharing(&self, notebook: Uuid, store: Option<&Kept>) -> Result<Settled> {
        let (r, _, _, lines) = self.roster_of(notebook, store).await?;
        if r.owner != self.account {
            // In a team's notebook, what its document says too. Who decides nothing in it has nothing to finish.
            return match self.holds().await?.iter().find(|h| h.admin().is_ok() && h.doc.signer(&r.owner).is_some()) {
                Some(h) => self.align(h, notebook).await,
                None => Ok(Settled::default()),
            };
        }
        // Somebody in it has new keys (they took a device out): so has the notebook, or that device still opens it.
        if !r.outdated(&lines).is_empty() {
            self.lead_roster(notebook, store, None).await?;
        }
        let p = self.people_of(notebook).await?;
        let mut done = Settled::default();
        if !p.leaving.is_empty() {
            self.rotate_epoch(notebook, store, &p.leaving).await?;
            done.left = p.leaving.clone();
        }
        done.came = self.settle_guests(notebook, store, None, &p).await?;
        Ok(done)
    }

    /// The secret of an invitation for who has made an account since, and in with who said yes. `held`: the team it is of.
    pub(crate) async fn settle_guests(&self, notebook: Uuid, store: Option<&Kept>, held: Option<&Arc<Held>>, p: &People) -> Result<Vec<Uuid>> {
        if !p.invites.iter().any(|i| i.unsealed.is_some() || i.accepted.is_some()) {
            return Ok(Vec::new());
        }
        let (r, _, lead) = self.lead_roster(notebook, store, held).await?;
        for i in p.invites.iter() {
            let (Some(to), Some(_)) = (&i.unsealed, self.own_invite(notebook, &lead, &r.owner, i)) else { continue };
            let Ok(secret) = Secret::open_kept(&i.kept, &lead.kept(&r.owner)?, i.id, notebook) else { continue };
            let sealed = secret.seal_to(i.id, notebook, to.account, &to.identity).map_err(|e| anyhow!("{e}"))?;
            match self.t.cbor::<_, ()>("PUT", &format!("/notebooks/{notebook}/invites/{}/secret", i.id), Some(&PutInviteSecret { account: to.account, sealed }), true).await {
                Err(e) if http_status(&e) != Some(404) => return Err(e),
                _ => {}
            }
        }
        let yes: Vec<&InviteSent> = p.invites.iter().filter(|i| i.accepted.is_some()).collect();
        if yes.is_empty() { Ok(Vec::new()) } else { self.let_in(notebook, store, held, &yes).await }
    }

    async fn let_in(&self, notebook: Uuid, store: Option<&Kept>, held: Option<&Arc<Held>>, yes: &[&InviteSent]) -> Result<Vec<Uuid>> {
        for attempt in 0..TRIES {
            let (r, _, lead) = self.lead_roster(notebook, store, held).await?;
            let mut next = r.next();
            let mut came = Vec::new();
            for i in yes {
                let ok = self.own_invite(notebook, &lead, &r.owner, i).zip(Secret::open_kept(&i.kept, &lead.kept(&r.owner)?, i.id, notebook).ok()).zip(i.accepted.as_deref());
                let Some(((v, secret), signed)) = ok else { continue };
                // Against `next`: two invitations of one account, or one used by two.
                match Acceptance::verify(signed, &v, &secret, &next, &Lines::default()) {
                    Ok(a) => {
                        next.admit(&a, v.role);
                        came.push(a);
                    }
                    Err(e) => {
                        folio_log::warn("sync: an acceptance is not good", &[("invite", folio_log::text(i.id.to_string())), ("reason", folio_log::text(e.to_string()))]);
                        self.withdraw_invite(notebook, i.id).await?;
                    }
                }
            }
            if came.is_empty() {
                return Ok(Vec::new());
            }
            let keys = self.lead_keys(&lead, notebook, &r).await?;
            let mut envelopes = Vec::new();
            for a in &came {
                let (kind, to) = match a.member_key {
                    Some(k) => (Recipient::Member, k),
                    None => (Recipient::Identity, a.identity.x25519),
                };
                for (epoch, nk) in &keys {
                    let sealed = roster::seal_envelope(nk, notebook, *epoch, a.account, kind, &to).map_err(|e| anyhow!("{e}"))?;
                    envelopes.push(EnvelopePut { account: a.account, epoch: *epoch, sealed });
                }
            }
            if self.put_next(notebook, &lead, &r.owner, &next, envelopes, attempt).await? {
                folio_log::info("sync: members let in", &[("notebook", folio_log::text(notebook.to_string())), ("members", came.len().into())]);
                return Ok(came.iter().map(|a| a.account).collect());
            }
        }
        unreachable!("the last try returns")
    }

    /// Make a member an editor or a reader. A reader from now on starts new keys, so that what it wrote before stays
    /// and nothing it writes later is taken by anybody.
    pub async fn set_member_role(&self, notebook: Uuid, store: Option<&Kept>, member: Uuid, role: Role) -> Result<()> {
        if role == Role::Owner || member == self.account {
            return Err(anyhow!("the owner is changed with transfer_ownership"));
        }
        for attempt in 0..TRIES {
            let (r, head, lead) = self.lead_roster(notebook, store, None).await?;
            let m = r.member(&member).context("not a member of the notebook")?;
            let now = m.role_now(&r).context("not a member of the notebook")?;
            if now == role {
                return Ok(());
            }
            let identity = m.identity;
            let mut next = r.next();
            let mut envelopes = Vec::new();
            if role == Role::Reader {
                let nk = NotebookKey::generate();
                next.rotate(&nk, head + 1, &[]);
                let epoch = next.epoch();
                envelopes = roster::envelopes_for(&next, &nk, epoch).map_err(|e| anyhow!("{e}"))?.into_iter().map(|(account, sealed)| EnvelopePut { account, epoch, sealed }).collect();
            }
            next.set_role(member, identity, None, Some(role));
            if self.put_next(notebook, &lead, &r.owner, &next, envelopes, attempt).await? {
                folio_log::info("sync: a member's role changed", &[("notebook", folio_log::text(notebook.to_string())), ("reader", (role == Role::Reader).into())]);
                return Ok(());
            }
        }
        unreachable!("the last try returns")
    }

    /// Sign and send a roster; false: the notebook moved on, try again.
    async fn put_next(&self, notebook: Uuid, lead: &Lead, owner: &Uuid, next: &Roster, envelopes: Vec<EnvelopePut>, attempt: u32) -> Result<bool> {
        match self.t.put_roster(notebook, PutRoster { roster: next.sign(*owner, &lead.identity(owner)?.ed25519), envelopes }).await {
            Ok(()) => Ok(true),
            Err(e) if http_status(&e) == Some(409) && attempt + 1 < TRIES => {
                rt::sleep(Duration::from_millis(50 << attempt)).await;
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_come_back_and_nothing_else_is_one() {
        let (id, s) = (Uuid::new_v4(), Secret::generate());
        let l = link_of("https://cloud.example.test/", id, &s);
        let (base, id2, s2) = read_link(&format!(" {l}\n")).unwrap();
        assert_eq!((base.as_str(), id2), ("https://cloud.example.test", id));
        assert_eq!(s.text(), s2.text());
        for bad in ["", "https://cloud.example.test/i#", "ftp://x/i#a.b", &l[..l.len() - 3], "https://cloud.example.test/i"] {
            assert!(read_link(bad).is_none(), "{bad}");
        }
    }
}
