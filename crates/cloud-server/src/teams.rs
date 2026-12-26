//! Teams (`folio_cloud_proto::team`, docs/FOLIO_CLOUD_EQUIPOS.md). A team owns notebooks as an account does, with an
//! identity the server only knows the public half of; its people are those of its signed document, which only a Folio of
//! who administrates it writes.
//!
//! The server never waits for a roster to take access away: who is removed, who leaves and who may only read from now on
//! are so in every notebook of the team in the same transaction ([`enforce`]). The rosters and the keys come after, when
//! an admin's Folio signs them ([`Db::leaving`]).
//!
//! `notebooks.owner_id` is the id of one of the team's identities (`team_identities`); a team changes identity when
//! somebody stops administrating it, and its notebooks follow one by one.

use std::collections::HashSet;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse as _;
use folio_cloud_proto::account::{IdentityPublic, SlotKind};
use folio_cloud_proto::api::{
    AcceptTeamInvite, AccountCard, BookName, InviteSent, Person, PutAsk, PutBookNames, PutInvite, PutInviteSecret, PutTeam, Slot, TeamBookKeys, TeamBookRow, TeamInviteGot, TeamInvites, TeamLog,
    TeamLogRow, TeamRow, TeamSpace, Teams, team_log as log,
};
use folio_cloud_proto::crypto::WRAP_OVERHEAD;
use folio_cloud_proto::invite::{KEPT_SECRET, LASTS_MS, SEALED_CARD};
use folio_cloud_proto::opaque;
use folio_cloud_proto::roster::{ENVELOPE_LEN, OwnerPin, Roster};
use folio_cloud_proto::team::{Access, Ask, MAX_PEOPLE, TeamAcceptance, TeamDoc, TeamInvite, TeamRole, valid_name_len};
use folio_cloud_proto::wire::{self, Reject, Role, ServerMsg};
use folio_cloud_proto::Uuid;
use rusqlite::{Connection, OptionalExtension as _, params};

use crate::App;
use crate::account::{body, normalize_email, ready, under_limit};
use crate::admin::db::DAY_MS;
use crate::db::{Db, now_ms, uuid_of};
use crate::http::{HttpErr, Res, cbor, plain};
use crate::hub::Fwd;
use crate::mail::Mail;
use crate::plans::{FREE, Plan};

/// `teams.payer`: who made it, whose plan pays while it administrates it ([`Db::team_payer`]). `team_members`: who has
/// access now; somebody in the document and not here has left. `team_names.account_id` '': sealed with the team's key.
/// `team_asks`: people of a team that chose their password for one of its notebooks, until an admin lets them in.
pub(crate) const SCHEMA_13: &str = "
CREATE TABLE teams (id TEXT PRIMARY KEY, created_at INTEGER NOT NULL, payer TEXT NOT NULL, owner_id TEXT NOT NULL, doc BLOB NOT NULL, version INTEGER NOT NULL);
CREATE TABLE team_identities (id TEXT PRIMARY KEY, team_id TEXT NOT NULL, x25519 BLOB NOT NULL, ed25519 BLOB NOT NULL);
CREATE INDEX team_identities_team ON team_identities(team_id);
CREATE TABLE team_handovers (team_id TEXT, version INTEGER, doc BLOB NOT NULL, PRIMARY KEY (team_id, version));
CREATE TABLE team_members (team_id TEXT, account_id TEXT, role TEXT NOT NULL, added_at INTEGER NOT NULL, PRIMARY KEY (team_id, account_id));
CREATE INDEX team_members_account ON team_members(account_id);
CREATE TABLE team_invites (
  id TEXT PRIMARY KEY, team_id TEXT NOT NULL, at INTEGER NOT NULL, expires_at INTEGER NOT NULL, email TEXT,
  invite BLOB NOT NULL, card BLOB NOT NULL, kept BLOB NOT NULL, sealed BLOB, sealed_for TEXT, accepted BLOB, accepted_by TEXT
);
CREATE INDEX team_invites_team ON team_invites(team_id);
CREATE INDEX team_invites_email ON team_invites(email);
CREATE TABLE team_names (notebook_id TEXT, account_id TEXT, team_id TEXT NOT NULL, sealed BLOB NOT NULL, PRIMARY KEY (notebook_id, account_id)) WITHOUT ROWID;
CREATE TABLE team_asks (notebook_id TEXT, account_id TEXT, member_pub BLOB NOT NULL, ask BLOB NOT NULL, slots BLOB NOT NULL, at INTEGER NOT NULL, PRIMARY KEY (notebook_id, account_id));
CREATE TABLE team_log (id INTEGER PRIMARY KEY, team_id TEXT NOT NULL, at INTEGER NOT NULL, what TEXT NOT NULL, who TEXT NOT NULL, whom TEXT, notebook_id TEXT, role TEXT);
CREATE INDEX team_log_team ON team_log(team_id, at);
";

/// Invitations of a team that wait at once.
const MAX_OPEN: i64 = 100;
/// Invitations an account may send in an hour.
const PER_HOUR: u32 = 30;
/// How long what happened is kept.
const LOG_MS: i64 = 365 * DAY_MS;
/// The most rows of it sent.
const LOG_ROWS: i64 = 1000;

fn team_of(c: &Connection, owner: Uuid) -> Result<Option<Uuid>> {
    Ok(c.query_row("SELECT team_id FROM team_identities WHERE id = ?1", [owner.to_string()], |r| uuid_of(r.get(0)?)).optional()?)
}

fn team_role(c: &Connection, team: Uuid, account: Uuid) -> Result<Option<TeamRole>> {
    let r: Option<String> = c.query_row("SELECT role FROM team_members WHERE team_id = ?1 AND account_id = ?2", [team.to_string(), account.to_string()], |r| r.get(0)).optional()?;
    Ok(r.as_deref().and_then(TeamRole::parse))
}

fn books(c: &Connection, team: Uuid) -> Result<Vec<Uuid>> {
    let mut st = c.prepare("SELECT n.id FROM notebooks n JOIN team_identities i ON i.id = n.owner_id WHERE i.team_id = ?1 AND n.deleted_at IS NULL ORDER BY n.created_at, n.id")?;
    let v = st.query_map([team.to_string()], |r| uuid_of(r.get(0)?))?.collect::<rusqlite::Result<_>>()?;
    Ok(v)
}

fn doc_of(c: &Connection, team: Uuid) -> Result<TeamDoc> {
    let signed: Vec<u8> = c.query_row("SELECT doc FROM teams WHERE id = ?1", [team.to_string()], |r| r.get(0))?;
    Ok(TeamDoc::peek(&signed).context("a stored team")?.1)
}

fn roster_of(c: &Connection, nb: Uuid) -> Result<Roster> {
    let signed: Vec<u8> = c.query_row("SELECT roster FROM notebooks WHERE id = ?1", [nb.to_string()], |r| r.get(0))?;
    Ok(Roster::peek(&signed).context("a stored roster")?.1)
}

fn note(c: &Connection, team: Uuid, who: Uuid, what: &str, whom: Option<Uuid>, notebook: Option<Uuid>, role: Option<&str>) -> Result<()> {
    c.execute(
        "INSERT INTO team_log(team_id, at, what, who, whom, notebook_id, role) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![team.to_string(), now_ms(), what, who.to_string(), whom.map(|a| a.to_string()), notebook.map(|n| n.to_string()), role],
    )?;
    Ok(())
}

/// Take a member out of a notebook at once. It is still in the roster: an owner's Folio changes the keys.
pub(crate) fn cut(c: &Connection, nb: Uuid, account: Uuid) -> Result<()> {
    let p = [nb.to_string(), account.to_string()];
    c.execute("INSERT OR REPLACE INTO departures(notebook_id, account_id, at) VALUES (?1, ?2, ?3)", params![p[0], p[1], now_ms()])?;
    for t in ["members", "member_slots", "notebook_key_envelopes", "notebook_names", "team_asks"] {
        c.execute(&format!("DELETE FROM {t} WHERE notebook_id = ?1 AND account_id = ?2"), [&p[0], &p[1]])?;
    }
    c.execute("DELETE FROM opaque_records WHERE owner = ?1", [opaque::owner_notebook(nb, account)])?;
    Ok(())
}

/// Whatever the `roster` of `nb` says, nobody of the team is more in it than the team's document. Who is out of it now.
fn enforce(c: &Connection, team: Uuid, doc: &TeamDoc, nb: Uuid, roster: &Roster, out: &[Uuid]) -> Result<Vec<Uuid>> {
    let mut st = c.prepare("SELECT account_id, role FROM members WHERE notebook_id = ?1 AND role <> 'owner'")?;
    let now: Vec<(Uuid, String)> = st.query_map([nb.to_string()], |r| Ok((uuid_of(r.get(0)?)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut cuts = Vec::new();
    for (account, role) in now {
        let most = match (doc.member(&account), out.contains(&account)) {
            (None, false) => continue, // somebody from outside, with an invitation to this notebook
            (Some(_), false) if team_role(c, team, account)?.is_some() => doc.role_in(&nb, &account),
            _ => None,
        };
        match most {
            None => {
                cut(c, nb, account)?;
                cuts.push(account);
            }
            // (what the roster says, if it is less; it also gives back what a change undone since had lowered)
            Some(most) => {
                let signed = roster.member(&account).and_then(|m| m.role_now(roster)).unwrap_or(Role::Reader);
                let now = if most == Role::Reader { most } else { signed };
                if now.as_str() != role {
                    c.execute("UPDATE members SET role = ?3 WHERE notebook_id = ?1 AND account_id = ?2", [&nb.to_string(), &account.to_string(), now.as_str()])?;
                }
            }
        }
    }
    Ok(cuts)
}

/// After a new roster of `nb`: what the team's document says still rules, and who had asked to come in has its slots.
pub(crate) fn after_roster(tx: &Connection, nb: Uuid, roster: &Roster) -> Result<()> {
    let mut st = tx.prepare("SELECT account_id, member_pub, slots FROM team_asks WHERE notebook_id = ?1")?;
    let asks: Vec<(Uuid, Vec<u8>, Vec<u8>)> = st.query_map([nb.to_string()], |r| Ok((uuid_of(r.get(0)?)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    for (account, key, slots) in asks {
        let p = [nb.to_string(), account.to_string()];
        if roster.member(&account).is_some_and(|m| m.role_now(roster).is_some() && m.member_key.is_some_and(|k| k[..] == key[..])) {
            tx.execute("DELETE FROM member_slots WHERE notebook_id = ?1 AND account_id = ?2", [&p[0], &p[1]])?;
            for s in wire::decode::<Vec<Slot>>(&slots)? {
                tx.execute("INSERT INTO member_slots(notebook_id, account_id, kind, wrapped) VALUES (?1, ?2, ?3, ?4)", params![p[0], p[1], s.kind.text(), s.wrapped])?;
            }
            tx.execute("DELETE FROM team_asks WHERE notebook_id = ?1 AND account_id = ?2", [&p[0], &p[1]])?;
        }
    }
    if let Some(team) = team_of(tx, roster.owner)? {
        enforce(tx, team, &doc_of(tx, team)?, nb, roster, &[])?;
    }
    Ok(())
}

/// What [`Db::put_team`] changed, for who is connected.
#[derive(Default)]
struct Changed {
    /// (notebook, who is out of it)
    cut: Vec<(Uuid, Uuid)>,
    books: Vec<Uuid>,
    people: Vec<Uuid>,
}

impl Changed {
    fn tell(self, app: &App) {
        for (nb, account) in self.cut {
            app.hub.drop_account(nb, account);
        }
        for nb in self.books {
            app.hub.forward(nb, 0, Fwd::MemberChanged { notebook: nb });
        }
        for a in self.people {
            app.hub.notify(a, ServerMsg::InvitesChanged);
        }
    }
}

struct TeamState {
    owner: Uuid,
    doc: Vec<u8>,
    version: u64,
}

struct Invited {
    team: Uuid,
    expires_at: i64,
    email: Option<String>,
    invite: Vec<u8>,
    card: Vec<u8>,
    sealed: Option<Vec<u8>>,
    accepted_by: Option<Uuid>,
}

type Answer<T> = Result<Result<T, HttpErr>>;

impl Db {
    /// The team `owner` is an identity of.
    pub(crate) fn team_of(&self, owner: Uuid) -> Result<Option<Uuid>> {
        team_of(&self.conn, owner)
    }

    pub(crate) fn team_identity(&self, owner: Uuid) -> Result<Option<IdentityPublic>> {
        let keys: Option<(Vec<u8>, Vec<u8>)> = self.conn.query_row("SELECT x25519, ed25519 FROM team_identities WHERE id = ?1", [owner.to_string()], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        Ok(keys.and_then(|(x, e)| Some(IdentityPublic { x25519: x.try_into().ok()?, ed25519: e.try_into().ok()? })))
    }

    pub(crate) fn team_role(&self, team: Uuid, account: Uuid) -> Result<Option<TeamRole>> {
        team_role(&self.conn, team, account)
    }

    /// The owner of the notebook, if `account` does what an owner does: it owns it, or administrates the team that does.
    pub(crate) fn leads(&self, nb: Uuid, account: Uuid) -> Result<Option<Uuid>> {
        let Some(owner) = self.owner_of(nb)? else { return Ok(None) };
        if owner == account {
            return Ok(Some(owner));
        }
        let Some(team) = self.team_of(owner)? else { return Ok(None) };
        Ok((self.team_role(team, account)? == Some(TeamRole::Admin)).then_some(owner))
    }

    /// Whose Folio signs for `owner`: itself, or the admins of the team.
    pub(crate) fn leaders(&self, owner: Uuid) -> Result<Vec<Uuid>> {
        match self.team_of(owner)? {
            None => Ok(vec![owner]),
            Some(team) => Ok(self.people_of(team)?.into_iter().filter(|(_, r)| *r == TeamRole::Admin).map(|(a, _)| a).collect()),
        }
    }

    /// The admins of the teams an account is in.
    pub(crate) fn team_leaders_of(&self, account: Uuid) -> Result<Vec<Uuid>> {
        let mut st = self.conn.prepare("SELECT DISTINCT a.account_id FROM team_members m JOIN team_members a ON a.team_id = m.team_id AND a.role = 'admin' WHERE m.account_id = ?1")?;
        let v = st.query_map([account.to_string()], |r| uuid_of(r.get(0)?))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Who has access, the oldest first.
    fn people_of(&self, team: Uuid) -> Result<Vec<(Uuid, TeamRole)>> {
        let mut st = self.conn.prepare("SELECT account_id, role FROM team_members WHERE team_id = ?1 ORDER BY added_at, account_id")?;
        let v: Vec<(Uuid, String)> = st.query_map([team.to_string()], |r| Ok((uuid_of(r.get(0)?)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v.into_iter().filter_map(|(a, r)| Some((a, TeamRole::parse(&r)?))).collect())
    }

    fn team(&self, team: Uuid) -> Result<Option<TeamState>> {
        Ok(self
            .conn
            .query_row("SELECT owner_id, doc, version FROM teams WHERE id = ?1", [team.to_string()], |r| Ok(TeamState { owner: uuid_of(r.get(0)?)?, doc: r.get(1)?, version: r.get::<_, i64>(2)? as u64 }))
            .optional()?)
    }

    /// The identity the team has now, or why `account` cannot act for it.
    fn administrates(&self, team: Uuid, account: Uuid) -> Answer<TeamState> {
        Ok(match (self.team(team)?, self.team_role(team, account)?) {
            (Some(t), Some(TeamRole::Admin)) => Ok(t),
            (Some(_), Some(_)) => Err(plain(StatusCode::FORBIDDEN, "only who administrates the team")),
            _ => Err(plain(StatusCode::NOT_FOUND, "no such team")),
        })
    }

    // -------------------------------------------------------------- space

    /// Whether `account`'s plan pays for `team` (`None`: a new one). One given to an account pays for one team; what
    /// everybody has (a server of one's own) is no subscription, and is not counted.
    fn can_pay(&self, account: Uuid, team: Option<Uuid>) -> Result<Option<Plan>> {
        let (id, plan) = self.plan_of(account)?;
        if !plan.team || !self.is_active(account)? {
            return Ok(None);
        }
        let paying: Option<Uuid> = self
            .conn
            .query_row(
                "SELECT t.id FROM teams t JOIN team_members m ON m.team_id = t.id AND m.account_id = t.payer WHERE t.payer = ?1 AND m.role = 'admin' ORDER BY t.created_at LIMIT 1",
                [account.to_string()],
                |r| uuid_of(r.get(0)?),
            )
            .optional()?;
        Ok((id == FREE || paying.is_none() || paying == team).then_some(plan))
    }

    /// Whose plan the team is on: who made it, or, if that is no longer so, another admin who can pay.
    fn team_payer(&self, team: Uuid) -> Result<Option<(Uuid, Plan)>> {
        let first: Uuid = self.conn.query_row("SELECT payer FROM teams WHERE id = ?1", [team.to_string()], |r| uuid_of(r.get(0)?))?;
        let mut admins: Vec<Uuid> = self.people_of(team)?.into_iter().filter(|(_, r)| *r == TeamRole::Admin).map(|(a, _)| a).collect();
        admins.sort_by_key(|a| *a != first);
        for a in admins {
            if let Some(p) = self.can_pay(a, Some(team))? {
                return Ok(Some((a, p)));
            }
        }
        Ok(None)
    }

    /// The plan that rules what `owner` has (its history).
    pub(crate) fn plan_for(&self, owner: Uuid) -> Result<Plan> {
        match self.team_of(owner)? {
            None => Ok(self.plan_of(owner)?.1),
            Some(t) => match self.team_payer(t)? {
                Some((_, p)) => Ok(p),
                None => Ok(self.plan(FREE)?.unwrap_or_default()),
            },
        }
    }

    /// The plan a team is paid with, if somebody pays it.
    pub(crate) fn team_plan(&self, team: Uuid) -> Result<Option<Plan>> {
        Ok(self.team_payer(team)?.map(|x| x.1))
    }

    pub(crate) fn team_used(&self, team: Uuid) -> Result<u64> {
        let n: i64 = self.conn.query_row(
            "SELECT COALESCE(SUM(n.bytes), 0) FROM notebooks n JOIN team_identities i ON i.id = n.owner_id WHERE i.team_id = ?1 AND n.deleted_at IS NULL",
            [team.to_string()],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as u64)
    }

    /// `default`: the space of a plan that says none.
    pub(crate) fn team_space(&self, team: Uuid, default: u64) -> Result<TeamSpace> {
        // Who edits: people of the team, and those from outside that write in some notebook of it.
        let editors: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM (
               SELECT account_id FROM team_members WHERE team_id = ?1 AND role <> 'reader'
               UNION SELECT m.account_id FROM members m JOIN notebooks n ON n.id = m.notebook_id JOIN team_identities i ON i.id = n.owner_id
                 WHERE i.team_id = ?1 AND n.deleted_at IS NULL AND m.role = 'editor')",
            [team.to_string()],
            |r| r.get(0),
        )?;
        let used_bytes = self.team_used(team)?;
        let payer = self.team_payer(team)?;
        let per_person = match &payer {
            Some((_, p)) => p.space.map_or_else(|| self.default_limit(default), Ok)?,
            None => 0,
        };
        let seats = payer.as_ref().map(|(a, _)| self.seats_of(*a)).transpose()?.flatten();
        let mut quota_bytes = per_person.saturating_mul(seats.map_or(editors.max(0) as u64, u64::from));
        if let Some(all) = self.policy.space_max {
            quota_bytes = quota_bytes.min(used_bytes.saturating_add(all.saturating_sub(self.all_used()?)));
        }
        Ok(TeamSpace { used_bytes, quota_bytes, per_person, editors: editors.max(0) as u32, payer: payer.map(|p| p.0), seats })
    }

    /// How many more may edit; `None`: as many as they are.
    fn seats_left(&self, team: Uuid) -> Result<Option<u32>> {
        let s = self.team_space(team, 0)?;
        Ok(s.seats.map(|n| n.saturating_sub(s.editors)))
    }

    // -------------------------------------------------------------- the document

    /// Make a team, or change it with the next version of its document.
    fn put_team(&mut self, team: Option<Uuid>, me: Uuid, signed: &[u8]) -> Answer<(Uuid, Changed)> {
        let bad = |m: &str| Ok(Err(plain(StatusCode::BAD_REQUEST, m)));
        let moved_on = || Ok(Err(plain(StatusCode::CONFLICT, "the team moved on: fetch it and try again")));
        let (id, prev, doc) = match team {
            None => {
                let doc = match TeamDoc::peek(signed) {
                    Ok((_, d)) => d,
                    Err(e) => return bad(&format!("team: {e}")),
                };
                if let Err(e) = TeamDoc::verify(signed, doc.team, None, &[]) {
                    return bad(&format!("team: {e}"));
                }
                if doc.version != 1 || doc.members.len() != 1 || doc.members[0].account != me || !(doc.former.is_empty() && doc.gone.is_empty() && doc.books.is_empty()) {
                    return bad("a new team is version 1, with who makes it alone");
                }
                if self.can_pay(me, None)?.is_none() {
                    let has = self.plan_of(me)?.1.team;
                    return Ok(Err(if has { plain(StatusCode::CONFLICT, "the plan pays for a team already") } else { plain(StatusCode::FORBIDDEN, "the plan has no teams") }));
                }
                if self.team(doc.team)?.is_some() {
                    return Ok(Err(plain(StatusCode::CONFLICT, "team id taken")));
                }
                (doc.team, None, doc)
            }
            Some(id) => {
                let t = match self.administrates(id, me)? {
                    Ok(t) => t,
                    Err(e) => return Ok(Err(e)),
                };
                let identity = self.team_identity(t.owner)?.context("a team without its identity")?;
                let pin = OwnerPin { account: t.owner, ed25519: identity.ed25519, version: t.version, handed_by: None };
                let doc = match TeamDoc::verify(signed, id, Some(&pin), &[]) {
                    Ok((d, _)) => d,
                    Err(folio_cloud_proto::team::TeamError::Rollback { .. } | folio_cloud_proto::team::TeamError::BadSigner) => return moved_on(),
                    Err(e) => return bad(&format!("team: {e}")),
                };
                if doc.version != t.version + 1 {
                    return moved_on();
                }
                let prev = TeamDoc::peek(&t.doc)?.1;
                let demoted = prev.admins().any(|m| doc.member(&m.account).is_none_or(|n| n.role != TeamRole::Admin));
                if demoted && doc.owner == prev.owner {
                    return bad("somebody stopped administrating the team: it needs another identity");
                }
                (id, Some(prev), doc)
            }
        };
        let handed = prev.as_ref().is_none_or(|p| p.owner != doc.owner);
        if handed && (self.team_of(doc.owner)?.is_some() || self.identity_of(doc.owner)?.is_some()) {
            return Ok(Err(plain(StatusCode::CONFLICT, "identity id taken")));
        }
        // Who comes in said yes, and with the identity its account has.
        let mut came = Vec::new();
        for m in &doc.members {
            if !self.has_been(m.account, &m.identity)? {
                return bad("a member with another identity");
            }
            if prev.is_none() || self.team_role(id, m.account)?.is_some() {
                continue;
            }
            let mut st = self.conn.prepare_cached("SELECT id FROM team_invites WHERE team_id = ?1 AND accepted_by = ?2")?;
            let yes: Vec<Uuid> = st.query_map([id.to_string(), m.account.to_string()], |r| uuid_of(r.get(0)?))?.collect::<rusqlite::Result<_>>()?;
            if !yes.iter().any(|i| m.invites.contains(i)) {
                return bad("somebody who did not accept, or left");
            }
            came.push(m.account);
        }
        let before = self.people_of(id)?;
        let edits = |r: TeamRole| r != TeamRole::Reader;
        let more = doc.members.iter().filter(|m| edits(m.role)).count().saturating_sub(before.iter().filter(|(_, r)| edits(*r)).count());
        if prev.is_some() && more > 0 && self.seats_left(id)?.is_some_and(|n| more > n as usize) {
            return Ok(Err(plain(StatusCode::PAYMENT_REQUIRED, "nobody else can edit with what the team pays")));
        }
        let all = books(&self.conn, id)?;

        let most = self.most_editors;
        let tx = self.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let t = id.to_string();
        tx.execute(
            "INSERT INTO teams(id, created_at, payer, owner_id, doc, version) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET owner_id = excluded.owner_id, doc = excluded.doc, version = excluded.version",
            params![t, now_ms(), me.to_string(), doc.owner.to_string(), signed, doc.version as i64],
        )?;
        if handed {
            tx.execute("INSERT INTO team_identities(id, team_id, x25519, ed25519) VALUES (?1, ?2, ?3, ?4)", params![doc.owner.to_string(), t, doc.identity.x25519.to_vec(), doc.identity.ed25519.to_vec()])?;
            if prev.is_some() {
                tx.execute("INSERT INTO team_handovers(team_id, version, doc) VALUES (?1, ?2, ?3)", params![t, doc.version as i64, signed])?;
            }
        }
        let removed: Vec<Uuid> = before.iter().map(|(a, _)| *a).filter(|a| doc.member(a).is_none()).collect();
        for a in &removed {
            tx.execute("DELETE FROM team_members WHERE team_id = ?1 AND account_id = ?2", [&t, &a.to_string()])?;
            note(&tx, id, me, log::REMOVED, Some(*a), None, None)?;
        }
        for m in &doc.members {
            tx.execute(
                "INSERT INTO team_members(team_id, account_id, role, added_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(team_id, account_id) DO UPDATE SET role = excluded.role",
                params![t, m.account.to_string(), m.role.as_str(), now_ms()],
            )?;
            for i in &m.invites {
                tx.execute("DELETE FROM team_invites WHERE id = ?1 AND team_id = ?2", [&i.to_string(), &t])?;
            }
            if came.contains(&m.account) {
                note(&tx, id, m.account, log::CAME, None, None, Some(m.role.as_str()))?;
            } else if before.iter().any(|(a, r)| *a == m.account && *r != m.role) {
                note(&tx, id, me, log::ROLE, Some(m.account), None, Some(m.role.as_str()))?;
            }
        }
        // An invitation is signed by the identity of its moment.
        if handed {
            tx.execute("DELETE FROM team_invites WHERE team_id = ?1", [&t])?;
        }
        match &prev {
            None => note(&tx, id, me, log::CREATED, None, None, None)?,
            Some(p) => {
                if p.about != doc.about && p.older_keys.len() == doc.older_keys.len() && !handed {
                    note(&tx, id, me, log::RENAMED, None, None, None)?;
                }
                for nb in &all {
                    if p.book(nb) != doc.book(nb) && removed.is_empty() {
                        note(&tx, id, me, log::ACCESS, None, Some(*nb), None)?;
                    }
                }
            }
        }
        let mut done = Changed::default();
        for nb in all {
            let cuts = crate::license::within(&tx, most, || enforce(&tx, id, &doc, nb, &roster_of(&tx, nb)?, &removed))?;
            done.cut.extend(cuts.iter().map(|a| (nb, *a)));
            done.books.push(nb);
        }
        tx.commit()?;
        done.people = doc.members.iter().map(|m| m.account).chain(removed).collect();
        Ok(Ok((id, done)))
    }

    /// Whether the team would have nobody to administrate it without `account`. Who is suspended or going does not count.
    fn last_admin(&self, team: Uuid, account: Uuid) -> Result<bool> {
        let people = self.people_of(team)?;
        if !people.contains(&(account, TeamRole::Admin)) {
            return Ok(false);
        }
        for (a, r) in people {
            if a != account && r == TeamRole::Admin && self.is_active(a)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn teams_of(&self, account: Uuid) -> Result<Vec<Uuid>> {
        let mut st = self.conn.prepare("SELECT team_id FROM team_members WHERE account_id = ?1 ORDER BY added_at, team_id")?;
        let v = st.query_map([account.to_string()], |r| uuid_of(r.get(0)?))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Whether other people would be left in a team nobody administrates if the account went.
    pub(crate) fn holds_a_team(&self, account: Uuid) -> Result<bool> {
        for t in self.teams_of(account)? {
            if self.last_admin(t, account)? && self.people_of(t)?.len() > 1 {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Out of the team and of all its notebooks at once; the document and the keys follow.
    fn leave_team(&mut self, team: Uuid, account: Uuid) -> Result<Changed> {
        let mut done = Changed { people: vec![account], ..Default::default() };
        let all = books(&self.conn, team)?;
        let tx = self.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for nb in all {
            if tx.query_row("SELECT EXISTS(SELECT 1 FROM members WHERE notebook_id = ?1 AND account_id = ?2)", [nb.to_string(), account.to_string()], |r| r.get(0))? {
                cut(&tx, nb, account)?;
                done.cut.push((nb, account));
                done.books.push(nb);
            }
            tx.execute("DELETE FROM team_asks WHERE notebook_id = ?1 AND account_id = ?2", [nb.to_string(), account.to_string()])?;
        }
        tx.execute("DELETE FROM team_members WHERE team_id = ?1 AND account_id = ?2", [team.to_string(), account.to_string()])?;
        tx.execute("DELETE FROM team_names WHERE team_id = ?1 AND account_id = ?2", [team.to_string(), account.to_string()])?;
        note(&tx, team, account, log::LEFT, None, None, None)?;
        tx.commit()?;
        done.people.extend(self.people_of(team)?.into_iter().map(|(a, _)| a));
        Ok(done)
    }

    /// An account goes for good: out of its teams. Returns the notebooks of those it was alone in, which go with it.
    pub(crate) fn purge_teams_of(&mut self, account: Uuid) -> Result<Vec<Uuid>> {
        let mut gone = Vec::new();
        for t in self.teams_of(account)? {
            if self.people_of(t)?.len() == 1 {
                gone.extend(books(&self.conn, t)?);
                for nb in books(&self.conn, t)? {
                    self.delete_notebook(nb)?;
                }
                self.delete_team(t)?;
            } else {
                self.leave_team(t, account)?;
            }
        }
        Ok(gone)
    }

    fn delete_team(&mut self, team: Uuid) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM teams WHERE id = ?1", [team.to_string()])?;
        for t in ["team_identities", "team_handovers", "team_members", "team_invites", "team_names", "team_log"] {
            tx.execute(&format!("DELETE FROM {t} WHERE team_id = ?1"), [team.to_string()])?;
        }
        tx.commit()?;
        Ok(())
    }

    // -------------------------------------------------------------- reading it

    fn team_row(&self, team: Uuid, me: Uuid, default: u64) -> Result<TeamRow> {
        let t = self.team(team)?.context("no such team")?;
        let doc = TeamDoc::peek(&t.doc)?.1;
        let people = self.people_of(team)?;
        let admin = people.contains(&(me, TeamRole::Admin));
        let mut st = self.conn.prepare("SELECT doc FROM team_handovers WHERE team_id = ?1 ORDER BY version")?;
        let handovers = st.query_map([team.to_string()], |r| r.get::<_, Vec<u8>>(0))?.map(|d| Ok(d?.into())).collect::<rusqlite::Result<_>>()?;
        let mut st = self.conn.prepare("SELECT a.id, a.email, a.display_name FROM team_members m JOIN accounts a ON a.id = m.account_id WHERE m.team_id = ?1 AND a.deleted_at IS NULL ORDER BY m.added_at, a.id")?;
        let emails = st.query_map([team.to_string()], |r| Ok(Person { account: uuid_of(r.get(0)?)?, email: r.get(1)?, name: r.get(2)? }))?.collect::<rusqlite::Result<_>>()?;
        let mut st = self.conn.prepare(
            "SELECT n.id, n.own_password, n.bytes, COALESCE(n.changed_at, n.created_at), m.role,
               COALESCE((SELECT sealed FROM team_names x WHERE x.notebook_id = n.id AND x.account_id = ?2), (SELECT sealed FROM team_names x WHERE x.notebook_id = n.id AND x.account_id = '')),
               EXISTS(SELECT 1 FROM team_asks k WHERE k.notebook_id = n.id AND k.account_id = ?2)
             FROM notebooks n JOIN team_identities i ON i.id = n.owner_id LEFT JOIN members m ON m.notebook_id = n.id AND m.account_id = ?2
             WHERE i.team_id = ?1 AND n.deleted_at IS NULL ORDER BY n.created_at, n.id",
        )?;
        let mut notebooks = st
            .query_map([team.to_string(), me.to_string()], |r| {
                Ok(TeamBookRow {
                    id: uuid_of(r.get(0)?)?,
                    own_password: r.get(1)?,
                    bytes: r.get::<_, i64>(2)?.max(0) as u64,
                    changed_ms: r.get(3)?,
                    role: r.get::<_, Option<String>>(4)?.as_deref().and_then(Role::parse),
                    name: r.get(5)?,
                    asked: r.get(6)?,
                    todo: false,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if admin {
            for b in &mut notebooks {
                b.todo = self.unfinished(&doc, &people, b)?;
            }
        }
        Ok(TeamRow {
            id: team,
            handovers,
            people: emails,
            // One it is not let into is not said to be there.
            notebooks: notebooks.into_iter().filter(|b| admin || b.role.is_some() || doc.role_in(&b.id, &me).is_some()).collect(),
            space: self.team_space(team, default)?,
            invites: if admin { self.team_sent(team)? } else { Vec::new() },
            leaving: if admin { doc.members.iter().map(|m| m.account).filter(|a| !people.iter().any(|(p, _)| p == a)).collect() } else { Vec::new() },
            lines: self.lines(doc.members.iter().map(|m| m.account).chain(doc.gone.iter().map(|g| g.account)))?,
            doc: t.doc,
        })
    }

    /// Whether an admin's Folio has something to sign or to seal in the notebook. Only to save it asking for each one.
    fn unfinished(&self, doc: &TeamDoc, people: &[(Uuid, TeamRole)], b: &TeamBookRow) -> Result<bool> {
        let nb = b.id;
        if self.owner_of(nb)? != Some(doc.owner) || !self.leaving(nb)?.is_empty() || self.sent(nb)?.iter().any(|i| i.accepted.is_some() || i.unsealed.is_some()) {
            return Ok(true);
        }
        let ids = |sql: &str| -> Result<HashSet<String>> { Ok(self.conn.prepare(sql)?.query_map([nb.to_string()], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?) };
        let asks = ids("SELECT account_id FROM team_asks WHERE notebook_id = ?1")?;
        let named = ids("SELECT account_id FROM team_names WHERE notebook_id = ?1")?;
        let roster = roster_of(&self.conn, nb)?;
        // Somebody in it changed their identity: other keys.
        for m in roster.current_members().filter(|m| m.account != roster.owner) {
            if self.identity_of(m.account)?.is_some_and(|i| i != m.identity) {
                return Ok(true);
            }
        }
        for (a, _) in people {
            let (now, want) = (roster.member(a).and_then(|m| m.role_now(&roster)), doc.role_in(&nb, a));
            // It has to choose its password first.
            let waits = now.is_none() && b.own_password && !asks.contains(&a.to_string());
            if now != want && !waits {
                return Ok(true);
            }
        }
        let want: HashSet<String> = match doc.access(&nb) {
            Access::Listed => doc.members.iter().filter(|m| m.role == TeamRole::Admin || doc.role_in(&nb, &m.account).is_some()).map(|m| m.account.to_string()).collect(),
            _ => HashSet::from([String::new()]),
        };
        Ok(!named.is_empty() && named != want)
    }

    fn team_log(&self, team: Uuid, me: Uuid) -> Result<Vec<TeamLogRow>> {
        let mut st = self.conn.prepare(
            "SELECT l.at, l.what, l.who, a.email, l.whom, b.email, l.notebook_id, l.role,
               COALESCE((SELECT sealed FROM team_names x WHERE x.notebook_id = l.notebook_id AND x.account_id = ?2), (SELECT sealed FROM team_names x WHERE x.notebook_id = l.notebook_id AND x.account_id = ''))
             FROM team_log l LEFT JOIN accounts a ON a.id = l.who AND a.deleted_at IS NULL LEFT JOIN accounts b ON b.id = l.whom AND b.deleted_at IS NULL
             WHERE l.team_id = ?1 AND l.at > ?3 ORDER BY l.id DESC LIMIT ?4",
        )?;
        let id = |s: Option<String>| s.map(uuid_of).transpose();
        let v = st
            .query_map(params![team.to_string(), me.to_string(), now_ms() - LOG_MS, LOG_ROWS], |r| {
                Ok(TeamLogRow {
                    at_ms: r.get(0)?,
                    what: r.get(1)?,
                    who: uuid_of(r.get(2)?)?,
                    who_email: r.get(3)?,
                    whom: id(r.get(4)?)?,
                    whom_email: r.get(5)?,
                    notebook: id(r.get(6)?)?,
                    role: r.get(7)?,
                    name: r.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Note what happened to a notebook of a team, if it is of one.
    pub(crate) fn note_book(&self, owner: Uuid, who: Uuid, what: &str, whom: Option<Uuid>, nb: Uuid, role: Option<&str>) -> Result<()> {
        match self.team_of(owner)? {
            Some(t) => note(&self.conn, t, who, what, whom, Some(nb), role),
            None => Ok(()),
        }
    }

    /// What happened longer than a year ago, invitations nobody took, and the names of notebooks nothing speaks of.
    pub(crate) fn purge_team_log(&self) -> Result<()> {
        self.conn.execute("DELETE FROM team_log WHERE at <= ?1", [now_ms() - LOG_MS])?;
        self.conn.execute("DELETE FROM team_invites WHERE accepted IS NULL AND expires_at <= ?1", [now_ms()])?;
        self.conn.execute(
            "DELETE FROM team_names WHERE notebook_id IN (SELECT id FROM notebooks WHERE deleted_at IS NOT NULL) AND NOT EXISTS(SELECT 1 FROM team_log l WHERE l.notebook_id = team_names.notebook_id)",
            [],
        )?;
        Ok(())
    }

    // -------------------------------------------------------------- invitations

    fn team_sent(&self, team: Uuid) -> Result<Vec<InviteSent>> {
        type Row = (InviteSent, Option<String>, Option<String>);
        let mut st = self.conn.prepare("SELECT id, invite, kept, email, accepted, accepted_by, sealed_for FROM team_invites WHERE team_id = ?1 AND (accepted IS NOT NULL OR expires_at > ?2) ORDER BY at")?;
        let rows: Vec<Row> = st
            .query_map(params![team.to_string(), now_ms()], |r| {
                Ok((InviteSent { id: uuid_of(r.get(0)?)?, invite: r.get(1)?, kept: r.get(2)?, email: r.get(3)?, unsealed: None, accepted: r.get(4)?, accepted_by: None }, r.get(5)?, r.get(6)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut out = Vec::new();
        for (mut i, by, sealed_for) in rows {
            if let Some(by) = by.and_then(|b| Uuid::try_parse(&b).ok()) {
                i.accepted_by = self.email_of(by)?;
            } else if let (Some(e), None) = (&i.email, sealed_for)
                && let Some(account) = self.account_by_email(e)?
            {
                i.unsealed = self.identity_of(account)?.map(|identity| AccountCard { account, identity });
            }
            out.push(i);
        }
        Ok(out)
    }

    /// The teams with an invitation to the account of which it has not got the secret: who administrates them.
    pub(crate) fn team_inviters_of(&self, account: Uuid) -> Result<Vec<Uuid>> {
        let mut st = self.conn.prepare(
            "SELECT DISTINCT m.account_id FROM team_invites i JOIN accounts a ON a.email = i.email JOIN team_members m ON m.team_id = i.team_id AND m.role = 'admin' WHERE a.id = ?1 AND i.sealed_for IS NULL",
        )?;
        let v = st.query_map([account.to_string()], |r| uuid_of(r.get(0)?))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    fn team_invite(&self, id: Uuid) -> Result<Option<Invited>> {
        Ok(self
            .conn
            .query_row("SELECT team_id, expires_at, email, invite, card, sealed, accepted_by FROM team_invites WHERE id = ?1", [id.to_string()], |r| {
                Ok(Invited {
                    team: uuid_of(r.get(0)?)?,
                    expires_at: r.get(1)?,
                    email: r.get(2)?,
                    invite: r.get(3)?,
                    card: r.get(4)?,
                    sealed: r.get(5)?,
                    accepted_by: r.get::<_, Option<String>>(6)?.map(uuid_of).transpose()?,
                })
            })
            .optional()?)
    }

    /// If `account` may see it: it is for its address or for whoever has the link, and nobody else said yes.
    fn team_invite_for(&self, id: Uuid, account: Uuid) -> Result<Option<Invited>> {
        let Some(s) = self.team_invite(id)? else { return Ok(None) };
        let mine = match (s.accepted_by, &s.email) {
            (Some(a), _) => a == account,
            (None, Some(e)) => s.expires_at > now_ms() && self.email_of(account)?.as_ref() == Some(e),
            (None, None) => s.expires_at > now_ms(),
        };
        Ok(mine.then_some(s))
    }

    fn team_got(&self, id: Uuid, s: Invited, account: Uuid) -> Result<Option<TeamInviteGot>> {
        let Some(t) = self.team(s.team)? else { return Ok(None) };
        let Some(identity) = self.team_identity(t.owner)? else { return Ok(None) };
        Ok(Some(TeamInviteGot {
            id,
            team: s.team,
            invite: s.invite,
            card: s.card,
            sealed: s.sealed,
            owner: AccountCard { account: t.owner, identity },
            members: self.people_of(s.team)?.len() as u32,
            notebooks: books(&self.conn, s.team)?.len() as u32,
            waiting: s.accepted_by == Some(account),
        }))
    }

    /// A handover of a notebook to a team or from one, or why not. (Between accounts: `put_roster`.)
    pub(crate) fn may_hand(&self, nb: Uuid, from: Uuid, to: Uuid, me: Uuid, default: u64) -> Answer<()> {
        let Some(team) = self.team_of(to)? else { return Ok(Ok(())) };
        if self.team(team)?.is_none_or(|t| t.owner != to) {
            return Ok(Err(plain(StatusCode::CONFLICT, "the team has another identity now: fetch it and try again")));
        }
        // From one identity of the team to the next.
        if self.team_of(from)? == Some(team) {
            return Ok(Ok(()));
        }
        if !matches!(self.team_role(team, me)?, Some(TeamRole::Admin | TeamRole::Editor)) {
            return Ok(Err(plain(StatusCode::FORBIDDEN, "only who edits in the team brings notebooks to it")));
        }
        let s = self.team_space(team, default)?;
        if s.used_bytes.saturating_add(self.notebook_bytes(nb)?) > s.quota_bytes {
            return Ok(Err(plain(StatusCode::UNPROCESSABLE_ENTITY, "the team has no room for the notebook")));
        }
        Ok(Ok(()))
    }
}

fn bad(what: &str) -> HttpErr {
    plain(StatusCode::BAD_REQUEST, what)
}

fn gone() -> HttpErr {
    plain(StatusCode::NOT_FOUND, "there is no such invitation: it was used, withdrawn or is over")
}

fn done() -> Res {
    Ok(StatusCode::OK.into_response())
}

// ------------------------------------------------------------------ the team

pub async fn list(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = ready(&app, &headers).await?;
    let quota = app.cfg.quota_bytes;
    let teams = app.db(move |db| db.teams_of(who.account)?.into_iter().map(|t| db.team_row(t, who.account, quota)).collect::<Result<Vec<_>>>()).await?;
    Ok(cbor(wire::encode(&Teams { teams })))
}

async fn write(app: Arc<App>, headers: HeaderMap, team: Option<Uuid>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: PutTeam = body(&b)?;
    let (id, changed) = app.db(move |db| db.put_team(team, who.account, &req.doc)).await??;
    folio_log::info("cloud: team written", &[("team", folio_log::text(id.to_string())), ("new", team.is_none().into()), ("taken_out", changed.cut.len().into())]);
    changed.tell(&app);
    done()
}

pub async fn create(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    write(app, headers, None, b).await
}

pub async fn update(State(app): State<Arc<App>>, headers: HeaderMap, Path(team): Path<Uuid>, b: Bytes) -> Res {
    write(app, headers, Some(team), b).await
}

pub async fn dissolve(State(app): State<Arc<App>>, headers: HeaderMap, Path(team): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let people = app
        .db(move |db| {
            if let Err(e) = db.administrates(team, who.account)? {
                return Ok(Err(e));
            }
            if !books(&db.conn, team)?.is_empty() {
                return Ok(Err(plain(StatusCode::CONFLICT, "the team still has notebooks")));
            }
            let people = db.people_of(team)?;
            db.delete_team(team)?;
            Ok(Ok(people))
        })
        .await??;
    folio_log::info("cloud: team dissolved", &[("team", folio_log::text(team.to_string()))]);
    for (a, _) in people {
        app.hub.notify(a, ServerMsg::InvitesChanged);
    }
    done()
}

pub async fn leave(State(app): State<Arc<App>>, headers: HeaderMap, Path(team): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let me = who.account;
    let changed = app
        .db(move |db| {
            if db.team_role(team, me)?.is_none() {
                return Ok(Err(plain(StatusCode::NOT_FOUND, "no such team")));
            }
            if db.last_admin(team, me)? {
                return Ok(Err(plain(StatusCode::CONFLICT, "nobody else administrates the team")));
            }
            Ok(Ok(db.leave_team(team, me)?))
        })
        .await??;
    folio_log::info("cloud: somebody left a team", &[("team", folio_log::text(team.to_string())), ("notebooks", changed.cut.len().into())]);
    changed.tell(&app);
    done()
}

pub async fn activity(State(app): State<Arc<App>>, headers: HeaderMap, Path(team): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let rows = app
        .db(move |db| {
            if let Err(e) = db.administrates(team, who.account)? {
                return Ok(Err(e));
            }
            Ok(Ok(db.team_log(team, who.account)?))
        })
        .await??;
    Ok(cbor(wire::encode(&TeamLog { rows })))
}

// ------------------------------------------------------------------ invitations to it

pub async fn invite(State(app): State<Arc<App>>, headers: HeaderMap, Path(team): Path<Uuid>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: PutInvite = body(&b)?;
    let me = who.account;
    if req.card.len() != SEALED_CARD || req.kept.len() != KEPT_SECRET || req.sealed.as_ref().is_some_and(|s| s.len() != ENVELOPE_LEN) {
        return Err(bad("bad invitation"));
    }
    let email = req.email.as_deref().map(|e| normalize_email(e).ok_or_else(|| bad("invalid email"))).transpose()?;
    if !under_limit(&app, format!("share {me}"), PER_HOUR) {
        return Err(Reject::RateLimited { retry_after_ms: 3_600_000 }.into());
    }
    let dev = app.cfg.dev;
    let (to, from, admins) = app
        .db(move |db| {
            let t = match db.administrates(team, me)? {
                Ok(t) => t,
                Err(e) => return Ok(Err(e)),
            };
            let identity = db.team_identity(t.owner)?.context("a team without its identity")?;
            let now = now_ms();
            let i = match TeamInvite::verify(&req.invite, &identity.ed25519) {
                Ok(i) if i.team == team && i.owner == t.owner && i.expires_ms > now && i.expires_ms <= now + LASTS_MS + 3_600_000 => i,
                _ => return Ok(Err(bad("the invitation does not check"))),
            };
            let account = email.as_deref().map(|e| db.account_by_email(e)).transpose()?.flatten();
            if let Some(a) = account
                && db.team_role(team, a)?.is_some()
            {
                return Ok(Err(plain(StatusCode::CONFLICT, "already in the team")));
            }
            if let Some(e) = &email
                && !db.may_register(e, dev)?
            {
                return Ok(Err(plain(StatusCode::FORBIDDEN, "that address has no account here and may not make one")));
            }
            db.conn.execute("DELETE FROM team_invites WHERE accepted IS NULL AND expires_at <= ?1", [now])?;
            // Invited again: the new one takes the place of the one before.
            db.conn.execute("DELETE FROM team_invites WHERE team_id = ?1 AND email = ?2 AND accepted IS NULL", params![team.to_string(), email])?;
            let open: i64 = db.conn.query_row("SELECT COUNT(*) FROM team_invites WHERE team_id = ?1", [team.to_string()], |r| r.get(0))?;
            if open >= MAX_OPEN || db.people_of(team)?.len() as i64 + open >= MAX_PEOPLE as i64 {
                return Ok(Err(plain(StatusCode::UNPROCESSABLE_ENTITY, "too many invitations")));
            }
            if i.role != TeamRole::Reader
                && let Some(left) = db.seats_left(team)?
            {
                let mut st = db.conn.prepare("SELECT invite FROM team_invites WHERE team_id = ?1")?;
                let sent: Vec<Vec<u8>> = st.query_map([team.to_string()], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                let editing = sent.iter().filter(|v| TeamInvite::verify(v, &identity.ed25519).is_ok_and(|v| v.role != TeamRole::Reader)).count();
                if editing >= left as usize {
                    return Ok(Err(plain(StatusCode::PAYMENT_REQUIRED, "nobody else can edit with what the team pays")));
                }
            }
            let sealed_for = req.sealed.as_ref().and(account).map(|a| a.to_string());
            let n = db.conn.execute(
                "INSERT OR IGNORE INTO team_invites(id, team_id, at, expires_at, email, invite, card, kept, sealed, sealed_for) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![i.id.to_string(), team.to_string(), now, i.expires_ms, email, req.invite, req.card, req.kept, sealed_for.as_ref().and(req.sealed), sealed_for],
            )?;
            if n == 0 {
                return Ok(Err(plain(StatusCode::CONFLICT, "invitation id taken")));
            }
            Ok(Ok((email.map(|e| (e, account)), db.email_of(me)?.unwrap_or_default(), db.leaders(t.owner)?)))
        })
        .await??;
    folio_log::info("cloud: invited to a team", &[("team", folio_log::text(team.to_string())), ("by_link", to.is_none().into())]);
    for a in admins {
        app.hub.notify(a, ServerMsg::InvitesChanged);
    }
    if let Some((email, account)) = to {
        if let Some(a) = account {
            app.hub.notify(a, ServerMsg::InvitesChanged);
        }
        let server = app.cfg.public_url.clone().unwrap_or_default();
        let app = app.clone();
        // Its failure is noted by `App::mail`.
        tokio::spawn(async move { drop(app.mail(&email, Mail::Share { from, server, team: true }, None).await) });
    }
    done()
}

pub async fn put_secret(State(app): State<Arc<App>>, headers: HeaderMap, Path((team, id)): Path<(Uuid, Uuid)>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: PutInviteSecret = body(&b)?;
    if req.sealed.len() != ENVELOPE_LEN {
        return Err(bad("bad secret"));
    }
    let to = req.account;
    app.db(move |db| {
        if let Err(e) = db.administrates(team, who.account)? {
            return Ok(Err(e));
        }
        let email = db.email_of(to)?;
        let n = db.conn.execute(
            "UPDATE team_invites SET sealed = ?4, sealed_for = ?3 WHERE id = ?1 AND team_id = ?2 AND email = ?5 AND accepted IS NULL",
            params![id.to_string(), team.to_string(), to.to_string(), req.sealed, email],
        )?;
        Ok(if n == 0 { Err(gone()) } else { Ok(()) })
    })
    .await??;
    app.hub.notify(to, ServerMsg::InvitesChanged);
    done()
}

pub async fn withdraw(State(app): State<Arc<App>>, headers: HeaderMap, Path((team, id)): Path<(Uuid, Uuid)>) -> Res {
    let who = ready(&app, &headers).await?;
    let told = app
        .db(move |db| {
            let t = match db.administrates(team, who.account)? {
                Ok(t) => t,
                Err(e) => return Ok(Err(e)),
            };
            let mut told = db.leaders(t.owner)?;
            let Some(s) = db.team_invite(id)?.filter(|s| s.team == team) else { return Ok(Ok(told)) };
            db.conn.execute("DELETE FROM team_invites WHERE id = ?1", [id.to_string()])?;
            told.extend(match (s.accepted_by, s.email) {
                (Some(a), _) => Some(a),
                (None, Some(e)) => db.account_by_email(&e)?,
                _ => None,
            });
            Ok(Ok(told))
        })
        .await??;
    for a in told {
        app.hub.notify(a, ServerMsg::InvitesChanged);
    }
    done()
}

pub async fn invites(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = ready(&app, &headers).await?;
    let me = who.account;
    let invites = app
        .db(move |db| {
            let ids: Vec<Uuid> = {
                let mut st = db.conn.prepare("SELECT id FROM team_invites WHERE accepted_by = ?1 OR email = (SELECT email FROM accounts WHERE id = ?1) ORDER BY at")?;
                st.query_map([me.to_string()], |r| uuid_of(r.get(0)?))?.collect::<rusqlite::Result<_>>()?
            };
            let mut out = Vec::new();
            for id in ids {
                if let Some(s) = db.team_invite_for(id, me)? {
                    out.extend(db.team_got(id, s, me)?);
                }
            }
            Ok(out)
        })
        .await?;
    Ok(cbor(wire::encode(&TeamInvites { invites })))
}

/// By link: who has the id sees it. Only the link has the secret that says anything.
pub async fn invited(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let got = app
        .db(move |db| match db.team_invite_for(id, who.account)? {
            Some(s) => db.team_got(id, s, who.account),
            None => Ok(None),
        })
        .await?
        .ok_or_else(gone)?;
    Ok(cbor(wire::encode(&got)))
}

pub async fn accept(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: AcceptTeamInvite = body(&b)?;
    let me = who.account;
    let admins = app
        .db(move |db| {
            let Some(s) = db.team_invite_for(id, me)? else { return Ok(Err(gone())) };
            let Some(t) = db.team(s.team)? else { return Ok(Err(gone())) };
            if db.team_role(s.team, me)?.is_some() {
                return Ok(Err(plain(StatusCode::CONFLICT, "already in the team")));
            }
            let mine = db.identity_of(me)?;
            if !TeamAcceptance::peek(&req.acceptance).is_ok_and(|a| a.invite == id && a.team == s.team && a.account == me && Some(a.identity) == mine) {
                return Ok(Err(bad("the acceptance does not check")));
            }
            db.conn.execute("UPDATE team_invites SET accepted = ?2, accepted_by = ?3 WHERE id = ?1", params![id.to_string(), req.acceptance, me.to_string()])?;
            Ok(Ok(db.leaders(t.owner)?))
        })
        .await??;
    folio_log::info("cloud: invitation to a team accepted", &[("account", folio_log::text(me.to_string()))]);
    for a in admins.into_iter().chain([me]) {
        app.hub.notify(a, ServerMsg::InvitesChanged);
    }
    done()
}

pub async fn decline(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let me = who.account;
    let admins = app
        .db(move |db| {
            // A link may still be for somebody else.
            let Some(s) = db.team_invite_for(id, me)?.filter(|s| s.email.is_some() || s.accepted_by.is_some()) else { return Ok(Vec::new()) };
            db.conn.execute("DELETE FROM team_invites WHERE id = ?1", [id.to_string()])?;
            db.team(s.team)?.map_or(Ok(Vec::new()), |t| db.leaders(t.owner))
        })
        .await?;
    for a in admins.into_iter().chain([me]) {
        app.hub.notify(a, ServerMsg::InvitesChanged);
    }
    done()
}

// ------------------------------------------------------------------ its notebooks

/// The keys of a notebook, for who administrates the team that owns it: they may not be in the notebook themselves.
pub async fn book_keys(State(app): State<Arc<App>>, headers: HeaderMap, Path(nb): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let keys = app
        .db(move |db| {
            let Some(owner) = db.leads(nb, who.account)?.filter(|o| *o != who.account) else { return Ok(Err(HttpErr::from(Reject::NotMember))) };
            let mut st = db.conn.prepare("SELECT ask FROM team_asks WHERE notebook_id = ?1 ORDER BY at")?;
            let asks = st.query_map([nb.to_string()], |r| r.get::<_, Vec<u8>>(0))?.map(|a| Ok(a?.into())).collect::<rusqlite::Result<_>>()?;
            let mut st = db.conn.prepare("SELECT account_id, sealed FROM team_names WHERE notebook_id = ?1")?;
            let names = st.query_map([nb.to_string()], |r| Ok(BookName { account: Uuid::try_parse(&r.get::<_, String>(0)?).ok(), sealed: r.get(1)? }))?.collect::<rusqlite::Result<_>>()?;
            Ok(Ok(TeamBookKeys { envelopes: db.envelopes_for(nb, owner)?, asks, names }))
        })
        .await??;
    Ok(cbor(wire::encode(&keys)))
}

pub async fn put_names(State(app): State<Arc<App>>, headers: HeaderMap, Path(nb): Path<Uuid>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: PutBookNames = body(&b)?;
    if req.names.len() > MAX_PEOPLE || !req.names.iter().all(|n| valid_name_len(n.sealed.len())) {
        return Err(bad("bad name"));
    }
    app.db(move |db| {
        let Some(owner) = db.leads(nb, who.account)? else { return Ok(Err(plain(StatusCode::FORBIDDEN, "only who hands it over or administrates its team"))) };
        // Of the team that owns it; or of the one it goes to next, where who owns it edits.
        let right = match db.team_of(owner)? {
            Some(t) => t == req.team,
            None => matches!(db.team_role(req.team, who.account)?, Some(TeamRole::Admin | TeamRole::Editor)),
        };
        if !right {
            return Ok(Err(plain(StatusCode::FORBIDDEN, "not the notebook's team")));
        }
        let tx = db.conn.transaction()?;
        tx.execute("DELETE FROM team_names WHERE notebook_id = ?1", [nb.to_string()])?;
        for n in req.names {
            let to = n.account.map(|a| a.to_string()).unwrap_or_default();
            tx.execute("INSERT OR REPLACE INTO team_names(notebook_id, account_id, team_id, sealed) VALUES (?1, ?2, ?3, ?4)", params![nb.to_string(), to, req.team.to_string(), n.sealed])?;
        }
        tx.commit()?;
        Ok(Ok(()))
    })
    .await??;
    done()
}

/// Somebody of the team chose a password for a notebook that has them ([`Ask`]). Until an admin's Folio signs it in, it
/// opens nothing.
pub async fn ask(State(app): State<Arc<App>>, headers: HeaderMap, Path(nb): Path<Uuid>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: PutAsk = body(&b)?;
    let me = who.account;
    if req.slots.is_empty() || req.slots.len() > 2 || req.slots.iter().any(|s| matches!(s.kind, SlotKind::Prf(_)) || s.wrapped.len() != WRAP_OVERHEAD + 32) {
        return Err(bad("bad slot"));
    }
    let admins = app
        .db(move |db| {
            let Some(owner) = db.owner_of(nb)? else { return Ok(Err(Reject::UnknownNotebook.into())) };
            let Some(team) = db.team_of(owner)? else { return Ok(Err(HttpErr::from(Reject::NotMember))) };
            if db.team_role(team, me)?.is_none() || doc_of(&db.conn, team)?.role_in(&nb, &me).is_none() {
                return Ok(Err(HttpErr::from(Reject::NotMember)));
            }
            if db.role(nb, me)?.is_some() {
                return Ok(Err(plain(StatusCode::CONFLICT, "already a member")));
            }
            let Some(identity) = db.identity_of(me)? else { return Ok(Err(bad("no keys"))) };
            let a = match Ask::verify(&req.ask, &identity.ed25519) {
                Ok(a) if a.notebook == nb && a.account == me => a,
                _ => return Ok(Err(bad("the request does not check"))),
            };
            if !db.own_password(nb)? || db.opaque_record(&opaque::owner_notebook(nb, me))?.is_none() {
                return Ok(Err(bad("register the notebook's password first")));
            }
            db.conn.execute(
                "INSERT OR REPLACE INTO team_asks(notebook_id, account_id, member_pub, ask, slots, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![nb.to_string(), me.to_string(), a.member_key.to_vec(), req.ask, wire::encode(&req.slots), now_ms()],
            )?;
            Ok(Ok(db.leaders(owner)?))
        })
        .await??;
    for a in admins {
        app.hub.notify(a, ServerMsg::InvitesChanged);
    }
    done()
}
