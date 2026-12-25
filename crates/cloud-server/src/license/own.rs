//! A company's side: asking for its licence, keeping it, and stopping without one. A server for a family has none of this.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::{Context as _, Result, bail};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse as _;
use folio_cloud_proto::Uuid;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{ALONE_MS, MAJOR, Signed, WATCHED_MS, editors};
use crate::App;
use crate::admin::db::DAY_MS;
use crate::admin::{Admin, AdminErr, Body, Res, done};
use crate::admin::db::AdminWho;
use crate::db::{Db, now_ms};
use crate::home::SEATS;

const KEPT: &str = "own_license";
const INSTALL: &str = "own_install";

/// What this server keeps of its licence. None at all: it is for a family.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Kept {
    license: String,
    secret: String,
    /// The last time Folio said it was good.
    heard: i64,
    /// `refunded`, `moved` (it is in another server) or `released` (from here).
    lost: Option<String>,
    asking: Option<Asking>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Asking {
    code: String,
    secret: String,
    site: Option<String>,
    expires_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// For a family: no licence.
    Family,
    Good,
    Stopped(&'static str),
}

/// What it comes to now: is it stopped, and why.
fn judge(k: &Kept, signed: Option<&Signed>, now: i64) -> Verdict {
    match (k.lost.as_deref(), signed) {
        (Some("refunded"), _) => Verdict::Stopped("refunded"),
        (Some("released"), _) => Verdict::Stopped("released"),
        (Some(_), _) => Verdict::Stopped("moved"),
        (None, None) if k.license.is_empty() => Verdict::Family,
        (None, None) => Verdict::Stopped("elsewhere"),
        (None, Some(s)) if s.major < MAJOR => Verdict::Stopped("major"),
        (None, Some(s)) if !s.fixed && now - k.heard > ALONE_MS => Verdict::Stopped("alone"),
        (None, Some(_)) => Verdict::Good,
    }
}

fn kept(db: &Db) -> Result<Kept> {
    Ok(db.setting(KEPT)?.map(|s| serde_json::from_str(&s)).transpose()?.unwrap_or_default())
}

fn keep(db: &Db, k: &Kept) -> Result<()> {
    db.set_setting(KEPT, &serde_json::to_string(k)?)
}

fn install(db: &Db) -> Result<Uuid> {
    if let Some(i) = db.setting(INSTALL)? {
        return Ok(i.parse()?);
    }
    let i = Uuid::new_v4();
    db.set_setting(INSTALL, &i.to_string())?;
    Ok(i)
}

/// A backup was put here: to its licence this is another server, and the one it came from may go on.
pub(crate) fn another_server(db: &Db) -> Result<()> {
    if kept(db)?.license.is_empty() {
        return Ok(());
    }
    db.set_setting(INSTALL, &Uuid::new_v4().to_string())
}

fn signed(app: &App, db: &Db, k: &Kept) -> Result<Option<Signed>> {
    let mine = install(db)?;
    Ok(Signed::open(&k.license, &app.cfg.license_keys).ok().filter(|s| s.install == mine))
}

/// What the licence says, put to work: at the start, and whenever it changes.
pub(crate) fn settle(app: &App, db: &mut Db) -> Result<Verdict> {
    if !app.is_own() {
        return Ok(Verdict::Family);
    }
    let k = kept(db)?;
    let s = signed(app, db, &k)?;
    let state = judge(&k, s.as_ref(), now_ms());
    db.most_editors = s.as_ref().and_then(|s| s.max_editors);
    db.company = state != Verdict::Family;
    let stopped = matches!(state, Verdict::Stopped(_));
    if app.stopped.swap(stopped, Ordering::SeqCst) != stopped {
        folio_log::warn("licence: the server stops or goes on", &[("stopped", stopped.into())]);
    }
    Ok(state)
}

// ------------------------------------------------------------------ talking to Folio

fn post(app: &App, path: &str, body: Value) -> Result<Value> {
    let r = crate::home::web::agent().post(format!("{}/license/v1/{path}", app.cfg.license_server)).header("Content-Type", "application/json").send(serde_json::to_vec(&body)?)?;
    let status = r.status().as_u16();
    if status != 200 {
        bail!("Folio's server answered {status}");
    }
    Ok(serde_json::from_slice(&r.into_body().with_config().limit(64 << 10).read_to_vec()?)?)
}

/// What Folio said of the licence `secret` opens. Whether anything came of it.
fn take(app: &App, db: &mut Db, secret: &str, v: &Value) -> Result<bool> {
    let mut k = kept(db)?;
    match v["state"].as_str() {
        Some("ok") => {
            let text = v["license"].as_str().context("no licence in the answer")?;
            let s = Signed::open(text, &app.cfg.license_keys)?;
            anyhow::ensure!(s.install == install(db)?, "the licence is another server's");
            k = Kept { license: text.into(), secret: secret.into(), heard: now_ms(), ..Default::default() };
        }
        Some(why @ ("refunded" | "moved")) if k.secret == secret => k.lost = Some(why.into()),
        Some("expired") if k.asking.as_ref().is_some_and(|a| a.secret == secret) => k.asking = None,
        _ => return Ok(false),
    }
    keep(db, &k)?;
    settle(app, db)?;
    Ok(true)
}

fn lock(app: &App) -> std::sync::MutexGuard<'_, Db> {
    app.db.lock().unwrap_or_else(|e| e.into_inner())
}

/// Ask Folio about the licence there is. `Ok(false)`: there is none to ask about, or it is for good.
fn check_now(app: &App) -> Result<bool> {
    let (k, id) = {
        let db = lock(app);
        let k = kept(&db)?;
        let s = signed(app, &db, &k)?;
        match s {
            Some(s) if !s.fixed && k.lost.as_deref() != Some("released") => (k, s.id),
            _ => return Ok(false),
        }
    };
    let v = post(app, "check", json!({ "id": id, "secret": k.secret }))?;
    // Another was put in while it asked.
    let mut db = lock(app);
    if kept(&db)?.secret == k.secret {
        take(app, &mut db, &k.secret, &v)?;
    }
    Ok(true)
}

fn poll_now(app: &App) -> Result<()> {
    let Some(a) = kept(&lock(app))?.asking else { return Ok(()) };
    let v = post(app, "poll", json!({ "secret": a.secret }))?;
    let mut db = lock(app);
    if kept(&db)?.asking.is_some_and(|b| b.secret == a.secret) {
        take(app, &mut db, &a.secret, &v)?;
    }
    Ok(())
}

/// Once a day while it matters, and more often once Folio did not answer.
pub(crate) async fn watch(app: Arc<App>) {
    loop {
        let a = app.clone();
        let r = tokio::task::spawn_blocking(move || {
            let late = {
                let mut db = lock(&a);
                settle(&a, &mut db)?;
                now_ms() - kept(&db)?.heard > DAY_MS
            };
            if late { check_now(&a).map(drop) } else { Ok(()) }
        })
        .await;
        if let Ok(Err(e)) = r {
            folio_log::warn("licence: Folio could not be asked", &[("error", folio_log::err(&e))]);
        }
        tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
    }
}

// ------------------------------------------------------------------ the panel

fn state(app: &App, db: &mut Db) -> Result<Value> {
    let st = settle(app, db)?;
    let k = kept(db)?;
    let s = signed(app, db, &k)?;
    let (name, why) = match st {
        Verdict::Family => ("family", None),
        Verdict::Good => ("good", None),
        Verdict::Stopped(why) => ("stopped", Some(why)),
    };
    let now = now_ms();
    let quiet = s.as_ref().filter(|s| st == Verdict::Good && !s.fixed && now - k.heard > 3 * DAY_MS).map(|_| (k.heard + ALONE_MS - now).max(0) / DAY_MS);
    Ok(json!({
        "state": name, "why": why,
        "license": s.map(|s| json!({ "major": s.major, "max_editors": s.max_editors, "bought_ms": s.bought, "fixed": s.fixed, "watched_until_ms": s.bought + WATCHED_MS })),
        "heard_ms": (k.heard > 0).then_some(k.heard),
        // Folio has not answered for days: those left before it stops.
        "days_left": quiet,
        "editors": editors(db.conn())?, "who": who_edits(db)?,
        "people": db.seats_taken()?, "family_seats": SEATS,
        "asking": k.asking.filter(|a| a.expires_ms > now).map(|a| json!({ "code": a.code, "site": a.site, "expires_ms": a.expires_ms })),
        // Built without the keys of who signs: nothing can be activated.
        "ready": !app.cfg.license_keys.is_empty(),
    }))
}

/// Everybody, with the notebooks each one writes in: who edits first.
fn who_edits(db: &Db) -> Result<Vec<Value>> {
    let mut q = db.conn().prepare(
        "SELECT a.id, a.email, a.suspended_at IS NOT NULL, a.delete_after IS NOT NULL,
           (SELECT COUNT(*) FROM members m JOIN notebooks n ON n.id = m.notebook_id WHERE m.account_id = a.id AND m.role <> 'reader' AND n.deleted_at IS NULL) AS w
         FROM accounts a WHERE a.deleted_at IS NULL ORDER BY (w > 0 AND a.suspended_at IS NULL AND a.delete_after IS NULL) DESC, a.email",
    )?;
    let rows = q.query_map([], |r| {
        Ok(json!({ "id": r.get::<_, String>(0)?, "email": r.get::<_, String>(1)?, "suspended": r.get::<_, bool>(2)?, "leaving": r.get::<_, bool>(3)?, "writes": r.get::<_, u32>(4)? }))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

async fn blocking<T: Send + 'static>(a: &Admin, f: impl FnOnce(&App) -> Result<T> + Send + 'static) -> Result<T, AdminErr> {
    let app = a.app.clone();
    Ok(tokio::task::spawn_blocking(move || f(&app)).await.map_err(anyhow::Error::from)??)
}

fn only_own(a: &Admin) -> Result<(), AdminErr> {
    if a.app.is_own() { Ok(()) } else { Err(AdminErr::gone()) }
}

fn offline(e: &anyhow::Error) -> AdminErr {
    folio_log::warn("licence: Folio could not be asked", &[("error", folio_log::err(e))]);
    AdminErr::new(StatusCode::BAD_GATEWAY, "offline", "Folio's server did not answer")
}

/// While a code waits to be typed, it also asks whether it was.
pub async fn get(State(a): State<Arc<Admin>>) -> Res {
    only_own(&a)?;
    let v = blocking(&a, |app| {
        if let Err(e) = poll_now(app) {
            folio_log::warn("licence: Folio could not be asked", &[("error", folio_log::err(&e))]);
        }
        state(app, &mut lock(app))
    })
    .await?;
    Ok(Json(v).into_response())
}

pub async fn ask(State(a): State<Arc<Admin>>, axum::Extension(who): axum::Extension<AdminWho>) -> Res {
    only_own(&a)?;
    if a.app.cfg.license_keys.is_empty() {
        return Err(AdminErr::new(StatusCode::CONFLICT, "not_ready", "this version cannot be activated"));
    }
    let v = blocking(&a, move |app| {
        let me = install(&lock(app))?;
        let name = app.settings().name;
        let asked = post(app, "ask", json!({ "install": me, "name": name, "version": crate::version(), "major": MAJOR })).and_then(|v| Ok(serde_json::from_value::<Asking>(v)?));
        let asked = match asked {
            Ok(x) => x,
            Err(e) => return Ok(Err(offline(&e))),
        };
        let mut db = lock(app);
        let k = Kept { asking: Some(asked), ..kept(&db)? };
        keep(&db, &k)?;
        db.log_admin(&who.email, "srv", "license_ask", json!({}))?;
        Ok(Ok(state(app, &mut db)?))
    })
    .await??;
    Ok(Json(v).into_response())
}

pub async fn cancel(State(a): State<Arc<Admin>>) -> Res {
    only_own(&a)?;
    blocking(&a, |app| {
        let db = lock(app);
        keep(&db, &Kept { asking: None, ..kept(&db)? })
    })
    .await?;
    Ok(done().into_response())
}

pub async fn check(State(a): State<Arc<Admin>>) -> Res {
    only_own(&a)?;
    let v = blocking(&a, |app| match check_now(app) {
        Ok(_) => Ok(Ok(state(app, &mut lock(app))?)),
        Err(e) => Ok(Err(offline(&e))),
    })
    .await??;
    Ok(Json(v).into_response())
}

/// To put it in another server. This one stops, and keeps everything it has.
pub async fn release(State(a): State<Arc<Admin>>, axum::Extension(who): axum::Extension<AdminWho>, Body(_): Body<Value>) -> Res {
    only_own(&a)?;
    let v = blocking(&a, move |app| {
        let (k, s) = {
            let db = lock(app);
            let k = kept(&db)?;
            let s = signed(app, &db, &k)?;
            let Some(s) = s.filter(|_| k.lost.is_none()) else { return Ok(Err(AdminErr::gone())) };
            (k, s)
        };
        // Folio first: a licence that is nowhere is worse than one that is still here.
        if let Err(e) = post(app, "release", json!({ "id": s.id, "secret": k.secret })) {
            return Ok(Err(offline(&e)));
        }
        let mut db = lock(app);
        keep(&db, &Kept { lost: Some("released".into()), ..k })?;
        db.log_admin(&who.email, "srv", "license_release", json!({}))?;
        Ok(Ok(state(app, &mut db)?))
    })
    .await??;
    Ok(Json(v).into_response())
}

/// Without a licence again, for as many as a family may be.
pub async fn family(State(a): State<Arc<Admin>>, axum::Extension(who): axum::Extension<AdminWho>, Body(_): Body<Value>) -> Res {
    only_own(&a)?;
    let v = blocking(&a, move |app| {
        let mut db = lock(app);
        let k = kept(&db)?;
        // One in use is let go first.
        if k.lost.is_none() && !k.license.is_empty() {
            return Ok(Err(AdminErr::conflict("the licence is in use")));
        }
        if db.seats_taken()? > SEATS {
            return Ok(Err(AdminErr::new(StatusCode::CONFLICT, "too_many", "there are more people than a family may be")));
        }
        keep(&db, &Kept::default())?;
        db.log_admin(&who.email, "srv", "license_family", json!({}))?;
        Ok(Ok(state(app, &mut db)?))
    })
    .await??;
    Ok(Json(v).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stops_only_for_a_reason() {
        let s = |fixed, major| Signed { id: Uuid::nil(), install: Uuid::nil(), major, max_editors: Some(10), bought: 0, fixed };
        let k = |lost: Option<&str>| Kept { license: "x".into(), heard: 1000, lost: lost.map(Into::into), ..Default::default() };
        let far = 1001 + ALONE_MS;
        assert_eq!(judge(&Kept::default(), None, far), Verdict::Family);
        assert_eq!(judge(&k(None), Some(&s(false, 1)), 1000 + ALONE_MS), Verdict::Good);
        assert_eq!(judge(&k(None), Some(&s(false, 1)), far), Verdict::Stopped("alone"));
        assert_eq!(judge(&k(None), Some(&s(true, 1)), far * 100), Verdict::Good, "for good");
        assert_eq!(judge(&k(None), Some(&s(true, 0)), 1000), Verdict::Stopped("major"));
        assert_eq!(judge(&k(None), None, 1000), Verdict::Stopped("elsewhere"));
        for w in ["refunded", "moved", "released"] {
            assert_eq!(judge(&k(Some(w)), Some(&s(true, 1)), 1000), Verdict::Stopped(w));
        }
    }
}
