//! Invitations and accounts. The panel sees an account's address, counts, sizes and dates: never a title, a
//! notebook's id, or who shares with whom.

use std::sync::Arc;

use axum::extract::{Extension, Path, State};
use axum::response::IntoResponse;
use axum::Json;
use folio_cloud_proto::Uuid;
use serde::Deserialize;
use serde_json::{Value, json};

use super::db::{AccountRow, AdminWho, GRACE_MS};
use super::{Admin, AdminErr, Body, Res, done};
use crate::App;
use crate::account::normalize_email;
use crate::db::{Db, now_ms};
use crate::hub::Fwd;
use crate::mail::Mail;

const MAX_AT_ONCE: usize = 50;

// ------------------------------------------------------------------ invitations

pub async fn invites(State(a): State<Arc<Admin>>) -> Res {
    let dev = a.app.cfg.dev;
    let (open, invites) = a.app.db(move |db| Ok((db.registration_open(dev)?, db.invites()?))).await?;
    Ok(Json(json!({ "open": open, "invites": invites })).into_response())
}

#[derive(Deserialize)]
pub struct NewInvites {
    emails: Vec<String>,
    #[serde(default)]
    quiet: bool,
}

pub async fn invite(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Body(req): Body<NewInvites>) -> Res {
    if req.emails.is_empty() || req.emails.len() > MAX_AT_ONCE {
        return Err(AdminErr::bad("between 1 and 50 addresses"));
    }
    let seats = a.app.is_own().then_some(crate::home::SEATS);
    let out = a
        .app
        .db(move |db| {
            // (a company has as many people as it wants: its licence counts who edits)
            if !db.company && seats.is_some_and(|n| db.seats_taken().map_or(true, |t| t + req.emails.len() > n)) {
                return Ok(None);
            }
            let (mut added, mut already, mut bad) = (0, Vec::new(), Vec::new());
            for raw in req.emails {
                match normalize_email(&raw).filter(|e| e.parse::<lettre::Address>().is_ok()) {
                    None => bad.push(raw),
                    Some(email) if db.invite(&email, req.quiet)?.is_some() => {
                        db.log_admin(&who.email, "inv", "invite", json!({ "email": email }))?;
                        added += 1;
                    }
                    Some(email) => already.push(email),
                }
            }
            Ok(Some(json!({ "added": added, "already": already, "bad": bad })))
        })
        .await?
        .ok_or_else(|| AdminErr::new(axum::http::StatusCode::CONFLICT, "full", "no seats left"))?;
    send_invites(&a.app).await;
    Ok(Json(out).into_response())
}

/// Mail the invitations that have not gone out. One that fails is tried again with the next, or every few
/// minutes (`crate::every_so_often`).
pub(crate) async fn send_invites(app: &Arc<App>) {
    let app = app.clone();
    let _ = tokio::task::spawn_blocking(move || send_invites_now(&app)).await;
}

pub(crate) fn send_invites_now(app: &App) {
    // One at a time, so none goes twice.
    let _one = app.inviting.lock().unwrap_or_else(|e| e.into_inner());
    let db = || app.db.lock().unwrap_or_else(|e| e.into_inner());
    let waiting = db().unsent_invites().unwrap_or_default();
    let mut failed = 0;
    for (id, email) in waiting {
        let own = app.is_own();
        let server = if own { crate::home::routes::address_for_mail(app) } else { app.cfg.public_url.clone() }.unwrap_or_else(|| format!("http://{}", app.cfg.listen));
        let days = db().policy.invite_ms / super::db::DAY_MS;
        if app.mail_now(&email, &Mail::Invite { server, days, own }).is_ok() {
            if let Err(e) = db().invite_sent(&id) {
                folio_log::error("admin: an invitation could not be marked as sent", &[("error", folio_log::err(&e))]);
            }
        } else {
            failed += 1;
            // One bad address does not hold the others back; a mail server that is down is not insisted on.
            if failed >= 3 {
                break;
            }
        }
    }
}

pub async fn resend(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<String>) -> Res {
    let i2 = id.clone();
    if !a.app.db(move |db| db.renew_invite(&i2)).await? {
        return Err(AdminErr::gone());
    }
    send_invites(&a.app).await;
    let inv = a
        .app
        .db(move |db| {
            let inv = db.invites()?.into_iter().find(|i| i.id == id);
            if let Some(i) = &inv {
                db.log_admin(&who.email, "inv", "invite_resend", json!({ "email": i.email }))?;
            }
            Ok(inv)
        })
        .await?
        .ok_or_else(AdminErr::gone)?;
    Ok(Json(inv).into_response())
}

pub async fn uninvite(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<String>) -> Res {
    let r = a
        .app
        .db(move |db| {
            let r = db.remove_invite(&id)?;
            if let Some(Some(email)) = &r {
                db.log_admin(&who.email, "inv", "invite_remove", json!({ "email": email }))?;
            }
            Ok(r)
        })
        .await?;
    match r {
        None => Err(AdminErr::gone()),
        Some(None) => Err(AdminErr::conflict("it was accepted")),
        Some(Some(_)) => Ok(done().into_response()),
    }
}

#[derive(Deserialize)]
pub struct Open {
    open: bool,
}

pub async fn registration(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Body(req): Body<Open>) -> Res {
    a.app
        .db(move |db| {
            db.set_setting("registration_open", if req.open { "1" } else { "0" })?;
            db.log_admin(&who.email, "inv", "registration", json!({ "open": req.open }))
        })
        .await?;
    Ok(done().into_response())
}

// ------------------------------------------------------------------ accounts

pub async fn accounts(State(a): State<Arc<Admin>>) -> Res {
    let d = a.app.cfg.quota_bytes;
    let (free, plans, rows) = a.app.db(move |db| Ok((db.default_limit(d)?, db.plans()?, db.account_rows(None, d)?))).await?;
    let names: serde_json::Map<String, Value> = plans.into_iter().filter_map(|p| Some((p.id, json!(p.published?.name)))).collect();
    Ok(Json(json!({ "free_space": free, "plans": names, "accounts": rows })).into_response())
}

fn one(db: &Db, id: Uuid, default: u64) -> anyhow::Result<Option<AccountRow>> {
    Ok(db.account_rows(Some(id), default)?.pop())
}

pub async fn account(State(a): State<Arc<Admin>>, Path(id): Path<Uuid>) -> Res {
    let d = a.app.cfg.quota_bytes;
    let (row, (books, files), devices, grant) = a
        .app
        .db(move |db| {
            let Some(row) = one(db, id, d)? else { return Ok(None) };
            Ok(Some((row, db.books_of(id)?, db.signed_in_devices(id)?, db.grant_of(id)?)))
        })
        .await?
        .ok_or_else(AdminErr::gone)?;
    let devices: Vec<Value> = devices.into_iter().map(|(id, label, last)| json!({ "id": id, "label": label, "last": last, "connected": a.app.hub.connected(id) })).collect();
    let mut v = serde_json::to_value(row).map_err(anyhow::Error::from)?;
    v["books"] = books.into();
    v["attachments"] = files.into();
    v["devices"] = devices.into();
    v["grant"] = grant.map(|(plan, until)| json!({ "plan": plan, "until": until })).into();
    Ok(Json(v).into_response())
}

#[derive(Deserialize)]
pub struct Limit {
    bytes: Option<u64>,
}

/// SQLite's integers, and JavaScript's.
fn sane(bytes: u64) -> Result<u64, AdminErr> {
    if (1024 * 1024..1 << 53).contains(&bytes) { Ok(bytes) } else { Err(AdminErr::bad("bad size")) }
}

/// Run `f` on an account that is there, and write `action` in the log. `mine`: also on an administrator's own.
pub(super) async fn change<T: Send + 'static>(
    a: &Arc<Admin>,
    who: AdminWho,
    id: Uuid,
    mine: bool,
    action: &'static str,
    f: impl FnOnce(&mut Db, &AccountRow) -> anyhow::Result<Result<(T, Value), AdminErr>> + Send + 'static,
) -> Result<T, AdminErr> {
    let d = a.app.cfg.quota_bytes;
    a.app
        .db(move |db| {
            let Some(row) = one(db, id, d)? else { return Ok(Err(AdminErr::gone())) };
            if row.admin && !mine {
                return Ok(Err(AdminErr::conflict("an administrator's account")));
            }
            let (out, mut args) = match f(db, &row)? {
                Ok(v) => v,
                Err(e) => return Ok(Err(e)),
            };
            args["email"] = row.email.into();
            db.log_admin(&who.email, "acc", action, args)?;
            Ok(Ok(out))
        })
        .await?
}

pub async fn limit(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<Uuid>, Body(req): Body<Limit>) -> Res {
    let bytes = req.bytes.map(sane).transpose()?;
    change(&a, who, id, true, "limit", move |db, _| {
        db.set_quota(id, bytes)?;
        Ok(Ok(((), json!({ "bytes": bytes }))))
    })
    .await?;
    Ok(done().into_response())
}

/// Close the account's connections, saying why. Its sessions stay: they work again when it is resumed.
async fn disconnect(app: &Arc<App>, id: Uuid) -> Result<(), AdminErr> {
    for (d, ..) in app.db(move |db| db.signed_in_devices(id)).await? {
        app.hub.suspend_device(d);
    }
    Ok(())
}

pub async fn suspend(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<Uuid>) -> Res {
    change(&a, who, id, false, "suspend", move |db, _| {
        db.set_suspended(id, true)?;
        Ok(Ok(((), json!({}))))
    })
    .await?;
    disconnect(&a.app, id).await?;
    Ok(done().into_response())
}

pub async fn resume(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<Uuid>) -> Res {
    change(&a, who, id, true, "resume", move |db, _| {
        let most = db.most_editors;
        match crate::license::within(&db.conn, most, || db.set_suspended(id, false)) {
            Err(e) if e.is::<crate::license::NoSeats>() => {
                db.set_suspended(id, true)?;
                return Ok(Err(AdminErr::new(axum::http::StatusCode::CONFLICT, "no_seats", "nobody else can edit with this licence")));
            }
            r => r?,
        };
        Ok(Ok(((), json!({}))))
    })
    .await?;
    Ok(done().into_response())
}

/// Give the account its date to go. `None`: it owns notebooks others use, which are not taken from them: their owner
/// hands them over first. The same if it is the only one who administrates a team of others.
pub(super) fn delete_later(db: &Db, row: &AccountRow) -> anyhow::Result<Option<i64>> {
    if db.books_of(row.id)?.0.iter().any(|b| b["shared"] == true) || db.holds_a_team(row.id)? {
        return Ok(None);
    }
    // Asked twice: the first date stands.
    let at = row.delete_at.unwrap_or_else(|| now_ms() + GRACE_MS);
    db.set_delete_after(row.id, Some(at))?;
    Ok(Some(at))
}

pub async fn delete(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<Uuid>) -> Res {
    let at = change(&a, who, id, false, "delete", move |db, row| {
        Ok(match delete_later(db, row)? {
            Some(at) => Ok((at, json!({}))),
            None => Err(AdminErr::new(axum::http::StatusCode::CONFLICT, "shared", "it owns notebooks others use: they need another owner first")),
        })
    })
    .await?;
    disconnect(&a.app, id).await?;
    Ok(Json(json!({ "delete_at": at })).into_response())
}

pub async fn undelete(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<Uuid>) -> Res {
    change(&a, who, id, true, "undelete", move |db, _| {
        db.set_delete_after(id, None)?;
        Ok(Ok(((), json!({}))))
    })
    .await?;
    Ok(done().into_response())
}

async fn sign_out(a: Arc<Admin>, who: AdminWho, id: Uuid, device: Option<Uuid>) -> Res {
    let gone = change(&a, who, id, true, "sign_out", move |db, _| {
        let gone = db.sign_out(id, device)?;
        if gone.is_empty() {
            return Ok(Err(AdminErr::gone()));
        }
        let label = device.and_then(|_| gone.first().map(|(_, l)| l.clone()));
        Ok(Ok((gone, json!({ "device": label }))))
    })
    .await?;
    for (d, _) in gone {
        a.app.hub.revoke_device(d);
    }
    Ok(done().into_response())
}

pub async fn sign_out_one(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path((id, device)): Path<(Uuid, Uuid)>) -> Res {
    sign_out(a, who, id, Some(device)).await
}

pub async fn sign_out_all(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<Uuid>) -> Res {
    sign_out(a, who, id, None).await
}

/// Delete the accounts whose time is over (runs every few minutes, on a blocking thread).
pub(crate) fn purge(app: &App) -> anyhow::Result<()> {
    let due = app.db.lock().unwrap_or_else(|e| e.into_inner()).accounts_to_purge()?;
    for (id, email) in due {
        let mut db = app.db.lock().unwrap_or_else(|e| e.into_inner());
        let notebooks = db.purge_account(id)?;
        db.log_admin("server", "acc", "deleted", json!({ "email": email }))?;
        drop(db);
        for nb in &notebooks {
            // One that cannot be deleted now goes when the server next starts.
            if let Err(e) = crate::delete_files(&*app.blobs, *nb) {
                folio_log::error("cloud: deleting a notebook's files failed", &[("notebook", folio_log::text(nb.to_string())), ("error", folio_log::err(&e))]);
            }
            app.hub.forward(*nb, 0, Fwd::Deleted { notebook: *nb });
        }
        for of in [crate::copies::folder_of(id), crate::pages::folder_of(id)] {
            if let Err(e) = app.blobs.delete_all(&of) {
                folio_log::error("cloud: deleting an account's files failed", &[("error", folio_log::err(&e))]);
            }
        }
        folio_log::info("cloud: account deleted", &[("account", folio_log::text(id.to_string())), ("notebooks", notebooks.len().into())]);
    }
    Ok(())
}
