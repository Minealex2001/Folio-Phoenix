//! Plans in the panel (C4): what each one gives, edited in a draft and published all at once; and giving a plan to
//! an account by hand. What is for sale, and for how much, goes with them (`billing/`).

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::response::IntoResponse;
use folio_cloud_proto::Uuid;
use serde::Deserialize;
use serde_json::{Value, json};

use super::db::AdminWho;
use super::people::change;
use super::{Admin, AdminErr, Body, Res, done};
use crate::db::now_ms;
use crate::plans::{FREE, Plan};

/// More than anybody would sell.
const MAX_PLANS: usize = 30;

pub async fn list(State(a): State<Arc<Admin>>) -> Res {
    let default = a.app.cfg.quota_bytes;
    let v = a
        .app
        .db(move |db| {
            let rows = db.account_rows(None, default)?;
            let mut out = Vec::new();
            for p in db.plans()? {
                let of: Vec<_> = rows.iter().filter(|r| r.plan == p.id).collect();
                // Whom the draft leaves above its space: they keep all they have, and nothing more goes up.
                let space = p.draft.as_ref().map(|d| d.space.unwrap_or(default));
                let over = space.map_or(0, |s| of.iter().filter(|r| !r.own_limit && r.used > s).count());
                let held = db.plan_held(&p.id)?;
                let mut v = serde_json::to_value(&p)?;
                v["holders"] = of.len().into();
                v["own_limit"] = of.iter().filter(|r| r.own_limit).count().into();
                v["over"] = over.into();
                v["deletable"] = (p.id != FREE && !held).into();
                out.push(v);
            }
            Ok(json!({ "plans": out, "default_space": default }))
        })
        .await?;
    Ok(Json(v).into_response())
}

/// Anything may be kept in a draft; what is wrong with it is said when publishing.
fn fits(p: &Plan) -> Result<(), AdminErr> {
    if [&p.name.es, &p.name.en, &p.about.es, &p.about.en].iter().any(|t| t.chars().count() > 400) { Err(AdminErr::bad("too long")) } else { Ok(()) }
}

pub async fn new(State(a): State<Arc<Admin>>, Body(p): Body<Plan>) -> Res {
    fits(&p)?;
    let id = Uuid::new_v4().simple().to_string()[..8].to_string();
    let id2 = id.clone();
    a.app
        .db(move |db| {
            if db.plans()?.len() >= MAX_PLANS {
                return Ok(Err(AdminErr::conflict("too many plans")));
            }
            db.set_draft(&id2, Some(&p))?;
            Ok(Ok(()))
        })
        .await??;
    Ok(Json(json!({ "id": id })).into_response())
}

pub async fn draft(State(a): State<Arc<Admin>>, Path(id): Path<String>, Body(p): Body<Plan>) -> Res {
    fits(&p)?;
    a.app
        .db(move |db| {
            let Some(row) = db.plans()?.into_iter().find(|r| r.id == id) else { return Ok(Err(AdminErr::gone())) };
            // Back to what is published: there is no draft.
            if row.published.as_ref() == Some(&p) { db.set_draft(&id, None)? } else { db.set_draft(&id, Some(&p))? }
            Ok(Ok(()))
        })
        .await??;
    Ok(done().into_response())
}

pub async fn discard(State(a): State<Arc<Admin>>, Path(id): Path<String>) -> Res {
    a.app.db(move |db| db.set_draft(&id, None)).await?;
    Ok(done().into_response())
}

#[derive(Deserialize)]
pub struct Publish {
    /// The drafts the administrator saw: if another one changed them meanwhile, nothing is published.
    drafts: BTreeMap<String, Plan>,
}

pub async fn publish(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Body(req): Body<Publish>) -> Res {
    a.app
        .db(move |db| {
            let now: BTreeMap<String, Plan> = db.plans()?.into_iter().filter_map(|p| Some((p.id, p.draft?))).collect();
            if now.is_empty() || now != req.drafts {
                return Ok(Err(AdminErr::conflict("the drafts changed")));
            }
            if now.values().any(|p| p.problem().is_some()) {
                return Ok(Err(AdminErr::bad("a plan is not finished")));
            }
            db.publish_plans()?;
            db.log_admin(&who.email, "plan", "plan_publish", json!({ "names": now.values().map(|p| p.name.clone()).collect::<Vec<_>>() }))?;
            Ok(Ok(()))
        })
        .await??;
    Ok(done().into_response())
}

pub async fn delete(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<String>) -> Res {
    a.app
        .db(move |db| {
            let Some(p) = db.plans()?.into_iter().find(|r| r.id == id) else { return Ok(Err(AdminErr::gone())) };
            if id == FREE || db.plan_held(&id)? {
                return Ok(Err(AdminErr::conflict("somebody has that plan")));
            }
            db.delete_plan(&id)?;
            db.log_admin(&who.email, "plan", "plan_delete", json!({ "name": p.published.or(p.draft).unwrap_or_default().name }))?;
            Ok(Ok(()))
        })
        .await??;
    Ok(done().into_response())
}

#[derive(Deserialize)]
pub struct Give {
    plan: String,
    /// `None`: with no end.
    until: Option<i64>,
}

pub async fn give(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<Uuid>, Body(req): Body<Give>) -> Res {
    if req.until.is_some_and(|t| t <= now_ms()) {
        return Err(AdminErr::bad("that day has passed"));
    }
    change(&a, who, id, true, "plan_give", move |db, _| {
        let Some(p) = db.plan(&req.plan)?.filter(|p| p.license.is_none()) else { return Ok(Err(AdminErr::gone())) };
        db.set_grant(id, Some((&req.plan, req.until)))?;
        Ok(Ok(((), json!({ "plan": p.name, "until": req.until }))))
    })
    .await?;
    Ok(done().into_response())
}

pub async fn take(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<Uuid>) -> Res {
    change(&a, who, id, true, "plan_take", move |db, _| {
        let Some((plan, _)) = db.grant_of(id)? else { return Ok(Err(AdminErr::gone())) };
        let name = db.plan(&plan)?.unwrap_or_default().name;
        db.set_grant(id, None)?;
        Ok(Ok(((), Value::Object([("plan".to_string(), json!(name))].into_iter().collect()))))
    })
    .await?;
    Ok(done().into_response())
}
