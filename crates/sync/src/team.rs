//! Teams (docs/FOLIO_CLOUD_EQUIPOS.md; `folio_cloud_proto::team`). A team owns notebooks with an identity of its own, which
//! who administrates it holds: with it, an admin's Folio does in them what an owner's does ([`Lead`]).
//!
//! What the team's document says is true at once on the server, which only takes access away by itself. The rosters and
//! the keys follow: whoever changes something signs them ([`Account::align`]), and what is cut short, or waits for
//! somebody, any admin's Folio finishes ([`Account::settle_teams`], at start and on `SyncEvent::InvitesChanged`).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use folio_cloud_proto::account::{AccountKey, Identity};
use folio_cloud_proto::renew::Lines;
use folio_cloud_proto::api::{
    AcceptTeamInvite, AccountCard, BookName, EnvelopePut, InviteSent, PutAsk, PutBookNames, PutInvite, PutInviteSecret, PutRoster, PutTeam, TeamBookKeys, TeamInviteGot, TeamInvites, TeamLog, TeamRow, Teams,
    team_log as log,
};
use folio_cloud_proto::invite::{self, Card, Secret};
use folio_cloud_proto::recovery::RecoveryKey;
use folio_cloud_proto::roster::{self, NotebookKey, OwnerPin, Recipient, Roster};
use folio_cloud_proto::team::{self, Ask, TeamAcceptance, TeamDoc, TeamError, TeamInvite, TeamKeys, TeamSecrets};
use folio_cloud_proto::wire::Role;
use folio_cloud_proto::Uuid;
use folio_store::Store;

pub use folio_cloud_proto::team::{Access, TeamRole};

use crate::account::{Account, AccountError, needs_password, url_escape};
use crate::ring::Keys;
use crate::rt;
use crate::secrets;
use crate::share::{Settled, invite_error};
use crate::transport::{Transport as _, http_status};

type Kept = Arc<Mutex<Store>>;

const TRIES: u32 = 8;

/// A team this account is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Team {
    pub id: Uuid,
    pub name: String,
    pub icon: String,
    /// This account's.
    pub role: TeamRole,
    /// Who administrates it first.
    pub people: Vec<TeamPerson>,
    /// Only for who administrates it.
    pub pending: Vec<TeamPending>,
    /// Those this account enters; for who administrates it, all.
    pub notebooks: Vec<TeamNotebook>,
    pub used_bytes: u64,
    pub quota_bytes: u64,
    /// The space each one who edits adds.
    pub per_person: u64,
    pub editors: u32,
    /// Whose plan it is on. `None`: nobody's now, so nothing more is uploaded.
    pub payer: Option<Uuid>,
    /// How many may edit; `None`: the plan does not say.
    pub seats: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamPerson {
    pub account: Uuid,
    /// `None`: the server does not say (an account being deleted).
    pub email: Option<String>,
    /// How they want to be called.
    pub name: Option<String>,
    pub role: TeamRole,
    /// To compare with what that person's Folio shows of itself.
    pub fingerprint: String,
}

/// An invitation to the team that has not ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamPending {
    pub id: Uuid,
    /// `None`: for whoever has the link.
    pub email: Option<String>,
    pub role: TeamRole,
    pub expires_ms: i64,
    pub link: Option<String>,
    /// Somebody said yes: the next [`Account::settle_teams`] lets them in.
    pub accepted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamNotebook {
    pub id: Uuid,
    /// `None`: it cannot be read.
    pub name: Option<String>,
    pub own_password: bool,
    pub bytes: u64,
    pub changed_ms: i64,
    /// What this account is in it. `None`: not in it (an admin sees it all the same), or not yet.
    pub role: Option<Role>,
    pub access: Access,
    /// People of the team with a role of their own in it. Who comes from outside is in [`Account::sharing`].
    pub people: Vec<(Uuid, Role)>,
    /// This account may enter when it chooses its password ([`Account::choose_team_password`]).
    pub needs_password: bool,
    /// It chose it: an admin's Folio has to open to finish.
    pub waiting: bool,
}

/// An invitation of this account to a team.
#[derive(Clone)]
pub struct TeamInvitation {
    pub id: Uuid,
    pub team: Uuid,
    pub name: String,
    pub icon: String,
    /// Who invites, as they wrote it.
    pub from: String,
    pub role: TeamRole,
    pub expires_ms: i64,
    pub members: u32,
    pub notebooks: u32,
    /// Accepted; an admin's Folio has to open to finish.
    pub waiting: bool,
    invite: TeamInvite,
    owner: AccountCard,
    secret: Secret,
}

impl std::fmt::Debug for TeamInvitation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TeamInvitation").field("id", &self.id).field("team", &self.team).field("waiting", &self.waiting).finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeamDid {
    Created,
    Renamed,
    Came,
    Left,
    Removed,
    Role,
    /// A notebook came to the team.
    Moved,
    /// A notebook is of a person now.
    Given,
    Access,
    /// With somebody from outside.
    Shared,
    Unshared,
    Deleted,
}

/// Something that happened in the team, and never what is written in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamEvent {
    pub at_ms: i64,
    pub what: TeamDid,
    /// Addresses. `None`: the account is gone.
    pub who: Option<String>,
    pub whom: Option<String>,
    pub notebook: Option<Uuid>,
    pub notebook_name: Option<String>,
    pub role: Option<TeamRole>,
}

/// `<server>/i#t.<id>.<secret>`.
fn link_of(base: &str, id: Uuid, secret: &Secret) -> String {
    format!("{}/i#t.{}", base.trim_end_matches('/'), invite::link_part(id, secret).as_str())
}

/// The server and the invitation to a team a link names. ([`crate::read_link`] reads those to a notebook.)
pub fn read_team_link(link: &str) -> Option<(String, Uuid, Secret)> {
    let (base, part) = link.trim().split_once("/i#t.")?;
    let (id, secret) = invite::parse_link_part(part)?;
    (base.starts_with("https://") || base.starts_with("http://")).then(|| (base.to_string(), id, secret))
}

/// A team as the server gives it, checked and opened.
pub(crate) struct Held {
    row: TeamRow,
    pub(crate) doc: TeamDoc,
    keys: TeamKeys,
    /// Only who administrates it.
    secrets: Option<TeamSecrets>,
    /// The identities its people have had.
    lines: Lines,
}

impl Held {
    pub(crate) fn admin(&self) -> Result<&TeamSecrets> {
        self.secrets.as_ref().context("only who administrates the team")
    }

    fn is_active(&self, account: &Uuid) -> bool {
        self.doc.member(account).is_some() && !self.row.leaving.contains(account)
    }
}

/// With what this account does what the owner of a notebook does.
#[derive(Clone)]
pub(crate) enum Lead {
    Mine(Arc<Keys>),
    Team(Arc<Held>),
}

impl Lead {
    pub(crate) fn identity(&self, owner: &Uuid) -> Result<&Identity> {
        match self {
            Lead::Mine(k) => Ok(&k.identity),
            Lead::Team(h) => h.admin()?.identity_of(owner).context("not an identity of the team"),
        }
    }

    /// Seals the secrets of the invitations.
    pub(crate) fn kept(&self, owner: &Uuid) -> Result<AccountKey> {
        Ok(match self {
            Lead::Mine(k) => k.ak.clone(),
            Lead::Team(_) => team::admin_key(self.identity(owner)?),
        })
    }
}

fn key_error(e: impl std::fmt::Display) -> anyhow::Error {
    anyhow!("{e}")
}

fn team_error(e: TeamError) -> anyhow::Error {
    match e {
        TeamError::NoAdmin => AccountError::LastAdmin.into(),
        e => anyhow!("{e}"),
    }
}

fn id_field(k: &'static str, id: Uuid) -> (&'static str, folio_log::Value) {
    (k, folio_log::text(id.to_string()))
}

async fn wait(attempt: u32) {
    rt::sleep(Duration::from_millis(50 << attempt.min(5))).await;
}

impl Account {
    // -------------------------------------------------------------- reading them

    pub(crate) async fn holds(&self) -> Result<Vec<Arc<Held>>> {
        // One at a time: an answer from before another's would look like an old document given again.
        let _one = self.shared.teams.lock().await;
        let rows = match self.t.cbor::<(), Teams>("GET", "/teams", None, true).await {
            Ok(t) => t.teams,
            // A server from before there were teams.
            Err(e) if http_status(&e) == Some(404) => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut out = Vec::new();
        for row in rows {
            let id = row.id;
            if let Ok(l) = Lines::open(&row.lines) {
                self.follow(&l).await?;
            }
            match self.hold(row) {
                Ok(h) => out.push(Arc::new(h)),
                Err(e) => folio_log::warn("sync: a team does not check", &[id_field("team", id), ("error", folio_log::err(&e))]),
            }
        }
        Ok(out)
    }

    fn hold(&self, row: TeamRow) -> Result<Held> {
        let name = secrets::team_pin(self.account, row.id);
        let pin: Option<OwnerPin> = self.place.get(&name)?.map(|v| serde_json::from_slice(&v)).transpose()?;
        let handovers: Vec<Vec<u8>> = row.handovers.iter().map(|h| h.to_vec()).collect();
        let (doc, now) = TeamDoc::verify(&row.doc, row.id, pin.as_ref(), &handovers).map_err(key_error)?;
        let me = doc.member(&self.account).context("this account is not in the team's document")?;
        let (own, lines) = (self.keys(), Lines::open(&row.lines).map_err(key_error)?);
        let mine = own.pair(&me.identity.x25519).filter(|_| own.knows(&me.identity.ed25519)).context("the team lists this account with another identity key")?;
        let admin = me.role == TeamRole::Admin;
        let secrets = admin.then(|| doc.open(&self.account, mine)).transpose().map_err(key_error)?;
        let keys = doc.keys(&self.account, mine).map_err(key_error)?;
        if pin.as_ref() != Some(&now) {
            self.place.put(&name, &serde_json::to_vec(&now)?)?;
        }
        Ok(Held { row, doc, keys, secrets, lines })
    }

    async fn held(&self, team: Uuid) -> Result<Arc<Held>> {
        self.holds().await?.into_iter().find(|h| h.row.id == team).context("not in the team")
    }

    /// The teams this account is in.
    pub async fn teams(&self) -> Result<Vec<Team>> {
        self.holds().await?.iter().map(|h| self.team_view(h)).collect()
    }

    fn team_view(&self, h: &Held) -> Result<Team> {
        let (name, icon) = h.doc.about(&h.keys).map_err(key_error)?;
        let me = h.doc.member(&self.account).context("this account is not in the team's document")?;
        let mut people: Vec<TeamPerson> = h
            .doc
            .members
            .iter()
            .filter(|m| h.is_active(&m.account))
            .map(|m| TeamPerson { account: m.account, email: h.row.people.iter().find(|p| p.account == m.account).map(|p| p.email.clone()), name: h.row.people.iter().find(|p| p.account == m.account).and_then(crate::share::named), role: m.role, fingerprint: m.identity.fingerprint() })
            .collect();
        people.sort_by(|a, b| (a.role != TeamRole::Admin, &a.email).cmp(&(b.role != TeamRole::Admin, &b.email)));
        let pending = match &h.secrets {
            None => Vec::new(),
            Some(s) => h.row.invites.iter().filter_map(|i| self.team_pending(h, s, i)).collect(),
        };
        let notebooks = h
            .row
            .notebooks
            .iter()
            .map(|b| {
                let own = |s: &[u8]| self.open_team_name(h.row.id, b.id, s);
                let may = h.doc.role_in(&b.id, &self.account).is_some();
                TeamNotebook {
                    id: b.id,
                    name: b.name.as_deref().and_then(|s| h.keys.open_name(h.row.id, b.id, s).ok().or_else(|| own(s))),
                    own_password: b.own_password,
                    bytes: b.bytes,
                    changed_ms: b.changed_ms,
                    role: b.role,
                    access: h.doc.access(&b.id),
                    people: h.doc.book(&b.id).map(|x| x.people.clone()).unwrap_or_default(),
                    needs_password: b.own_password && b.role.is_none() && may && !b.asked,
                    waiting: b.asked,
                }
            })
            .collect();
        let s = h.row.space;
        Ok(Team { id: h.row.id, name, icon, role: me.role, people, pending, notebooks, used_bytes: s.used_bytes, quota_bytes: s.quota_bytes, per_person: s.per_person, editors: s.editors, payer: s.payer, seats: s.seats })
    }

    /// The name of a notebook that is sealed to each one.
    fn open_team_name(&self, team: Uuid, notebook: Uuid, sealed: &[u8]) -> Option<String> {
        self.keys().pairs().find_map(|p| team::open_name_to(team, notebook, self.account, p, sealed).ok())
    }

    fn own_team_invite(&self, h: &Held, i: &InviteSent) -> Option<TeamInvite> {
        TeamInvite::verify(&i.invite, &h.doc.identity.ed25519).ok().filter(|v| v.id == i.id && v.team == h.row.id && v.owner == h.doc.owner)
    }

    fn team_pending(&self, h: &Held, s: &TeamSecrets, i: &InviteSent) -> Option<TeamPending> {
        let v = self.own_team_invite(h, i)?;
        let link = Secret::open_kept(&i.kept, &team::admin_key(s.identity()), i.id, h.row.id).ok().map(|s| link_of(&self.base, i.id, &s));
        Some(TeamPending { id: i.id, email: i.email.clone(), role: v.role, expires_ms: v.expires_ms, link, accepted: i.accepted.is_some() })
    }

    /// What happened in the team in the last year, the newest first. Only who administrates it.
    pub async fn team_activity(&self, team: Uuid) -> Result<Vec<TeamEvent>> {
        let h = self.held(team).await?;
        let rows = self.t.cbor::<(), TeamLog>("GET", &format!("/teams/{team}/log"), None, true).await?.rows;
        Ok(rows
            .into_iter()
            .filter_map(|r| {
                let what = match r.what.as_str() {
                    log::CREATED => TeamDid::Created,
                    log::RENAMED => TeamDid::Renamed,
                    log::CAME => TeamDid::Came,
                    log::LEFT => TeamDid::Left,
                    log::REMOVED => TeamDid::Removed,
                    log::ROLE => TeamDid::Role,
                    log::MOVED => TeamDid::Moved,
                    log::GIVEN => TeamDid::Given,
                    log::ACCESS => TeamDid::Access,
                    log::SHARED => TeamDid::Shared,
                    log::UNSHARED => TeamDid::Unshared,
                    log::DELETED => TeamDid::Deleted,
                    _ => return None, // of a newer server
                };
                let name = r.notebook.zip(r.name).and_then(|(n, s)| h.keys.open_name(team, n, &s).ok().or_else(|| self.open_team_name(team, n, &s)));
                Some(TeamEvent { at_ms: r.at_ms, what, who: r.who_email, whom: r.whom_email, notebook: r.notebook, notebook_name: name, role: r.role.as_deref().and_then(TeamRole::parse) })
            })
            .collect())
    }

    // -------------------------------------------------------------- the team

    /// Make a team; this account administrates it. `icon`: a character or a short name (up to
    /// [`team::MAX_ICON`] bytes). [`AccountError::NoTeamPlan`]: its plan pays for none; [`AccountError::HasTeam`]: for
    /// no more.
    pub async fn create_team(&self, name: &str, icon: &str) -> Result<Uuid> {
        self.up_to_date().await?;
        let (doc, identity, _) = TeamDoc::new(self.account, &self.keys().identity.public(), name.trim(), icon).map_err(key_error)?;
        // Before the server has it, so that it cannot give another in its place.
        let pin = OwnerPin { account: doc.owner, ed25519: doc.identity.ed25519, version: 0, handed_by: None };
        let name = secrets::team_pin(self.account, doc.team);
        self.place.put(&name, &serde_json::to_vec(&pin)?)?;
        let made = self.t.cbor::<_, ()>("POST", "/teams", Some(&PutTeam { doc: doc.sign(doc.owner, &identity) }), true).await;
        if let Err(e) = made {
            if http_status(&e).is_some() {
                self.place.secrets.delete(&name)?;
            }
            return Err(match http_status(&e) {
                Some(403) => AccountError::NoTeamPlan.into(),
                Some(409) => AccountError::HasTeam.into(),
                _ => e,
            });
        }
        folio_log::info("sync: team made", &[id_field("team", doc.team)]);
        Ok(doc.team)
    }

    /// Change the document. Who left and who said yes go in it too, and new keys when they are due.
    async fn update_team(&self, team: Uuid, change: impl Fn(&mut TeamDoc, &TeamSecrets) -> Result<()>) -> Result<()> {
        for attempt in 0..TRIES {
            let h = self.held(team).await?;
            let s = h.admin()?;
            let mut doc = h.doc.next();
            // Who took a device out has new keys: so has the team, or that device still opens it.
            let late: Vec<TeamRole> = h.doc.outdated(&h.lines).iter().map(|m| m.role).collect();
            doc.adopt(&h.lines);
            for a in &h.row.leaving {
                doc.remove(*a).map_err(team_error)?;
            }
            for i in h.row.invites.iter().filter(|i| i.accepted.is_some()) {
                let ok = self.own_team_invite(&h, i).zip(Secret::open_kept(&i.kept, &team::admin_key(s.identity()), i.id, team).ok()).zip(i.accepted.as_deref());
                let Some(((v, secret), signed)) = ok else { continue };
                match TeamAcceptance::verify(signed, &v, &secret, &doc, &h.lines) {
                    Ok(a) => doc.admit(&a, v.role, s.identity(), &s.keys).map_err(key_error)?,
                    Err(e) => {
                        folio_log::warn("sync: an acceptance is not good", &[id_field("invite", i.id), ("reason", folio_log::text(e.to_string()))]);
                        self.withdraw_team_invite(team, i.id).await?;
                    }
                }
            }
            change(&mut doc, s)?;
            if (TeamDoc { version: h.doc.version, ..doc.clone() }) == h.doc {
                return Ok(());
            }
            let role = |d: &TeamDoc, a: &Uuid| d.member(a).map(|m| m.role);
            if h.doc.admins().any(|m| role(&doc, &m.account) != Some(TeamRole::Admin)) || late.contains(&TeamRole::Admin) {
                doc.rotate(s).map_err(key_error)?;
            } else if h.doc.members.iter().any(|m| role(&doc, &m.account).is_none()) || !late.is_empty() {
                doc.rekey(s.identity(), &s.keys).map_err(key_error)?;
            }
            match self.t.cbor::<_, ()>("PUT", &format!("/teams/{team}"), Some(&PutTeam { doc: doc.sign(h.doc.owner, s.identity()) }), true).await {
                Ok(()) => {
                    folio_log::info("sync: team changed", &[id_field("team", team), ("version", (doc.version as i64).into()), ("people", doc.members.len().into()), ("new_identity", (doc.owner != h.doc.owner).into())]);
                    return Ok(());
                }
                Err(e) if http_status(&e) == Some(409) && attempt + 1 < TRIES => wait(attempt).await,
                Err(e) if http_status(&e) == Some(402) => return Err(AccountError::NoSeats.into()),
                Err(e) => return Err(e),
            }
        }
        unreachable!("the last try returns")
    }

    /// The team's name and its icon.
    pub async fn rename_team(&self, team: Uuid, name: &str, icon: &str) -> Result<()> {
        self.update_team(team, |d, s| if d.about(&s.keys).is_ok_and(|(n, i)| n == name.trim() && i == icon) { Ok(()) } else { d.set_about(&s.keys, name.trim(), icon).map_err(key_error) }).await
    }

    /// [`AccountError::LastAdmin`]: somebody has to administrate it.
    pub async fn set_team_role(&self, team: Uuid, account: Uuid, role: TeamRole) -> Result<()> {
        self.update_team(team, |d, s| if d.member(&account).is_some_and(|m| m.role == role) { Ok(()) } else { d.set_role(account, role, s.identity(), &s.keys).map_err(team_error) }).await?;
        self.settle_after(team).await;
        Ok(())
    }

    /// Out of the team and of all its notebooks, at once.
    pub async fn remove_from_team(&self, team: Uuid, account: Uuid) -> Result<()> {
        if account == self.account {
            bail!("leave_team");
        }
        self.update_team(team, |d, _| d.remove(account).map_err(team_error)).await?;
        self.settle_after(team).await;
        Ok(())
    }

    /// The change is made. New keys everywhere, which any admin's Folio finishes if this one cannot now.
    async fn settle_after(&self, team: Uuid) {
        let done = async {
            match self.holds().await?.into_iter().find(|h| h.row.id == team && h.secrets.is_some()) {
                Some(h) => self.settle_team(h, true).await.map(drop),
                None => Ok(()), // it stopped administrating it itself
            }
        };
        if let Err(e) = done.await {
            folio_log::warn("sync: a team's notebooks wait for their new keys", &[id_field("team", team), ("error", folio_log::err(&e))]);
        }
    }

    /// [`AccountError::LastAdmin`]: nobody else administrates it. The copies on this device are the caller's to delete.
    pub async fn leave_team(&self, team: Uuid) -> Result<()> {
        let h = self.held(team).await?;
        self.t.cbor::<(), ()>("POST", &format!("/teams/{team}/leave"), None, true).await.map_err(|e| if http_status(&e) == Some(409) { AccountError::LastAdmin.into() } else { e })?;
        for b in &h.row.notebooks {
            self.place.secrets.delete(&secrets::member_key(self.account, b.id))?;
        }
        self.place.secrets.delete(&secrets::team_pin(self.account, team))?;
        folio_log::info("sync: left a team", &[id_field("team", team)]);
        Ok(())
    }

    /// Undo the team. [`AccountError::TeamHasNotebooks`]: they are given to somebody or deleted first.
    pub async fn dissolve_team(&self, team: Uuid) -> Result<()> {
        self.t.cbor::<(), ()>("DELETE", &format!("/teams/{team}"), None, true).await.map_err(|e| if http_status(&e) == Some(409) { AccountError::TeamHasNotebooks.into() } else { e })?;
        self.place.secrets.delete(&secrets::team_pin(self.account, team))?;
        folio_log::info("sync: team dissolved", &[id_field("team", team)]);
        Ok(())
    }

    // -------------------------------------------------------------- invitations

    /// Invite `email` (the server writes to it), or whoever has the link if `None`. Returns the link.
    pub async fn invite_to_team(&self, team: Uuid, email: Option<&str>, role: TeamRole) -> Result<String> {
        let h = self.held(team).await?;
        let s = h.admin()?;
        let (name, icon) = h.doc.about(&h.keys).map_err(key_error)?;
        let (id, secret) = (Uuid::new_v4(), Secret::generate());
        let email = email.map(crate::account::normalize);
        let sealed = match &email {
            None => None,
            Some(e) => match self.t.cbor::<(), AccountCard>("GET", &format!("/accounts/lookup?email={}", url_escape(e)), None, true).await {
                Ok(c) if h.is_active(&c.account) => return Err(AccountError::AlreadyMember.into()),
                Ok(c) => Some(secret.seal_to(id, team, c.account, &c.identity).map_err(key_error)?),
                // It is sealed to it when it has an account (`settle_teams`).
                Err(e) if http_status(&e) == Some(404) => None,
                Err(e) => return Err(e),
            },
        };
        let v = TeamInvite { id, team, owner: h.doc.owner, role, expires_ms: folio_log::now_ms() + invite::LASTS_MS };
        let req = PutInvite {
            invite: v.sign(s.identity()),
            card: team::card(&name, &icon, &self.email).seal(&secret, id, team),
            kept: secret.keep(&team::admin_key(s.identity()), id, team),
            email,
            sealed,
        };
        self.t.cbor::<_, ()>("POST", &format!("/teams/{team}/invites"), Some(&req), true).await.map_err(|e| match http_status(&e) {
            Some(403) => AccountError::CannotInvite.into(),
            Some(402) => AccountError::NoSeats.into(),
            _ => invite_error(e),
        })?;
        folio_log::info("sync: invited to a team", &[id_field("team", team), ("by_link", req.email.is_none().into())]);
        Ok(link_of(&self.base, id, &secret))
    }

    pub async fn withdraw_team_invite(&self, team: Uuid, invite: Uuid) -> Result<()> {
        self.t.cbor::<(), ()>("DELETE", &format!("/teams/{team}/invites/{invite}"), None, true).await
    }

    /// The invitations of this account to teams. One whose secret has not come yet, or that does not check, is not shown.
    pub async fn team_invitations(&self) -> Result<Vec<TeamInvitation>> {
        let all = match self.t.cbor::<(), TeamInvites>("GET", "/team-invites", None, true).await {
            Ok(i) => i.invites,
            Err(e) if http_status(&e) == Some(404) => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        Ok(all
            .into_iter()
            .filter_map(|g| {
                let secret = self.keys().pairs().find_map(|p| Secret::open_sealed(g.sealed.as_deref()?, p, g.id, g.team, self.account).ok())?;
                let id = g.id;
                self.team_invitation(g, secret).inspect_err(|e| folio_log::warn("sync: an invitation does not check", &[id_field("invite", id), ("error", folio_log::err(e))])).ok()
            })
            .collect())
    }

    /// The invitation of a link ([`read_team_link`]).
    pub async fn team_invitation_of(&self, link: &str) -> Result<TeamInvitation> {
        let (_, id, secret) = read_team_link(link).ok_or(AccountError::BadInvitation)?;
        let g: TeamInviteGot = self.t.cbor::<(), _>("GET", &format!("/team-invites/{id}"), None, true).await.map_err(invite_error)?;
        if g.id != id {
            return Err(AccountError::BadInvitation.into());
        }
        self.team_invitation(g, secret)
    }

    fn team_invitation(&self, g: TeamInviteGot, secret: Secret) -> Result<TeamInvitation> {
        let bad = |_| AccountError::BadInvitation;
        let v = TeamInvite::verify(&g.invite, &g.owner.identity.ed25519).map_err(bad)?;
        if v.id != g.id || v.team != g.team || v.owner != g.owner.account {
            return Err(AccountError::BadInvitation.into());
        }
        let c = Card::open(&g.card, &secret, g.id, g.team).map_err(bad)?;
        let (name, icon) = team::read_card(&c);
        Ok(TeamInvitation {
            id: g.id,
            team: g.team,
            name: name.into(),
            icon: icon.into(),
            from: c.from.clone(),
            role: v.role,
            expires_ms: v.expires_ms,
            members: g.members,
            notebooks: g.notebooks,
            waiting: g.waiting,
            invite: v,
            owner: g.owner,
            secret,
        })
    }

    /// Say yes. The team comes when the Folio of somebody who administrates it sees it.
    pub async fn accept_team(&self, i: &TeamInvitation) -> Result<()> {
        self.up_to_date().await?;
        let ed = i.owner.identity.ed25519;
        let acceptance = TeamAcceptance::sign(&i.invite, &ed, &i.secret, self.account, &self.keys().identity, folio_log::now_ms());
        self.t.cbor::<_, ()>("POST", &format!("/team-invites/{}/accept", i.id), Some(&AcceptTeamInvite { acceptance }), true).await.map_err(invite_error)?;
        // Whatever team the server says it is, it has to come from who signed the invitation.
        let pin = OwnerPin { account: i.owner.account, ed25519: ed, version: 0, handed_by: None };
        self.place.put(&secrets::team_pin(self.account, i.team), &serde_json::to_vec(&pin)?)?;
        folio_log::info("sync: invitation to a team accepted", &[id_field("team", i.team)]);
        Ok(())
    }

    /// Say no, or take back a yes nobody has answered.
    pub async fn decline_team(&self, i: &TeamInvitation) -> Result<()> {
        self.t.cbor::<(), ()>("POST", &format!("/team-invites/{}/decline", i.id), None, true).await?;
        self.place.secrets.delete(&secrets::team_pin(self.account, i.team))?;
        Ok(())
    }

    // -------------------------------------------------------------- its notebooks

    /// The roster of a notebook this account owns, or of a team it administrates, and with what it signs the next.
    ///
    /// Everybody in it is there with the identity they have now: if somebody had another, the notebook gets new keys first.
    pub(crate) async fn lead_roster(&self, notebook: Uuid, store: Option<&Kept>, held: Option<&Arc<Held>>) -> Result<(Roster, u64, Lead)> {
        for _ in 0..TRIES {
            let (r, head, lead, lines) = self.lead_roster_as_is(notebook, store, held).await?;
            if r.outdated(&lines).is_empty() {
                return Ok((r, head, lead));
            }
            self.new_epoch(notebook, store, held, &[]).await?;
        }
        bail!("the notebook does not settle")
    }

    /// [`Account::lead_roster`], and the identities its people have had.
    pub(crate) async fn lead_roster_as_is(&self, notebook: Uuid, store: Option<&Kept>, held: Option<&Arc<Held>>) -> Result<(Roster, u64, Lead, Lines)> {
        let (r, head, signed, lines) = self.roster_of(notebook, store).await?;
        if r.owner == self.account {
            let own = self.keys();
            if r.member(&self.account).is_none_or(|m| !own.knows(&m.identity.ed25519)) {
                bail!("the roster lists this account with another identity key");
            }
            return Ok((r, head, Lead::Mine(own), lines));
        }
        let knows = |h: &&Arc<Held>| h.secrets.is_some() && h.doc.signer(&r.owner).is_some();
        let h = match held.filter(knows) {
            Some(h) => h.clone(),
            None => self.holds().await?.iter().find(knows).cloned().context("only the notebook's owner changes its roster")?,
        };
        self.check_team_roster(&h.doc, notebook, &signed)?;
        Ok((r, head, Lead::Team(h), lines))
    }

    /// Of the team, by its document: this device may never have opened the notebook.
    fn check_team_roster(&self, doc: &TeamDoc, notebook: Uuid, signed: &[u8]) -> Result<OwnerPin> {
        let (signer, r) = Roster::peek(signed).map_err(key_error)?;
        let pin = doc.roster_pin(signer, r.owner, r.version, |ed| Roster::verify_with(signed, ed).is_ok()).context("the notebook's roster is not the team's")?;
        if r.member(&r.owner).is_none_or(|m| m.identity.ed25519 != pin.ed25519) {
            bail!("the notebook's roster has another identity of the team");
        }
        Roster::verify(signed, notebook, Some(&pin), &[]).map_err(key_error)?;
        Ok(pin)
    }

    /// Who has to own `notebook`, if it is of a team this account is in.
    pub(crate) async fn team_pin_of(&self, notebook: Uuid) -> Result<Option<OwnerPin>> {
        let signed = self.t.roster(notebook).await?.roster;
        let (_, r) = Roster::peek(&signed).map_err(key_error)?;
        if r.owner == self.account {
            return Ok(None);
        }
        match self.holds().await?.iter().find(|h| h.doc.signer(&r.owner).is_some()) {
            Some(h) => self.check_team_roster(&h.doc, notebook, &signed).map(Some),
            None => Ok(None),
        }
    }

    /// The key of every epoch, for who leads the notebook.
    pub(crate) async fn lead_keys(&self, lead: &Lead, notebook: Uuid, r: &Roster) -> Result<Vec<(u32, NotebookKey)>> {
        let keys = match lead {
            Lead::Mine(..) => self.epoch_keys(notebook, r).await?,
            Lead::Team(_) => {
                let k: TeamBookKeys = self.t.cbor::<(), _>("GET", &format!("/notebooks/{notebook}/team"), None, true).await?;
                open_all(&k, lead, notebook, r)?
            }
        };
        if !keys.iter().any(|(e, _)| *e == r.epoch()) {
            bail!("no key for the current epoch");
        }
        Ok(keys)
    }

    /// Give the team a notebook this account owns: it is the team's from now on, and this account edits it. Only who
    /// edits in the team; saying who enters it (`access`, `people`), only who administrates it. Needs
    /// [`Account::confirm_password`] first. `name`: how the team sees it.
    pub async fn move_to_team(&self, notebook: Uuid, store: Option<&Kept>, team: Uuid, name: &str, access: Access, people: &[(Uuid, Role)]) -> Result<()> {
        if access != Access::Team || !people.is_empty() {
            self.update_team(team, |d, _| Ok(set_book(d, notebook, access, people))).await?;
        }
        // An invitation is signed by the owner of its moment.
        if !self.people_of(notebook).await?.invites.is_empty() {
            self.settle_sharing(notebook, store).await?;
        }
        for attempt in 0..TRIES {
            let h = self.held(team).await?;
            let (r, _) = self.verified_roster(notebook, store).await?;
            self.put_team_names(&h, notebook, name).await?;
            let keys = self.epoch_keys(notebook, &r).await?;
            let own = self.keys();
            let mut next = r.next();
            next.owner = h.doc.owner;
            next.set_role(h.doc.owner, h.doc.identity, None, Some(Role::Owner));
            next.set_role(self.account, own.identity.public(), None, Some(Role::Editor));
            let envelopes = to_team(&h.doc, notebook, &keys)?;
            match self.t.put_roster(notebook, PutRoster { roster: next.sign(self.account, &own.identity.ed25519), envelopes }).await {
                Ok(()) => {
                    folio_log::info("sync: notebook moved to a team", &[id_field("notebook", notebook), id_field("team", team)]);
                    self.settle_after(team).await;
                    return Ok(());
                }
                Err(e) if http_status(&e) == Some(409) && attempt + 1 < TRIES => wait(attempt).await,
                Err(e) if http_status(&e) == Some(422) => return Err(AccountError::CannotTakeNotebook.into()),
                Err(e) => return Err(needs_password(e)),
            }
        }
        unreachable!("the last try returns")
    }

    /// Give a notebook of the team to somebody who is in it, with room for it. Who else is in it stays, until its new owner
    /// says. Only who administrates the team, with [`Account::confirm_password`] first.
    pub async fn give_from_team(&self, team: Uuid, notebook: Uuid, to: Uuid) -> Result<()> {
        let h = self.held(team).await?;
        self.align(&h, notebook).await?;
        for attempt in 0..TRIES {
            let (r, head, lead) = self.lead_roster(notebook, None, Some(&h)).await?;
            let new = r.member(&to).filter(|m| m.role_now(&r).is_some()).context("not a member of the notebook")?.identity;
            let nk = NotebookKey::generate();
            let mut next = r.next();
            next.rotate(&nk, head + 1, &[r.owner]);
            next.owner = to;
            next.set_role(to, new, None, Some(Role::Owner));
            let envelopes = all_envelopes(&next, &nk)?;
            match self.t.put_roster(notebook, PutRoster { roster: next.sign(r.owner, &lead.identity(&r.owner)?.ed25519), envelopes }).await {
                Ok(()) => {
                    folio_log::info("sync: a team's notebook given to somebody", &[id_field("notebook", notebook), id_field("team", team)]);
                    return Ok(());
                }
                Err(e) if http_status(&e) == Some(409) && attempt + 1 < TRIES => wait(attempt).await,
                Err(e) if http_status(&e) == Some(422) => return Err(AccountError::CannotTakeNotebook.into()),
                Err(e) => return Err(needs_password(e)),
            }
        }
        unreachable!("the last try returns")
    }

    /// Who of the team enters one of its notebooks. `people`: those with a role of their own in it, never more than theirs
    /// in the team. Who comes from outside stays ([`Account::sharing`]).
    pub async fn set_access(&self, team: Uuid, notebook: Uuid, access: Access, people: &[(Uuid, Role)]) -> Result<()> {
        self.update_team(team, |d, _| Ok(set_book(d, notebook, access, people))).await?;
        let h = self.held(team).await?;
        if let Err(e) = self.align(&h, notebook).await {
            folio_log::warn("sync: a team's notebook waits for its new keys", &[id_field("notebook", notebook), ("error", folio_log::err(&e))]);
        }
        Ok(())
    }

    /// How the team sees one of its notebooks. Only who administrates it.
    pub async fn name_team_notebook(&self, team: Uuid, notebook: Uuid, name: &str) -> Result<()> {
        self.put_team_names(&*self.held(team).await?, notebook, name).await
    }

    async fn put_team_names(&self, h: &Held, notebook: Uuid, name: &str) -> Result<()> {
        let (team, name) = (h.row.id, name.trim());
        let names = match named(&h.doc, notebook) {
            None => vec![BookName { account: None, sealed: h.keys.seal_name(team, notebook, name) }],
            Some(who) => {
                let to = |a: Uuid| -> Result<BookName> {
                    let m = h.doc.member(&a).context("not in the team")?;
                    Ok(BookName { account: Some(a), sealed: team::seal_name_to(team, notebook, a, &m.identity, name).map_err(key_error)? })
                };
                who.into_iter().map(to).collect::<Result<_>>()?
            }
        };
        self.t.cbor::<_, ()>("PUT", &format!("/notebooks/{notebook}/team/names"), Some(&PutBookNames { team, names }), true).await
    }

    /// A notebook of the team has a password: this account chooses its own to open it ([`TeamNotebook::needs_password`]).
    /// It enters when an admin's Folio sees it. `with_recovery` makes a recovery key for it, to show once.
    pub async fn choose_team_password(&self, notebook: Uuid, password: &[u8], with_recovery: bool) -> Result<Option<RecoveryKey>> {
        let (slots, member_key, recovery) = self.new_member_key(notebook, password, with_recovery).await?;
        let ask = Ask { notebook, account: self.account, member_key }.sign(&self.keys().identity);
        self.t.cbor::<_, ()>("POST", &format!("/notebooks/{notebook}/team/ask"), Some(&PutAsk { ask, slots }), true).await.map_err(invite_error)?;
        folio_log::info("sync: password chosen for a team's notebook", &[id_field("notebook", notebook)]);
        Ok(recovery)
    }

    // -------------------------------------------------------------- finishing

    /// Finish what waits for who administrates the teams of this account: who said yes comes in, who left is taken out, and
    /// their notebooks get their rosters and keys. At start, and on `SyncEvent::InvitesChanged`; again if it fails.
    /// Whether anything changed.
    pub async fn settle_teams(&self) -> Result<bool> {
        let _one = self.shared.settling.lock().await;
        self.up_to_date().await?;
        let (mut changed, mut failed) = (false, None);
        for h in self.holds().await? {
            if h.secrets.is_some() {
                match self.settle_team(h, false).await {
                    Ok(c) => changed |= c,
                    Err(e) => failed = failed.or(Some(e)),
                }
            }
        }
        failed.map_or(Ok(changed), Err)
    }

    /// `all`: look at every notebook, whatever the server says is behind.
    async fn settle_team(&self, mut h: Arc<Held>, all: bool) -> Result<bool> {
        let team = h.row.id;
        let s = h.admin()?;
        for i in &h.row.invites {
            let (Some(to), Some(_)) = (&i.unsealed, self.own_team_invite(&h, i)) else { continue };
            let Ok(secret) = Secret::open_kept(&i.kept, &team::admin_key(s.identity()), i.id, team) else { continue };
            let sealed = secret.seal_to(i.id, team, to.account, &to.identity).map_err(key_error)?;
            match self.t.cbor::<_, ()>("PUT", &format!("/teams/{team}/invites/{}/secret", i.id), Some(&PutInviteSecret { account: to.account, sealed }), true).await {
                Err(e) if http_status(&e) != Some(404) => return Err(e),
                _ => {}
            }
        }
        let people = !h.row.leaving.is_empty() || h.row.invites.iter().any(|i| i.accepted.is_some()) || !h.doc.outdated(&h.lines).is_empty();
        let all = all || !h.row.leaving.is_empty() || !h.doc.outdated(&h.lines).is_empty();
        if people {
            self.update_team(team, |_, _| Ok(())).await?;
            h = self.held(team).await?;
        }
        let (mut changed, mut failed) = (people, None);
        for b in h.row.notebooks.iter().filter(|b| all || b.todo) {
            // One that cannot be now does not stop the rest.
            match self.align(&h, b.id).await {
                Ok(d) => changed |= d != Settled::default(),
                Err(e) => {
                    folio_log::warn("sync: a team's notebook could not be settled", &[id_field("notebook", b.id), ("error", folio_log::err(&e))]);
                    failed = failed.or(Some(e));
                }
            }
        }
        failed.map_or(Ok(changed), Err)
    }

    /// Make the roster of a notebook of the team say what its document says, a step at a time:
    /// new keys without who is out of it or only reads now, and under the team's identity of now; then in with who is missing.
    pub(crate) async fn align(&self, h: &Arc<Held>, notebook: Uuid) -> Result<Settled> {
        let mut done = Settled::default();
        let mut tries = 0;
        let mut held = h.clone();
        loop {
            let p = self.people_of(notebook).await?;
            // Before the owner changes: an invitation is signed by the one of its moment.
            done.came.extend(self.settle_guests(notebook, None, Some(&held), &p).await?);
            let (r, head, lead) = self.lead_roster(notebook, None, Some(&held)).await?;
            let Lead::Team(h) = &lead else { bail!("not a notebook of the team") };
            let doc = &h.doc;
            let k: TeamBookKeys = self.t.cbor::<(), _>("GET", &format!("/notebooks/{notebook}/team"), None, true).await?;
            let keys = open_all(&k, &lead, notebook, &r)?;

            let want = |a: &Uuid| if h.is_active(a) { doc.role_in(&notebook, a) } else { None };
            let (mut out, mut lower) = (Vec::new(), Vec::new());
            for m in r.current_members().filter(|m| m.account != r.owner) {
                let of_team = doc.member(&m.account).is_some() || doc.signer(&m.account).is_some() || (m.invites.is_empty() && doc.gone.iter().any(|g| g.account == m.account));
                if p.leaving.contains(&m.account) || (of_team && want(&m.account).is_none()) {
                    out.push(m.account);
                } else if of_team && want(&m.account) == Some(Role::Reader) && m.role_now(&r) != Some(Role::Reader) {
                    lower.push(m);
                }
            }
            // What they signed with, now and before.
            let signers = |a: &Uuid| doc.member(a).map(|m| m.identity.ed25519).into_iter().chain(doc.past.iter().filter(|p| p.account == *a).map(|p| p.ed25519)).collect::<Vec<_>>().into_iter();
            let handover = r.owner != doc.owner;
            let mut next = r.next();
            let mut envelopes = Vec::new();
            let mut came = Vec::new();
            if handover || !out.is_empty() || !lower.is_empty() {
                let nk = NotebookKey::generate();
                let gone: Vec<Uuid> = out.iter().copied().chain(handover.then_some(r.owner)).collect();
                next.rotate(&nk, head + 1, &gone);
                for m in &lower {
                    next.set_role(m.account, m.identity, None, Some(Role::Reader));
                }
                if handover {
                    next.owner = doc.owner;
                    next.set_role(doc.owner, doc.identity, None, Some(Role::Owner));
                    envelopes = to_team(doc, notebook, &keys)?;
                }
                envelopes.extend(all_envelopes(&next, &nk)?);
            } else {
                for m in doc.members.iter() {
                    let (now, want) = (r.member(&m.account).and_then(|x| x.role_now(&r)), want(&m.account));
                    let Some(role) = want.filter(|w| now != Some(*w)) else { continue };
                    if now.is_some() {
                        next.set_role(m.account, m.identity, None, Some(role));
                        continue;
                    }
                    let mut member_key = None;
                    if r.own_password {
                        // The password is chosen by who will use it.
                        let ask = k.asks.iter().filter_map(|a| signers(&m.account).find_map(|ed| Ask::verify(a, &ed).ok())).find(|a| a.account == m.account && a.notebook == notebook);
                        let Some(a) = ask else { continue };
                        member_key = Some(a.member_key);
                    }
                    if r.member(&m.account).is_some_and(|x| x.identity != m.identity) {
                        bail!("the notebook lists somebody of the team with another identity key");
                    }
                    if !keys.iter().any(|(e, _)| *e == r.epoch()) {
                        bail!("no key for the current epoch");
                    }
                    next.set_role(m.account, m.identity, member_key, Some(role));
                    let (kind, to) = member_key.map_or((Recipient::Identity, m.identity.x25519), |k| (Recipient::Member, k));
                    envelopes.extend(seal_all(&keys, notebook, m.account, kind, &to)?);
                    came.push(m.account);
                }
                if next.members == r.members {
                    // The name, for who sees it now.
                    let have: Vec<Option<Uuid>> = k.names.iter().map(|n| n.account).collect();
                    let who: Vec<Option<Uuid>> = named(doc, notebook).map_or(vec![None], |w| w.into_iter().map(Some).collect());
                    if have.len() != who.len() || !who.iter().all(|w| have.contains(w)) {
                        let name = k.names.iter().find_map(|n| match n.account {
                            None => h.keys.open_name(h.row.id, notebook, &n.sealed).ok(),
                            Some(a) if a == self.account => self.open_team_name(h.row.id, notebook, &n.sealed),
                            _ => None,
                        });
                        if let Some(name) = name {
                            self.put_team_names(h, notebook, &name).await?;
                        }
                    }
                    return Ok(done);
                }
            }
            tries += 1;
            let signed = next.sign(r.owner, &lead.identity(&r.owner)?.ed25519);
            match self.t.put_roster(notebook, PutRoster { roster: signed, envelopes }).await {
                Ok(()) => {
                    folio_log::info(
                        "sync: a team's notebook follows it",
                        &[id_field("notebook", notebook), ("epoch", (next.epoch() as i64).into()), ("out", out.len().into()), ("in", came.len().into()), ("new_identity", handover.into())],
                    );
                    done.left.extend(out);
                    done.came.extend(came);
                }
                // The notebook moved on, or the team did.
                Err(e) if http_status(&e) == Some(409) && tries < TRIES => {
                    wait(tries).await;
                    held = self.held(h.row.id).await?;
                }
                Err(e) => return Err(e),
            }
            if tries >= TRIES * 2 {
                bail!("the notebook does not settle");
            }
        }
    }
}

/// Unless it says that already.
fn set_book(d: &mut TeamDoc, notebook: Uuid, access: Access, people: &[(Uuid, Role)]) {
    if d.access(&notebook) != access || d.book(&notebook).map_or(&[][..], |b| &b.people) != people {
        d.set_book(notebook, access, people.to_vec());
    }
}

/// Whom the name of the notebook is sealed to one by one; `None`: to the whole team.
fn named(doc: &TeamDoc, notebook: Uuid) -> Option<Vec<Uuid>> {
    (doc.access(&notebook) == Access::Listed).then(|| doc.members.iter().filter(|m| m.role == TeamRole::Admin || doc.role_in(&notebook, &m.account).is_some()).map(|m| m.account).collect())
}

fn seal_all(keys: &[(u32, NotebookKey)], notebook: Uuid, account: Uuid, kind: Recipient, to: &[u8; 32]) -> Result<Vec<EnvelopePut>> {
    keys.iter().map(|(epoch, nk)| Ok(EnvelopePut { account, epoch: *epoch, sealed: roster::seal_envelope(nk, notebook, *epoch, account, kind, to).map_err(key_error)? })).collect()
}

fn to_team(doc: &TeamDoc, notebook: Uuid, keys: &[(u32, NotebookKey)]) -> Result<Vec<EnvelopePut>> {
    seal_all(keys, notebook, doc.owner, Recipient::Identity, &doc.identity.x25519)
}

/// Of a new epoch, for everybody in it.
fn all_envelopes(next: &Roster, nk: &NotebookKey) -> Result<Vec<EnvelopePut>> {
    let epoch = next.epoch();
    Ok(roster::envelopes_for(next, nk, epoch).map_err(key_error)?.into_iter().map(|(account, sealed)| EnvelopePut { account, epoch, sealed }).collect())
}

fn open_all(k: &TeamBookKeys, lead: &Lead, notebook: Uuid, r: &Roster) -> Result<Vec<(u32, NotebookKey)>> {
    let pair = &lead.identity(&r.owner)?.x25519;
    k.envelopes
        .iter()
        .map(|e| {
            let check = r.epoch_info(e.epoch).context("envelope of an unknown epoch")?.key_check;
            Ok((e.epoch, roster::open_envelope(&e.sealed, pair, notebook, e.epoch, r.owner, Recipient::Identity, &check).map_err(key_error)?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_to_a_team_or_to_a_notebook() {
        let (id, s) = (Uuid::new_v4(), Secret::generate());
        let l = link_of("https://cloud.example.test/", id, &s);
        let (base, id2, s2) = read_team_link(&l).unwrap();
        assert_eq!((base.as_str(), id2), ("https://cloud.example.test", id));
        assert_eq!(s.text(), s2.text());
        assert!(crate::read_link(&l).is_none());
        assert!(read_team_link(&l.replace("#t.", "#")).is_none());
    }
}
