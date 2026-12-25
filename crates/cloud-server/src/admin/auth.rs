//! Coming into the panel: the terminal's code makes the first passkey, passkeys open sessions, and a session
//! uses its passkey again before what cannot be undone. Nothing here gives anything to an account's session:
//! administrators are apart, with passkeys of their own.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{ConnectInfo, Extension, Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::Json;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::account::CredId;
use serde::Deserialize;
use serde_json::json;

use super::db::AdminWho;
use super::{Admin, AdminErr, Body, Res, done};
use crate::db::CodeCheck;
use crate::passkey::{Ceremony, label};

const MAX_PASSKEYS: usize = 20;

#[derive(Deserialize)]
pub struct Code {
    code: String,
}

#[derive(Deserialize)]
pub struct NewPasskey {
    setup: Uuid,
    credential: serde_json::Value,
    #[serde(default)]
    label: String,
}

#[derive(Deserialize)]
pub struct UsedPasskey {
    challenge: Uuid,
    credential: serde_json::Value,
}

/// The options without the PRF input, which only the app's passkeys need.
fn options(mut v: serde_json::Value) -> serde_json::Value {
    if let Some(e) = v.pointer_mut("/publicKey/extensions").and_then(|e| e.as_object_mut()) {
        e.remove("prf");
    }
    v
}

fn refused() -> AdminErr {
    AdminErr::new(StatusCode::UNAUTHORIZED, "refused", "the passkey was not accepted")
}

fn limit(a: &Admin, peer: SocketAddr) -> Result<(), AdminErr> {
    crate::passkey::limit(&a.app, peer).map_err(|_| AdminErr::new(StatusCode::TOO_MANY_REQUESTS, "wait", "too many tries"))
}

/// Who a new passkey is for, as the ceremony keeps it.
fn first_of(admin: Uuid) -> Vec<u8> {
    format!("first:{admin}").into_bytes()
}

async fn registration(a: &Arc<Admin>, id: Uuid, email: &str, owner: Vec<u8>) -> Result<(Uuid, serde_json::Value), AdminErr> {
    let existing = a.app.db(move |db| db.admin_passkeys(id, "")).await?;
    if existing.len() >= MAX_PASSKEYS {
        return Err(AdminErr::conflict("too many passkeys"));
    }
    let (o, ceremony) = a.pk.register_options(id, email, existing.iter().filter_map(|p| CredId::parse(&p.id)).collect())?;
    let setup = a.pk.keep(&a.app, ceremony, Some(owner)).map_err(|_| AdminErr::new(StatusCode::TOO_MANY_REQUESTS, "wait", "too many ceremonies"))?;
    Ok((setup, options(o)))
}

pub(crate) fn signed_in(a: &Admin, token: &str) -> Response {
    let mut r = done().into_response();
    r.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_str(&a.cookie(Some(token))).expect("a hex token"));
    r
}

pub async fn first_code(State(a): State<Arc<Admin>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, Body(req): Body<Code>) -> Res {
    limit(&a, peer)?;
    let (id, email) = match a.app.db(move |db| db.check_admin_code(&req.code)).await? {
        Ok(v) => v,
        Err(why) => {
            folio_log::warn("admin: terminal code refused", &[]);
            return Err(match why {
                CodeCheck::Wrong => AdminErr::new(StatusCode::BAD_REQUEST, "wrong_code", "wrong code"),
                _ => AdminErr::new(StatusCode::GONE, "code_gone", "no valid code: make one in the terminal"),
            });
        }
    };
    let (setup, options) = registration(&a, id, &email, first_of(id)).await?;
    Ok(Json(json!({ "setup": setup, "email": email, "options": options })).into_response())
}

/// A code in the server's log, which only who runs it sees: for the first passkey, or if they are all lost.
pub async fn first_ask(State(a): State<Arc<Admin>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, Body(_): Body<serde_json::Value>) -> Res {
    limit(&a, peer)?;
    let given = a.app.cfg.admin_email.clone();
    match a.app.db(move |db| db.code_to_say(given.as_deref())).await? {
        Some(code) => crate::home::say_code(&code),
        None => return Err(AdminErr::new(StatusCode::CONFLICT, "no_admin", "the server has no administrator: --admin-email")),
    }
    Ok(super::done().into_response())
}

pub async fn first_finish(State(a): State<Arc<Admin>>, Body(req): Body<NewPasskey>) -> Res {
    let w = a.pk.take(req.setup).ok_or_else(AdminErr::gone)?;
    let id: Uuid = w
        .token_hash
        .as_deref()
        .and_then(|b| std::str::from_utf8(b).ok()?.strip_prefix("first:")?.parse().ok())
        .ok_or_else(AdminErr::gone)?;
    let (cred, json) = a.pk.check_new(w.ceremony, &req.credential.to_string()).map_err(|_| refused())?;
    let name = label(&req.label);
    let token = a
        .app
        .db(move |db| {
            // The code again: used once, whatever came of the passkey.
            if !db.admin_code_used(id)? || !db.add_admin_passkey(id, &cred, &json, &name)? {
                return Ok(None);
            }
            let (_, email, _) = db.admin_passkey(&cred)?.ok_or_else(|| anyhow::anyhow!("the passkey just stored"))?;
            db.log_admin(&email, "srv", "passkey_add", json!({ "label": name }))?;
            db.log_admin(&email, "srv", "sign_in", json!({}))?;
            db.new_admin_session(id, &cred).map(Some)
        })
        .await?
        .ok_or_else(|| AdminErr::new(StatusCode::GONE, "code_gone", "the code was used or expired"))?;
    folio_log::info("admin: first passkey made with a terminal code", &[]);
    Ok(signed_in(&a, &token))
}

pub async fn use_start(State(a): State<Arc<Admin>>, ConnectInfo(peer): ConnectInfo<SocketAddr>) -> Res {
    limit(&a, peer)?;
    let (o, ceremony) = a.pk.login_options()?;
    let challenge = a.pk.keep(&a.app, ceremony, None).map_err(|_| AdminErr::new(StatusCode::TOO_MANY_REQUESTS, "wait", "too many ceremonies"))?;
    Ok(Json(json!({ "challenge": challenge, "options": options(o) })).into_response())
}

/// Whose passkey was used. One answer for every failure.
async fn used(a: &Arc<Admin>, req: UsedPasskey) -> Result<(Uuid, String, CredId), AdminErr> {
    let run = async {
        let w = a.pk.take(req.challenge).ok_or_else(|| anyhow::anyhow!("no such challenge"))?;
        anyhow::ensure!(matches!(w.ceremony, Ceremony::Login(_)), "another kind of ceremony");
        let (user, id, cred) = a.pk.whose(&req.credential.to_string())?;
        let i2 = id.clone();
        let (admin, email, stored) = a.app.db(move |db| db.admin_passkey(&i2)).await?.ok_or_else(|| anyhow::anyhow!("unknown passkey"))?;
        anyhow::ensure!(admin == user, "the passkey names someone else");
        let json = a.pk.check_use(w.ceremony, &cred, &stored)?;
        let i2 = id.clone();
        a.app.db(move |db| db.admin_passkey_used(&i2, &json)).await?;
        anyhow::Ok((admin, email, id))
    };
    run.await.map_err(|e| {
        folio_log::warn("admin: passkey refused", &[("reason", folio_log::err(&e))]);
        refused()
    })
}

pub async fn login_finish(State(a): State<Arc<Admin>>, Body(req): Body<UsedPasskey>) -> Res {
    let (id, email, cred) = used(&a, req).await?;
    let token = a
        .app
        .db(move |db| {
            db.log_admin(&email, "srv", "sign_in", json!({}))?;
            db.new_admin_session(id, &cred)
        })
        .await?;
    folio_log::info("admin: signed in", &[]);
    Ok(signed_in(&a, &token))
}

pub async fn logout(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>) -> Res {
    a.app.db(move |db| db.end_admin_session(&who.token_hash)).await?;
    let mut r = done().into_response();
    r.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_str(&a.cookie(None)).expect("plain text"));
    Ok(r)
}

pub async fn confirm_finish(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Body(req): Body<UsedPasskey>) -> Res {
    let (id, ..) = used(&a, req).await?;
    if id != who.id {
        return Err(refused());
    }
    a.app.db(move |db| db.admin_confirmed(&who.token_hash)).await?;
    Ok(done().into_response())
}

pub async fn passkeys(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>) -> Res {
    let v = a.app.db(move |db| db.admin_passkeys(who.id, &who.cred)).await?;
    Ok(Json(json!({ "passkeys": v })).into_response())
}

pub async fn passkey_start(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>) -> Res {
    let (setup, options) = registration(&a, who.id, &who.email, who.token_hash.clone()).await?;
    Ok(Json(json!({ "setup": setup, "options": options })).into_response())
}

pub async fn passkey_finish(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Body(req): Body<NewPasskey>) -> Res {
    let w = a.pk.take(req.setup).filter(|w| w.token_hash.as_deref() == Some(&who.token_hash[..])).ok_or_else(AdminErr::gone)?;
    let (cred, json) = a.pk.check_new(w.ceremony, &req.credential.to_string()).map_err(|_| refused())?;
    let name = label(&req.label);
    let added = a
        .app
        .db(move |db| {
            let ok = db.add_admin_passkey(who.id, &cred, &json, &name)?;
            if ok {
                db.log_admin(&who.email, "srv", "passkey_add", json!({ "label": name }))?;
            }
            Ok(ok)
        })
        .await?;
    if added { Ok(done().into_response()) } else { Err(AdminErr::conflict("that passkey is there already")) }
}

pub async fn passkey_remove(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<String>) -> Res {
    let r = a
        .app
        .db(move |db| {
            let r = db.remove_admin_passkey(who.id, &id)?;
            if let Some(Some(name)) = &r {
                db.log_admin(&who.email, "srv", "passkey_remove", json!({ "label": name }))?;
            }
            Ok(r)
        })
        .await?;
    match r {
        None => Err(AdminErr::gone()),
        Some(None) => Err(AdminErr::conflict("the last passkey stays")),
        Some(Some(_)) => Ok(done().into_response()),
    }
}
