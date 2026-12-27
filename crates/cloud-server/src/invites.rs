//! Invitations to a notebook and who is in it (C7; `folio_cloud_proto::invite`). The server carries them: it cannot
//! open the card, nor add anybody. A member is one the signed roster names, and only a device of the owner writes it.
//!
//! An acceptance waits here until a device of the owner sees it. Who leaves loses access at once ([`leave`]); the
//! owner's Folio then changes the keys.

use std::sync::Arc;

use anyhow::Result;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse as _;
use folio_cloud_proto::api::{AcceptInvite, AccountCard, InviteGot, InviteSent, Invites, People, Person, PutInvite, PutInviteSecret, Slot};
use folio_cloud_proto::crypto::WRAP_OVERHEAD;
use folio_cloud_proto::invite::{Acceptance, Invite, KEPT_SECRET, LASTS_MS, SEALED_CARD};
use folio_cloud_proto::opaque;
use folio_cloud_proto::roster::{ENVELOPE_LEN, MAX_MEMBERS, Roster};
use folio_cloud_proto::wire::{self, Reject, Role, ServerMsg};
use folio_cloud_proto::Uuid;
use rusqlite::{OptionalExtension as _, params};

use crate::App;
use crate::account::{body, normalize_email, ready, under_limit};
use crate::db::{Db, now_ms, uuid_of};
use crate::http::{HttpErr, Res, cbor, plain};
use crate::hub::Fwd;
use crate::mail::Mail;

/// `sealed`: the invitation's secret for `sealed_for`, the account of `email`. `slots`: those of the member key, for
/// when the owner admits it. `departures`: members that left and are still in the roster.
pub(crate) const SCHEMA_12: &str = "
CREATE TABLE shares (
  id TEXT PRIMARY KEY, notebook_id TEXT NOT NULL, at INTEGER NOT NULL, expires_at INTEGER NOT NULL, email TEXT,
  invite BLOB NOT NULL, card BLOB NOT NULL, kept BLOB NOT NULL, sealed BLOB, sealed_for TEXT,
  accepted BLOB, accepted_by TEXT, slots BLOB
);
CREATE INDEX shares_notebook ON shares(notebook_id);
CREATE INDEX shares_email ON shares(email);
CREATE TABLE departures (notebook_id TEXT, account_id TEXT, at INTEGER NOT NULL, PRIMARY KEY (notebook_id, account_id)) WITHOUT ROWID;
";

/// Invitations of a notebook that wait at once.
const MAX_OPEN: i64 = 100;
/// Invitations an account may send in an hour: each one is a mail to somebody.
const PER_HOUR: u32 = 30;

struct Share {
    notebook: Uuid,
    expires_at: i64,
    email: Option<String>,
    invite: Vec<u8>,
    card: Vec<u8>,
    sealed: Option<Vec<u8>>,
    accepted_by: Option<Uuid>,
}

impl Db {
    fn share(&self, id: Uuid) -> Result<Option<Share>> {
        Ok(self
            .conn
            .query_row("SELECT notebook_id, expires_at, email, invite, card, sealed, accepted_by FROM shares WHERE id = ?1", [id.to_string()], |r| {
                Ok(Share {
                    notebook: uuid_of(r.get(0)?)?,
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

    /// The invitation `id`, if `account` may see it: it is for its address or for whoever has the link, nobody else said
    /// yes, and it is not over (or this account said yes in time).
    fn share_for(&self, id: Uuid, account: Uuid) -> Result<Option<Share>> {
        let Some(s) = self.share(id)? else { return Ok(None) };
        let mine = match (s.accepted_by, &s.email) {
            (Some(a), _) => a == account,
            (None, Some(e)) => s.expires_at > now_ms() && self.email_of(account)?.as_ref() == Some(e),
            (None, None) => s.expires_at > now_ms(),
        };
        Ok(mine.then_some(s))
    }

    fn got(&self, id: Uuid, s: Share, account: Uuid) -> Result<Option<InviteGot>> {
        let Some(owner) = self.owner_of(s.notebook)? else { return Ok(None) };
        let Some(identity) = self.identity_of(owner)? else { return Ok(None) };
        Ok(Some(InviteGot {
            id,
            notebook: s.notebook,
            invite: s.invite,
            card: s.card,
            sealed: s.sealed,
            owner: AccountCard { account: owner, identity },
            own_password: self.own_password(s.notebook)?,
            // (a team that owns it is not somebody)
            members: self.member_count(s.notebook)? as u32 - u32::from(self.team_of(owner)?.is_some()),
            bytes: self.notebook_bytes(s.notebook)?,
            waiting: s.accepted_by == Some(account),
        }))
    }

    /// Who invited the account (to a notebook or a team): its account can be sealed the secrets now.
    pub(crate) fn inviters_of(&self, account: Uuid) -> Result<Vec<Uuid>> {
        let mut st = self.conn.prepare(
            "SELECT DISTINCT n.owner_id FROM shares s JOIN notebooks n ON n.id = s.notebook_id JOIN accounts a ON a.email = s.email WHERE a.id = ?1 AND s.sealed_for IS NULL AND n.deleted_at IS NULL",
        )?;
        let owners: Vec<Uuid> = st.query_map([account.to_string()], |r| uuid_of(r.get(0)?))?.collect::<rusqlite::Result<_>>()?;
        let mut v = self.team_inviters_of(account)?;
        for o in owners {
            v.extend(self.leaders(o)?);
        }
        Ok(v)
    }

    fn people(&self, nb: Uuid) -> Result<Vec<Person>> {
        let mut st = self.conn.prepare("SELECT m.account_id, a.email, a.display_name FROM members m JOIN accounts a ON a.id = m.account_id WHERE m.notebook_id = ?1 AND a.deleted_at IS NULL ORDER BY m.added_at, a.email")?;
        let v = st.query_map([nb.to_string()], |r| Ok(Person { account: uuid_of(r.get(0)?)?, email: r.get(1)?, name: r.get(2)? }))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub(crate) fn sent(&self, nb: Uuid) -> Result<Vec<InviteSent>> {
        type Row = (InviteSent, Option<String>, Option<String>);
        let mut st = self.conn.prepare("SELECT id, invite, kept, email, accepted, accepted_by, sealed_for FROM shares WHERE notebook_id = ?1 AND (accepted IS NOT NULL OR expires_at > ?2) ORDER BY at")?;
        let rows: Vec<Row> = st
            .query_map(params![nb.to_string(), now_ms()], |r| {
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

    pub(crate) fn leaving(&self, nb: Uuid) -> Result<Vec<Uuid>> {
        let mut st = self.conn.prepare("SELECT account_id FROM departures WHERE notebook_id = ?1")?;
        let v = st.query_map([nb.to_string()], |r| uuid_of(r.get(0)?))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// After a new roster: the invitations it used are over, and nothing stays of who is no longer in it.
    pub(crate) fn settle_shares(tx: &rusqlite::Transaction, id: Uuid, roster: &Roster) -> Result<()> {
        let nb = id.to_string();
        for m in &roster.members {
            let account = m.account.to_string();
            for i in &m.invites {
                let slots: Option<Option<Vec<u8>>> =
                    tx.query_row("SELECT slots FROM shares WHERE id = ?1 AND notebook_id = ?2 AND accepted_by = ?3", params![i.to_string(), nb, account], |r| r.get(0)).optional()?;
                let Some(slots) = slots else { continue };
                if let Some(slots) = slots {
                    tx.execute("DELETE FROM member_slots WHERE notebook_id = ?1 AND account_id = ?2", params![nb, account])?;
                    for s in wire::decode::<Vec<Slot>>(&slots)? {
                        tx.execute("INSERT INTO member_slots(notebook_id, account_id, kind, wrapped) VALUES (?1, ?2, ?3, ?4)", params![nb, account, s.kind.text(), s.wrapped])?;
                    }
                }
                tx.execute("DELETE FROM shares WHERE id = ?1", [i.to_string()])?;
                // It had left and is back.
                tx.execute("DELETE FROM departures WHERE notebook_id = ?1 AND account_id = ?2", params![nb, account])?;
            }
            if m.role_now(roster).is_none() {
                for t in ["departures", "member_slots", "notebook_key_envelopes", "notebook_names"] {
                    tx.execute(&format!("DELETE FROM {t} WHERE notebook_id = ?1 AND account_id = ?2"), params![nb, account])?;
                }
                // The password it has just registered to come back is not the one it had.
                tx.execute(
                    "DELETE FROM opaque_records WHERE owner = ?1 AND NOT EXISTS(SELECT 1 FROM shares WHERE notebook_id = ?2 AND accepted_by = ?3)
                       AND NOT EXISTS(SELECT 1 FROM team_asks WHERE notebook_id = ?2 AND account_id = ?3)",
                    params![opaque::owner_notebook(id, m.account), nb, account],
                )?;
            }
        }
        // An invitation is signed by the owner of its moment.
        let mut st = tx.prepare("SELECT id, invite FROM shares WHERE notebook_id = ?1")?;
        let rows: Vec<(String, Vec<u8>)> = st.query_map([&nb], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        for (i, signed) in rows {
            if Invite::peek(&signed).map_or(true, |v| v.owner != roster.owner) {
                tx.execute("DELETE FROM shares WHERE id = ?1", [i])?;
            }
        }
        Ok(())
    }
}

fn gone() -> HttpErr {
    plain(StatusCode::NOT_FOUND, "there is no such invitation: it was used, withdrawn or is over")
}

fn bad(what: &str) -> HttpErr {
    plain(StatusCode::BAD_REQUEST, what)
}

/// The notebook's owner, if `account` is it or administrates it; or why not.
fn owned(db: &Db, nb: Uuid, account: Uuid) -> Result<Result<Uuid, HttpErr>> {
    Ok(match db.leads(nb, account)? {
        Some(o) => Ok(o),
        None if db.owner_of(nb)?.is_none() => Err(Reject::UnknownNotebook.into()),
        None => Err(plain(StatusCode::FORBIDDEN, "only the owner invites")),
    })
}

pub async fn people(State(app): State<Arc<App>>, headers: HeaderMap, Path(nb): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let p = app
        .db(move |db| {
            let owner = db.leads(nb, who.account)?.is_some();
            if !owner && let Err(r) = crate::check_member(db, nb, who.account) {
                return Ok(Err(HttpErr::from(r)));
            }
            Ok(Ok(People { people: db.people(nb)?, invites: if owner { db.sent(nb)? } else { Vec::new() }, leaving: if owner { db.leaving(nb)? } else { Vec::new() } }))
        })
        .await??;
    Ok(cbor(wire::encode(&p)))
}

pub async fn create(State(app): State<Arc<App>>, headers: HeaderMap, Path(nb): Path<Uuid>, b: Bytes) -> Res {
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
    let (to, from, leaders) = app
        .db(move |db| {
            let owner = match owned(db, nb, me)? {
                Ok(o) => o,
                Err(e) => return Ok(Err(e)),
            };
            let Some(identity) = db.identity_of(owner)? else { return Ok(Err(Reject::UnknownNotebook.into())) };
            let now = now_ms();
            let i = match Invite::verify(&req.invite, &identity.ed25519) {
                Ok(i) if i.notebook == nb && i.owner == owner && i.expires_ms > now && i.expires_ms <= now + LASTS_MS + 3_600_000 => i,
                _ => return Ok(Err(bad("the invitation does not check"))),
            };
            let account = email.as_deref().map(|e| db.account_by_email(e)).transpose()?.flatten();
            if let Some(a) = account
                && db.role(nb, a)?.is_some()
            {
                return Ok(Err(plain(StatusCode::CONFLICT, "already a member")));
            }
            if let Some(e) = &email
                && !db.may_register(e, dev)?
            {
                return Ok(Err(plain(StatusCode::FORBIDDEN, "that address has no account here and may not make one")));
            }
            db.conn.execute("DELETE FROM shares WHERE accepted IS NULL AND expires_at <= ?1", [now])?;
            // Invited again: the new one takes the place of the one before.
            db.conn.execute("DELETE FROM shares WHERE notebook_id = ?1 AND email = ?2 AND accepted IS NULL", params![nb.to_string(), email])?;
            let open: i64 = db.conn.query_row("SELECT COUNT(*) FROM shares WHERE notebook_id = ?1", [nb.to_string()], |r| r.get(0))?;
            if open >= MAX_OPEN || db.member_count(nb)? + open >= MAX_MEMBERS as i64 {
                return Ok(Err(plain(StatusCode::UNPROCESSABLE_ENTITY, "too many invitations")));
            }
            let sealed_for = req.sealed.as_ref().and(account).map(|a| a.to_string());
            let n = db.conn.execute(
                "INSERT OR IGNORE INTO shares(id, notebook_id, at, expires_at, email, invite, card, kept, sealed, sealed_for) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![i.id.to_string(), nb.to_string(), now, i.expires_ms, email, req.invite, req.card, req.kept, sealed_for.as_ref().and(req.sealed), sealed_for],
            )?;
            if n == 0 {
                return Ok(Err(plain(StatusCode::CONFLICT, "invitation id taken")));
            }
            Ok(Ok((email.map(|e| (e, account)), db.email_of(me)?.unwrap_or_default(), db.leaders(owner)?)))
        })
        .await??;
    folio_log::info("cloud: invited to a notebook", &[("notebook", folio_log::text(nb.to_string())), ("by_link", to.is_none().into())]);
    for a in leaders {
        app.hub.notify(a, ServerMsg::InvitesChanged);
    }
    if let Some((email, account)) = to {
        if let Some(a) = account {
            app.hub.notify(a, ServerMsg::InvitesChanged);
        }
        let server = app.cfg.public_url.clone().unwrap_or_default();
        let app = app.clone();
        // Its failure is noted by `App::mail`.
        tokio::spawn(async move { drop(app.mail(&email, Mail::Share { from, server, team: false }, None).await) });
    }
    Ok(StatusCode::OK.into_response())
}

pub async fn put_secret(State(app): State<Arc<App>>, headers: HeaderMap, Path((nb, id)): Path<(Uuid, Uuid)>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: PutInviteSecret = body(&b)?;
    if req.sealed.len() != ENVELOPE_LEN {
        return Err(bad("bad secret"));
    }
    let to = req.account;
    app.db(move |db| {
        if let Err(e) = owned(db, nb, who.account)? {
            return Ok(Err(e));
        }
        let email = db.email_of(to)?;
        let n = db.conn.execute(
            "UPDATE shares SET sealed = ?4, sealed_for = ?3 WHERE id = ?1 AND notebook_id = ?2 AND email = ?5 AND accepted IS NULL",
            params![id.to_string(), nb.to_string(), to.to_string(), req.sealed, email],
        )?;
        Ok(if n == 0 { Err(gone()) } else { Ok(()) })
    })
    .await??;
    app.hub.notify(to, ServerMsg::InvitesChanged);
    Ok(StatusCode::OK.into_response())
}

pub async fn withdraw(State(app): State<Arc<App>>, headers: HeaderMap, Path((nb, id)): Path<(Uuid, Uuid)>) -> Res {
    let who = ready(&app, &headers).await?;
    let me = who.account;
    let told = app
        .db(move |db| {
            if let Err(e) = owned(db, nb, me)? {
                return Ok(Err(e));
            }
            let mut told = db.owner_of(nb)?.map_or(Ok(Vec::new()), |o| db.leaders(o))?;
            let Some(s) = db.share(id)?.filter(|s| s.notebook == nb) else { return Ok(Ok(told)) };
            db.conn.execute("DELETE FROM shares WHERE id = ?1", [id.to_string()])?;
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
    Ok(StatusCode::OK.into_response())
}

pub async fn mine(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = ready(&app, &headers).await?;
    let me = who.account;
    let invites = app
        .db(move |db| {
            let ids: Vec<Uuid> = {
                let mut st = db.conn.prepare("SELECT id FROM shares WHERE accepted_by = ?1 OR email = (SELECT email FROM accounts WHERE id = ?1) ORDER BY at")?;
                st.query_map([me.to_string()], |r| uuid_of(r.get(0)?))?.collect::<rusqlite::Result<_>>()?
            };
            let mut out = Vec::new();
            for id in ids {
                if let Some(s) = db.share_for(id, me)? {
                    out.extend(db.got(id, s, me)?);
                }
            }
            Ok(out)
        })
        .await?;
    Ok(cbor(wire::encode(&Invites { invites })))
}

/// By link: who has the id sees it. Only the link has the secret that says anything.
pub async fn one(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let got = app
        .db(move |db| match db.share_for(id, who.account)? {
            Some(s) => db.got(id, s, who.account),
            None => Ok(None),
        })
        .await?
        .ok_or_else(gone)?;
    Ok(cbor(wire::encode(&got)))
}

pub async fn accept(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: AcceptInvite = body(&b)?;
    if req.slots.len() > 2 || req.slots.iter().any(|s| matches!(s.kind, folio_cloud_proto::account::SlotKind::Prf(_)) || s.wrapped.len() != WRAP_OVERHEAD + 32) {
        return Err(bad("bad slot"));
    }
    let me = who.account;
    let owner = app
        .db(move |db| {
            let Some(s) = db.share_for(id, me)? else { return Ok(Err(gone())) };
            let Some(owner) = db.owner_of(s.notebook)? else { return Ok(Err(gone())) };
            if db.role(s.notebook, me)?.is_some() {
                return Ok(Err(plain(StatusCode::CONFLICT, "already a member")));
            }
            let own = db.own_password(s.notebook)?;
            let ok = Acceptance::peek(&req.acceptance)
                .is_ok_and(|a| a.invite == id && a.notebook == s.notebook && a.account == me && db.identity_of(me).ok().flatten() == Some(a.identity) && a.member_key.is_some() == own);
            if !ok || req.slots.is_empty() == own || (own && db.opaque_record(&opaque::owner_notebook(s.notebook, me))?.is_none()) {
                return Ok(Err(bad("the acceptance does not check")));
            }
            db.conn.execute(
                "UPDATE shares SET accepted = ?2, accepted_by = ?3, slots = ?4 WHERE id = ?1",
                params![id.to_string(), req.acceptance, me.to_string(), own.then(|| wire::encode(&req.slots))],
            )?;
            Ok(Ok(db.leaders(owner)?))
        })
        .await??;
    folio_log::info("cloud: invitation accepted", &[("account", folio_log::text(me.to_string()))]);
    for a in owner.into_iter().chain([me]) {
        app.hub.notify(a, ServerMsg::InvitesChanged);
    }
    Ok(StatusCode::OK.into_response())
}

pub async fn decline(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let me = who.account;
    let owner = app
        .db(move |db| {
            let Some(s) = db.share_for(id, me)? else { return Ok(Vec::new()) };
            // A link may still be for somebody else.
            if s.email.is_none() && s.accepted_by.is_none() {
                return Ok(Vec::new());
            }
            db.conn.execute("DELETE FROM shares WHERE id = ?1", [id.to_string()])?;
            db.owner_of(s.notebook)?.map_or(Ok(Vec::new()), |o| db.leaders(o))
        })
        .await?;
    for a in owner.into_iter().chain([me]) {
        app.hub.notify(a, ServerMsg::InvitesChanged);
    }
    Ok(StatusCode::OK.into_response())
}

pub async fn leave(State(app): State<Arc<App>>, headers: HeaderMap, Path(nb): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let me = who.account;
    let owner = app
        .db(move |db| {
            match crate::check_member(db, nb, me) {
                Ok(Role::Owner) => return Ok(Err(plain(StatusCode::UNPROCESSABLE_ENTITY, "the owner hands the notebook over first"))),
                Ok(_) => {}
                Err(r) => return Ok(Err(HttpErr::from(r))),
            }
            let Some(owner) = db.owner_of(nb)? else { return Ok(Err(Reject::UnknownNotebook.into())) };
            if let Some(t) = db.team_of(owner)?
                && db.team_role(t, me)?.is_some()
            {
                return Ok(Err(plain(StatusCode::UNPROCESSABLE_ENTITY, "who is in the team leaves the team")));
            }
            let tx = db.conn.transaction()?;
            crate::teams::cut(&tx, nb, me)?;
            tx.commit()?;
            db.note_book(owner, me, folio_cloud_proto::api::team_log::UNSHARED, Some(me), nb, None)?;
            Ok(Ok(db.leaders(owner)?))
        })
        .await??;
    folio_log::info("cloud: a member left", &[("notebook", folio_log::text(nb.to_string()))]);
    app.hub.drop_account(nb, me);
    app.hub.forward(nb, 0, Fwd::MemberChanged { notebook: nb });
    for o in owner {
        app.hub.notify(o, ServerMsg::InvitesChanged);
    }
    Ok(StatusCode::OK.into_response())
}
