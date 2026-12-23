//! How the server is: disk, backups, mail and errors; and the notices to the administrators.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use folio_cloud_proto::Uuid;
use serde::Deserialize;
use serde_json::json;

use super::backup::{BackupInfo, Backups};
use super::db::{AdminWho, DAY_MS};
use super::disk::{self, Space};
use super::{Admin, AdminErr, Body, Res, done};
use crate::App;
use crate::db::{Db, now_ms};
use crate::mail::Mail;

const KEEP: &[usize] = &[7, 14, 30];
/// A night was missed.
const BACKUP_OLD_MS: i64 = 2 * DAY_MS;

/// The server's backups, and the one being made.
pub(crate) struct Copies {
    pub(crate) store: Backups,
    running: AtomicBool,
    /// Thousandths.
    progress: AtomicU32,
}

impl Copies {
    pub(crate) fn new(store: Backups) -> Copies {
        Copies { store, running: AtomicBool::new(false), progress: AtomicU32::new(0) }
    }
}

fn space(app: &App) -> Space {
    disk::space(&app.cfg.data_dir).unwrap_or_else(|e| {
        folio_log::error("cloud: the disk's size could not be read", &[("error", folio_log::err(&e))]);
        Space::default()
    })
}

fn keep(db: &Db) -> anyhow::Result<usize> {
    Ok(db.setting("backup_keep")?.and_then(|v| v.parse().ok()).unwrap_or(30))
}

struct Health {
    disk: Space,
    copies: Vec<BackupInfo>,
    backup_failed: bool,
    mail: (Option<bool>, Option<i64>),
    problems: Vec<String>,
}

fn health(app: &App) -> anyhow::Result<Health> {
    let disk = space(app);
    let copies = app.copies.as_ref().map(|c| c.store.list()).transpose()?.unwrap_or_default();
    let db = app.db.lock().unwrap_or_else(|e| e.into_inner());
    let backup_failed = db.setting("backup_failed")?.is_some_and(|v| v == "1");
    let mail = db.mail_state()?;
    let used = db.all_used()?;
    drop(db);
    let own = app.home.as_ref().map(|h| h.settings());
    let backups_on = own.as_ref().is_none_or(|s| s.backup.on);
    let old = copies.first().is_some_and(|c| now_ms() - c.at_ms > own.as_ref().map_or(BACKUP_OLD_MS, crate::home::backup_old_ms));
    let mut problems = Vec::new();
    // On a server of one's own, also what its owner let Folio take.
    let near = own.as_ref().and_then(|s| Some(used as f64 >= s.space_max? as f64 * f64::from(s.warn_at) / 100.)).unwrap_or(false);
    if near || (disk.total > 0 && (disk.total - disk.free) as f64 >= disk.total as f64 * 0.9) {
        problems.push("disk".to_string());
    }
    if app.copies.is_some() && backups_on && (backup_failed || old) {
        problems.push("backup".into());
    }
    if mail.0 == Some(false) {
        problems.push("mail".into());
    }
    Ok(Health { disk, copies, backup_failed, mail, problems })
}

async fn blocking<T: Send + 'static>(app: &Arc<App>, f: impl FnOnce(&App) -> anyhow::Result<T> + Send + 'static) -> Result<T, AdminErr> {
    let app = app.clone();
    Ok(tokio::task::spawn_blocking(move || f(&app)).await.map_err(anyhow::Error::from)??)
}

pub(crate) fn running(app: &App) -> bool {
    app.copies.as_ref().is_some_and(|c| c.running.load(Ordering::SeqCst))
}

pub async fn overview(State(a): State<Arc<Admin>>) -> Res {
    let v = blocking(&a.app, |app| {
        let mut h = health(app)?;
        // A real server without copies: said here, not by mail every time.
        if app.copies.is_none() && !app.cfg.dev && app.home.is_none() {
            h.problems.push("backup".into());
        }
        let db = app.db.lock().unwrap_or_else(|e| e.into_inner());
        let rows = db.account_rows(None, app.cfg.quota_bytes)?;
        let pending = db.invites()?.iter().filter(|i| matches!(i.state, "sent" | "failed")).count();
        Ok(json!({
            "checked": now_ms(), "version": env!("CARGO_PKG_VERSION"), "problems": h.problems,
            "disk": { "used": h.disk.total - h.disk.free, "total": h.disk.total },
            "backup": { "configured": app.copies.is_some(), "last": h.copies.first().map(|c| c.at_ms), "running": running(app), "failed": h.backup_failed },
            "mail": { "ok": h.mail.0, "last": h.mail.1 },
            "connected": app.hub.devices(), "accounts": rows.len(),
            "suspended": rows.iter().filter(|r| r.state == "suspended").count(),
            "near_limit": rows.iter().filter(|r| r.near_limit()).count(),
            "pending_invites": pending, "open": db.registration_open(app.cfg.dev)?,
        }))
    })
    .await?;
    Ok(Json(v).into_response())
}

pub async fn server(State(a): State<Arc<Admin>>) -> Res {
    let v = blocking(&a.app, |app| {
        let h = health(app)?;
        let db = app.db.lock().unwrap_or_else(|e| e.into_inner());
        let (stored, used) = (db.stored()?, h.disk.total - h.disk.free);
        let errors: Vec<_> = db
            .server_errors()?
            .into_iter()
            .map(|e| json!({ "kind": e.kind, "count": e.count, "first": e.first, "last": e.last, "accounts": e.accounts, "detail": e.detail }))
            .collect();
        let list: Vec<_> = h.copies.iter().map(|c| json!({ "id": c.id, "at": c.at_ms, "bytes": c.bytes, "checked": c.checked })).collect();
        let progress = app.copies.as_ref().map_or(0, |c| c.progress.load(Ordering::Relaxed)) as f64 / 1000.;
        Ok(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "disk": { "attachments": stored.attachments, "notebooks": stored.notebooks, "system": used.saturating_sub(stored.attachments + stored.notebooks), "free": h.disk.free, "total": h.disk.total },
            "backup": { "configured": app.copies.is_some(), "keep": keep(&db)?, "running": running(app), "progress": progress, "failed": h.backup_failed, "list": list },
            "mail": { "ok": h.mail.0, "last": h.mail.1, "dev": app.cfg.smtp.is_none() },
            "errors": errors,
        }))
    })
    .await?;
    Ok(Json(v).into_response())
}

// ------------------------------------------------------------------ backups

/// Make a backup now, on this (blocking) thread. `who`: for the log. `Ok(false)`: there is one being made.
pub(crate) fn make_backup(app: &App, who: &str) -> anyhow::Result<bool> {
    let Some(c) = &app.copies else { return Ok(false) };
    if c.running.swap(true, Ordering::SeqCst) {
        return Ok(false);
    }
    run_backup(app, c, who).map(|()| true)
}

fn run_backup(app: &App, c: &Copies, who: &str) -> anyhow::Result<()> {
    struct End<'a>(&'a Copies);
    impl Drop for End<'_> {
        fn drop(&mut self) {
            self.0.running.store(false, Ordering::SeqCst);
        }
    }
    let _end = End(c);
    c.progress.store(0, Ordering::Relaxed);
    let r = c.store.make(&app.cfg.data_dir.join("folio-cloud.db"), &app.cfg.data_dir.join("blobs"), &|p| c.progress.store((p * 1000.) as u32, Ordering::Relaxed));
    let db = app.db.lock().unwrap_or_else(|e| e.into_inner());
    db.set_setting("backup_failed", if r.is_ok() { "0" } else { "1" })?;
    db.log_admin(who, "srv", "backup", json!({ "ok": r.is_ok() }))?;
    match r {
        Ok(b) => {
            folio_log::info("cloud: backup made", &[("bytes", b.bytes.into())]);
            let n = keep(&db)?;
            drop(db);
            c.store.prune(n)?;
        }
        Err(e) => {
            folio_log::error("cloud: backup failed", &[("error", folio_log::err(&e))]);
            db.add_error("backup", None, "backup")?;
        }
    }
    Ok(())
}

pub async fn backup(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>) -> Res {
    if a.app.copies.is_none() {
        return Err(AdminErr::conflict("no folder for the backups"));
    }
    if running(&a.app) {
        return Err(AdminErr::conflict("one is being made"));
    }
    let app = a.app.clone();
    tokio::task::spawn_blocking(move || {
        if let Err(e) = make_backup(&app, &who.email) {
            folio_log::error("cloud: after the backup", &[("error", folio_log::err(&e))]);
        }
    });
    Ok(done().into_response())
}

pub async fn check(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<String>) -> Res {
    let ok = blocking(&a.app, move |app| {
        let Some(c) = &app.copies else { return Ok(None) };
        if !c.store.list()?.iter().any(|b| b.id == id) {
            return Ok(None);
        }
        let ok = c.store.check(&id)?;
        app.db.lock().unwrap_or_else(|e| e.into_inner()).log_admin(&who.email, "srv", "backup_check", json!({ "ok": ok }))?;
        Ok(Some(ok))
    })
    .await?
    .ok_or_else(AdminErr::gone)?;
    Ok(Json(json!({ "ok": ok })).into_response())
}

#[derive(Deserialize)]
pub struct Keep {
    n: usize,
}

pub async fn set_keep(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Body(req): Body<Keep>) -> Res {
    if !KEEP.contains(&req.n) {
        return Err(AdminErr::bad("7, 14 or 30"));
    }
    let deleted = blocking(&a.app, move |app| {
        let n_now = app.copies.as_ref().map(|c| c.store.list()).transpose()?.unwrap_or_default().len();
        let db = app.db.lock().unwrap_or_else(|e| e.into_inner());
        if n_now > req.n && req.n < keep(&db)? && !db.take_confirmation(&who.token_hash)? {
            return Ok(None);
        }
        db.set_setting("backup_keep", &req.n.to_string())?;
        db.log_admin(&who.email, "srv", "keep", json!({ "n": req.n }))?;
        drop(db);
        // While one is being made, its end deletes the ones too many.
        Ok(Some(match &app.copies {
            Some(c) if !running(app) => c.store.prune(req.n)?,
            _ => 0,
        }))
    })
    .await?
    .ok_or_else(AdminErr::confirm)?;
    Ok(Json(json!({ "deleted": deleted })).into_response())
}

/// Every night at the hour of the options (UTC), or as soon as one is a day late or there is none.
pub(crate) fn backup_due(app: &App) -> anyhow::Result<bool> {
    let Some(c) = &app.copies else { return Ok(false) };
    if app.db.lock().unwrap_or_else(|e| e.into_inner()).setting("backup_failed")?.as_deref() == Some("1") {
        // The disk or the folder may be back: once an hour.
        let last = app.db.lock().unwrap_or_else(|e| e.into_inner()).server_errors()?.into_iter().find(|e| e.kind == "backup").map_or(0, |e| e.last);
        return Ok(now_ms() - last > 3600 * 1000);
    }
    if let Some(h) = &app.home {
        return Ok(crate::home::backup_due(&h.settings(), c.store.list()?.first().map(|b| b.at_ms), now_ms()));
    }
    let Some(last) = c.store.list()?.first().map(|b| now_ms() - b.at_ms) else { return Ok(true) };
    let hour = now_ms() / (3600 * 1000) % 24;
    Ok(last > 26 * 3600 * 1000 || (last > 20 * 3600 * 1000 && hour == app.cfg.backup_hour as i64))
}

// ------------------------------------------------------------------ mail, errors, log

pub async fn mail_test(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>) -> Res {
    if !crate::account::under_limit(&a.app, "admin-mail-test".into(), 20) {
        return Err(AdminErr::new(StatusCode::TOO_MANY_REQUESTS, "wait", "too many tests"));
    }
    let ok = a.app.mail(&who.email, Mail::Test, None).await.is_ok();
    a.app.db(move |db| db.log_admin(&who.email, "srv", "mail_test", json!({ "ok": ok }))).await?;
    Ok(Json(json!({ "ok": ok })).into_response())
}

pub async fn error_seen(State(a): State<Arc<Admin>>, Path(kind): Path<String>) -> Res {
    a.app.db(move |db| db.forget_error(&kind)).await?;
    Ok(done().into_response())
}

#[derive(Deserialize)]
pub struct LogPage {
    kind: Option<String>,
    before: Option<i64>,
}

pub async fn log(State(a): State<Arc<Admin>>, Query(q): Query<LogPage>) -> Res {
    let (entries, more) = a.app.db(move |db| db.admin_log(q.kind.as_deref().filter(|k| !k.is_empty()), q.before)).await?;
    Ok(Json(json!({ "entries": entries, "more": more })).into_response())
}

impl App {
    /// Count an error for the panel, without holding the caller up.
    pub(crate) fn note_error(self: &Arc<Self>, kind: &'static str, account: Option<Uuid>, detail: String) {
        self.metrics.error();
        let app = self.clone();
        tokio::spawn(async move {
            if let Err(e) = app.db(move |db| db.add_error(kind, account, &detail)).await {
                folio_log::error("cloud: an error could not be counted", &[("error", folio_log::err(&e))]);
            }
        });
    }
}

/// Write to the administrators about the problems that have begun since the last time (on a blocking thread).
/// That the mail fails, only the panel can say.
pub(crate) fn alert(app: &App) -> anyhow::Result<()> {
    let mut now: Vec<String> = health(app)?.problems.into_iter().filter(|p| p != "mail").collect();
    let own = app.home.as_ref().map(|h| h.settings());
    if let Some(s) = &own {
        if !s.ready {
            return Ok(());
        }
        now = crate::home::own_problems(app, s, now)?;
    }
    let (told, admins) = {
        let db = app.db.lock().unwrap_or_else(|e| e.into_inner());
        (db.setting("alerted")?.unwrap_or_default(), db.admin_emails()?)
    };
    let told: Vec<&str> = told.split(',').filter(|s| !s.is_empty()).collect();
    let new: Vec<String> = now.iter().filter(|p| !told.contains(&p.as_str())).cloned().collect();
    if new.is_empty() && told.len() == now.len() {
        return Ok(());
    }
    let mut sent = true;
    if !new.is_empty() && !admins.is_empty() {
        let panel = if own.is_some() { crate::home::panel_url(app) } else { app.admin_url.lock().unwrap_or_else(|e| e.into_inner()).clone() };
        let mail = Mail::Alert { problems: new.clone(), panel: panel.unwrap_or_default() };
        sent = if let Some(s) = &own { crate::home::tell(app, s, &mail) } else { admins.iter().fold(false, |ok, to| app.mail_now(to, &mail).is_ok() || ok) };
    }
    // What could not be sent is tried again.
    let told: Vec<&str> = now.iter().filter(|p| sent || !new.contains(p)).map(String::as_str).collect();
    app.db.lock().unwrap_or_else(|e| e.into_inner()).set_setting("alerted", &told.join(","))
}
