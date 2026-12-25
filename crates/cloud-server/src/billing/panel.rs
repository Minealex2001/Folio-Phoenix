//! What the administrator does with payments (docs/FOLIO_CLOUD_PANEL.md): who charges, discounts, who pays, licences sold and
//! the schools nobody knew. Prices are edited with their plan (`admin/plans.rs`).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use serde::Deserialize;
use serde_json::{Value, json};
use webauthn_rs::prelude::Url;

use super::offers::{Discount, Every, State as At};
use super::store::{Status, short_id};
use super::stripe::{BASE, EVENTS, Form, Stripe, VERSION, is_id, refused};
use super::{Setup, lock};
use crate::App;
use crate::admin::db::{AdminWho, DAY_MS};
use crate::admin::{Admin, AdminErr, Body, Res, done};
use crate::db::{Db, now_ms};
use crate::mail::Mail;
use crate::plans::FREE;

/// More than anybody would follow.
const MAX_DISCOUNTS: usize = 500;

async fn waiting<T: Send + 'static>(app: &Arc<App>, f: impl FnOnce(&App) -> anyhow::Result<Result<T, AdminErr>> + Send + 'static) -> Result<T, AdminErr> {
    let app = app.clone();
    tokio::task::spawn_blocking(move || f(&app)).await.map_err(anyhow::Error::from)??
}

// ------------------------------------------------------------------ who charges

fn seen(app: &App, db: &Db) -> anyhow::Result<Value> {
    let s = db.billing()?;
    let t = super::till(app, db)?;
    Ok(json!({
        "on": t.as_ref().is_some_and(|t| t.on),
        // «dev»: the pretend one.
        "stripe": if s.key.is_empty() { t.map(|_| "dev") } else if s.account.ends_with("/live") { Some("live") } else { Some("test") },
        "managed": s.managed,
        "page": s.page,
        "address": hook_address(app),
    }))
}

/// Where Stripe tells what happens: it only calls over https.
fn hook_address(app: &App) -> Option<String> {
    app.passkeys.as_ref().map(|p| &p.origin).filter(|o| o.starts_with("https://")).map(|o| format!("{o}/billing/webhook/stripe"))
}

pub async fn get(State(a): State<Arc<Admin>>) -> Res {
    Ok(Json(waiting(&a.app, |app| Ok(Ok(seen(app, &lock(app))?))).await?).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    /// The secret key; empty, no Stripe any more.
    key: Option<String>,
    on: Option<bool>,
    managed: Option<bool>,
    page: Option<String>,
}

pub async fn put(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Body(c): Body<Change>) -> Res {
    let v = waiting(&a.app, move |app| {
        let old = lock(app).billing()?;
        let mut new = old.clone();
        new.on = super::till(app, &lock(app))?.is_some_and(|t| t.on);
        if let Some(p) = &c.page {
            let p = p.trim();
            let good = p.is_empty() || (p.len() <= 500 && Url::parse(p).is_ok_and(|u| u.scheme() == "https" || (app.cfg.dev && u.scheme() == "http")));
            if !good {
                return Ok(Err(AdminErr::bad("page")));
            }
            new.page = p.into();
        }
        if let Some(m) = c.managed {
            new.managed = m;
        }
        if let Some(k) = c.key.as_deref().map(str::trim)
            && let Err(e) = change_key(app, &old, &mut new, k)?
        {
            return Ok(Err(e));
        }
        if let Some(on) = c.on {
            new.on = on;
        }
        if new.on && new.key.is_empty() && app.fake.is_none() {
            return Ok(Err(AdminErr::new(StatusCode::CONFLICT, "no_key", "there is no Stripe key yet")));
        }
        let db = lock(app);
        if new.account != old.account {
            db.forget_stripe()?;
        }
        db.set_billing(&new)?;
        db.log_admin(&who.email, "plan", "billing", json!({ "on": new.on, "managed": new.managed, "key": c.key.is_some() }))?;
        Ok(Ok(seen(app, &db)?))
    })
    .await?;
    Ok(Json(v).into_response())
}

/// Try the key, and ask Stripe to tell this server what happens.
fn change_key(app: &App, old: &Setup, new: &mut Setup, key: &str) -> anyhow::Result<Result<(), AdminErr>> {
    let no = |code: &'static str, m: &str| Ok(Err(AdminErr::new(StatusCode::CONFLICT, code, m)));
    let living = || -> anyhow::Result<bool> { Ok(lock(app).subs()?.iter().any(|s| s.status != Status::Ended)) };
    let at = |k: &str| Stripe::Real { base: BASE.into(), key: k.into() };
    if key.is_empty() {
        if living()? {
            return no("living", "somebody is paying a plan");
        }
        if !old.hook_id.is_empty() {
            let _ = at(&old.key).delete(&format!("/v1/webhook_endpoints/{}", old.hook_id));
        }
        *new = Setup { managed: new.managed, page: new.page.clone(), ..Default::default() };
        return Ok(Ok(()));
    }
    let live = key.starts_with("sk_live_") || key.starts_with("rk_live_");
    if !(live || key.starts_with("sk_test_") || key.starts_with("rk_test_")) || !is_id(key) {
        return Ok(Err(AdminErr::bad("key")));
    }
    let Some(url) = hook_address(app) else { return no("no_address", "the server has no public https address") };
    let s = at(key);
    let said = |e: anyhow::Error| match refused(&e) {
        Some(r) if matches!(r.status, 401 | 403) => Ok(Err(AdminErr::new(StatusCode::CONFLICT, "key_refused", "Stripe does not take that key"))),
        Some(_) => Err(e),
        None => Ok(Err(AdminErr::new(StatusCode::BAD_GATEWAY, "no_stripe", "Stripe does not answer"))),
    };
    let account = match s.get("/v1/account") {
        Ok(v) => format!("{}/{}", v["id"].as_str().unwrap_or_default(), if live { "live" } else { "test" }),
        Err(e) => return said(e),
    };
    if account != old.account && living()? {
        return no("living", "somebody is paying with the other account");
    }
    let mut f = Form::default().set("url", url).set("api_version", VERSION).set("description", "Folio Cloud");
    for (i, e) in EVENTS.iter().enumerate() {
        f = f.set(format!("enabled_events[{i}]"), e);
    }
    let hook = match s.post("/v1/webhook_endpoints", f, None) {
        Ok(v) => v,
        Err(e) => return said(e),
    };
    let (Some(id), Some(secret)) = (hook["id"].as_str().filter(|i| is_id(i)), hook["secret"].as_str()) else { anyhow::bail!("Stripe gave no secret for its notices") };
    // The last one is not needed: two would tell the same twice.
    if account == old.account && !old.hook_id.is_empty() {
        let _ = s.delete(&format!("/v1/webhook_endpoints/{}", old.hook_id));
    }
    (new.key, new.account, new.hook, new.hook_id) = (key.into(), account, secret.into(), id.into());
    Ok(Ok(()))
}

// ------------------------------------------------------------------ discounts

pub async fn discounts(State(a): State<Arc<Admin>>) -> Res {
    let v = a
        .app
        .db(|db| {
            let now = now_ms();
            let (past, all) = (db.prices()?, db.discounts()?);
            let mut out = Vec::new();
            for (id, d) in &all {
                let mut v = serde_json::to_value(d)?;
                v["id"] = json!(id);
                v["state"] = json!(d.state(now));
                v["held"] = json!(db.discount_held(id)?);
                // What it does with each price now on sale, to be seen before anybody else does.
                v["on"] = past
                    .iter()
                    .filter(|p| p.until.is_none() && d.covers(&p.plan, p.every) && d.cut(p.cents) < p.cents)
                    .map(|p| json!({ "plan": p.plan, "every": p.every, "cents": p.cents, "after": d.cut(p.cents), "was": (d.code.is_none()).then(|| super::offers::lowest(&all, &past, p, id, d)) }))
                    .collect();
                out.push(v);
            }
            Ok(json!({ "discounts": out }))
        })
        .await?;
    Ok(Json(v).into_response())
}

/// What the page sends of one: what only the server knows is not taken from it.
fn clean(d: Discount) -> Result<Discount, AdminErr> {
    let code = d.code.map(|c| c.split_whitespace().collect::<String>().to_uppercase()).filter(|c| !c.is_empty());
    let d = Discount { name: d.name.trim().into(), code, from: if d.from <= 0 { now_ms() } else { d.from }, stopped: None, gone: None, uses: 0, ..d };
    match d.problem() {
        Some(p) => Err(AdminErr::bad(p)),
        None => Ok(d),
    }
}

fn may_have(db: &Db, id: Option<&str>, d: &Discount) -> anyhow::Result<Result<(), AdminErr>> {
    let plans = db.plans()?;
    if d.to.as_ref().is_some_and(|t| t.iter().any(|p| p == FREE || !plans.iter().any(|r| r.id == *p))) {
        return Ok(Err(AdminErr::bad("to")));
    }
    let now = now_ms();
    let taken = |x: &(String, Discount)| Some(x.0.as_str()) != id && x.1.code.is_some() && x.1.code == d.code && matches!(x.1.state(now), At::On | At::Next);
    if db.discounts()?.iter().any(taken) {
        return Ok(Err(AdminErr::new(StatusCode::CONFLICT, "code_taken", "another discount has that code")));
    }
    Ok(Ok(()))
}

pub async fn new_discount(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Body(d): Body<Discount>) -> Res {
    let d = clean(d)?;
    let id = a
        .app
        .db(move |db| {
            if db.discounts()?.len() >= MAX_DISCOUNTS {
                return Ok(Err(AdminErr::conflict("too many discounts")));
            }
            if let Err(e) = may_have(db, None, &d)? {
                return Ok(Err(e));
            }
            let id = short_id();
            db.put_discount(&id, &d)?;
            db.log_admin(&who.email, "plan", "discount_new", json!({ "name": d.name }))?;
            Ok(Ok(id))
        })
        .await??;
    Ok(Json(json!({ "id": id })).into_response())
}

pub async fn edit_discount(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<String>, Body(d): Body<Discount>) -> Res {
    let d = clean(d)?;
    a.app
        .db(move |db| {
            let Some((_, old)) = db.discounts()?.into_iter().find(|(i, _)| *i == id) else { return Ok(Err(AdminErr::gone())) };
            if let Err(e) = may_have(db, Some(&id), &d)? {
                return Ok(Err(e));
            }
            // What somebody already has does not change under them: how long it is offered does.
            let same = Discount { name: old.name.clone(), until: old.until, max: old.max, stopped: None, gone: None, uses: 0, ..d.clone() } == Discount { stopped: None, gone: None, uses: 0, ..old.clone() };
            if db.discount_held(&id)? && !same {
                return Ok(Err(AdminErr::conflict("somebody has it: only its name, its end and how many can change")));
            }
            let gone = old.gone.filter(|_| d.max.is_some_and(|m| old.uses >= m));
            db.put_discount(&id, &Discount { stopped: old.stopped, gone, ..d.clone() })?;
            db.log_admin(&who.email, "plan", "discount_edit", json!({ "name": d.name }))?;
            Ok(Ok(()))
        })
        .await??;
    Ok(done().into_response())
}

/// Nobody else gets it. Who has it keeps it.
pub async fn stop_discount(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<String>) -> Res {
    a.app
        .db(move |db| {
            let Some((_, mut d)) = db.discounts()?.into_iter().find(|(i, _)| *i == id) else { return Ok(Err(AdminErr::gone())) };
            d.stopped = d.stopped.or(Some(now_ms()));
            db.put_discount(&id, &d)?;
            db.log_admin(&who.email, "plan", "discount_stop", json!({ "name": d.name }))?;
            Ok(Ok(()))
        })
        .await??;
    Ok(done().into_response())
}

/// Only one that nobody could have seen: the lowest price of the last 30 days is reckoned with the others.
pub async fn delete_discount(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<String>) -> Res {
    a.app
        .db(move |db| {
            let Some((_, d)) = db.discounts()?.into_iter().find(|(i, _)| *i == id) else { return Ok(Err(AdminErr::gone())) };
            let end = [d.stopped, d.until, d.gone].into_iter().flatten().min();
            let old = end.is_some_and(|e| e < now_ms() - 31 * DAY_MS);
            if db.discount_held(&id)? || !(d.from > now_ms() || old) {
                return Ok(Err(AdminErr::conflict("it was offered: stop it")));
            }
            db.delete_discount(&id)?;
            db.log_admin(&who.email, "plan", "discount_delete", json!({ "name": d.name }))?;
            Ok(Ok(()))
        })
        .await??;
    Ok(done().into_response())
}

// ------------------------------------------------------------------ who pays

pub async fn subscriptions(State(a): State<Arc<Admin>>) -> Res {
    let v = a
        .app
        .db(|db| {
            // Its page in Stripe; the pretend one has none.
            let b = db.billing()?;
            let (stripe, live) = b.account.rsplit_once('/').unwrap_or_default();
            let base = (!b.key.is_empty() && stripe.starts_with("acct_")).then(|| format!("https://dashboard.stripe.com/{stripe}/{}subscriptions/", if live == "live" { "" } else { "test/" }));
            let names: Vec<(String, Value)> = db.discounts()?.into_iter().map(|(i, d)| (i, json!(d.name))).collect();
            let mut out = Vec::new();
            // In a month, what is paid now.
            let mut month = 0;
            for s in db.subs()? {
                let mut v = serde_json::to_value(&s)?;
                v["email"] = json!(db.email_of(s.account)?.filter(|e| !e.starts_with("deleted:")));
                v["discount"] = names.iter().find(|(i, _)| Some(i) == s.discount.as_ref()).map_or(Value::Null, |n| n.1.clone());
                v["at"] = json!(base.as_ref().map(|u| format!("{u}{}", s.id)));
                v["student"] = json!(s.cut.as_deref() == Some("student"));
                if matches!(s.status, Status::Active | Status::PastDue) {
                    let all = s.next_cents * i64::from(s.seats.unwrap_or(1));
                    month += if s.every == Every::Year { all / 12 } else { all };
                }
                out.push(v);
            }
            Ok(json!({ "subscriptions": out, "given": db.grants()?, "month_cents": month }))
        })
        .await?;
    Ok(Json(v).into_response())
}

pub async fn licenses(State(a): State<Arc<Admin>>) -> Res {
    let key = crate::license::folio::public_key(&a.app);
    let v = a
        .app
        .db(move |db| {
            let mut out = Vec::new();
            for l in db.licenses(None)? {
                let mut v = serde_json::to_value(&l)?;
                v["status"] = json!(l.status());
                v["watched_until"] = json!(l.bought + crate::license::WATCHED_MS);
                v["email"] = json!(db.email_of(l.account)?.filter(|e| !e.starts_with("deleted:")));
                out.push(v);
            }
            Ok(json!({ "licenses": out, "key": key }))
        })
        .await?;
    Ok(Json(v).into_response())
}

/// Its server is broken: it can be put in another. The old one stops when it asks, unless its licence was fixed already.
pub async fn free_license(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<folio_cloud_proto::Uuid>) -> Res {
    settle_move(a, who, id, true).await
}

pub async fn keep_license(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<folio_cloud_proto::Uuid>) -> Res {
    settle_move(a, who, id, false).await
}

async fn settle_move(a: Arc<Admin>, who: AdminWho, id: folio_cloud_proto::Uuid, free: bool) -> Res {
    a.app
        .db(move |db| {
            if !(if free { db.free_license(id)? } else { db.keep_license(id)? }) {
                return Ok(Err(AdminErr::gone()));
            }
            db.log_admin(&who.email, "plan", if free { "license_free" } else { "license_keep" }, json!({ "license": id }))?;
            Ok(Ok(()))
        })
        .await??;
    Ok(done().into_response())
}

// ------------------------------------------------------------------ schools

pub async fn schools(State(a): State<Arc<Admin>>) -> Res {
    Ok(Json(json!({ "schools": a.app.db(|db| db.schools()).await? })).into_response())
}

#[derive(Deserialize)]
pub struct School {
    domain: String,
    ok: bool,
}

pub async fn set_school(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Body(req): Body<School>) -> Res {
    let domain = req.domain.trim().trim_start_matches('@').trim_end_matches('.').to_ascii_lowercase();
    if !crate::home::settings::is_domain(&domain) {
        return Err(AdminErr::bad("domain"));
    }
    let ok = req.ok;
    let tell: Vec<String> = a
        .app
        .db(move |db| {
            // «gmail.com» would make everybody a student.
            if ok && db.is_free_mail(&domain) {
                return Ok(Err(AdminErr::new(StatusCode::CONFLICT, "free_mail", "anybody can have an address there")));
            }
            let who_waited = db.set_school(&domain, ok)?;
            db.log_admin(&who.email, "plan", if ok { "school_yes" } else { "school_no" }, json!({ "domain": domain }))?;
            let mut out = Vec::new();
            for id in who_waited {
                out.extend(db.email_of(id)?.filter(|e| !e.starts_with("deleted:")));
            }
            Ok(Ok(out))
        })
        .await??;
    let app = a.app.clone();
    tokio::task::spawn_blocking(move || {
        for e in tell {
            let _ = app.mail_now(&e, &Mail::School { ok });
        }
        if let Err(e) = super::tick(&app) {
            folio_log::warn("billing: the look after a school failed", &[("error", folio_log::err(&e))]);
        }
    });
    Ok(done().into_response())
}

pub async fn forget_school(State(a): State<Arc<Admin>>, Path(domain): Path<String>) -> Res {
    a.app.db(move |db| db.forget_school(&domain)).await?;
    Ok(done().into_response())
}
