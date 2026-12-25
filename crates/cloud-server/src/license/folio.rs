//! Folio's side: a server asks, whoever bought the licence says yes on the website, and the server takes it. That server
//! never sees who they are nor their password (as in RFC 8628).

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::crypto::{b64url, random};
use rusqlite::{OptionalExtension as _, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::{Signed, WATCHED_MS, key_of};
use crate::App;
use crate::account::under_limit;
use crate::billing::till;
use crate::db::{Db, now_ms};
use crate::oauth::private;
use crate::oauth::token::{ApiErr, caller};

type Api = Result<Response, ApiErr>;

const ASK_MS: i64 = 15 * 60_000;
/// Nothing that reads as something else.
const LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

fn no(code: &'static str, why: &'static str) -> ApiErr {
    ApiErr(StatusCode::CONFLICT, code, why)
}

fn gone() -> ApiErr {
    ApiErr(StatusCode::NOT_FOUND, "gone", "there is no such request, or its time is over")
}

/// Only Folio's own server gives licences.
fn here(app: &App) -> Result<(), ApiErr> {
    if app.is_own() { Err(ApiErr(StatusCode::NOT_FOUND, "gone", "not here")) } else { Ok(()) }
}

fn few(app: &App, what: &str, who: impl std::fmt::Display, n: u32) -> Result<(), ApiErr> {
    if under_limit(app, format!("licence-{what}:{who}"), n) { Ok(()) } else { Err(ApiErr(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "too many requests")) }
}

// ------------------------------------------------------------------ what the servers ask

#[derive(Deserialize)]
pub struct Ask {
    install: Uuid,
    name: String,
    version: String,
    major: u32,
}

/// The code to type on the website, and what the server comes back with.
pub async fn ask(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, Json(q): Json<Ask>) -> Api {
    here(&app)?;
    few(&app, "ask", crate::proxy::limit_key(peer.ip()), 30)?;
    let short = |s: &str, n: usize| s.chars().filter(|c| !c.is_control()).take(n).collect::<String>();
    let (name, version) = (short(q.name.trim(), 60), short(&q.version, 40));
    let code: String = random::<8>().iter().map(|b| LETTERS[(b % 32) as usize] as char).collect();
    let secret = b64url(&random::<32>()[..]);
    let (c, s, expires, a) = (code.clone(), hash(&secret), now_ms() + ASK_MS, app.clone());
    let page = app
        .db(move |db| {
            db.conn().execute("DELETE FROM activations WHERE expires < ?1 OR install = ?2", params![now_ms(), q.install.to_string()])?;
            db.conn().execute(
                "INSERT INTO activations(code, secret, install, name, version, major, asked, expires) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![c, s, q.install.to_string(), name, version, q.major, now_ms(), expires],
            )?;
            Ok(till(&a, db)?.map(|t| t.page).unwrap_or_default())
        })
        .await?;
    // On the website that sells them, wherever it is.
    let site = page.parse::<webauthn_rs::prelude::Url>().ok().filter(|u| u.has_host()).map(|u| u.origin().ascii_serialization());
    Ok(private(Json(json!({ "code": format!("{}-{}", &code[..4], &code[4..]), "secret": secret, "site": site, "expires_ms": expires }))))
}

#[derive(Deserialize)]
pub struct Poll {
    secret: String,
}

pub async fn poll(State(app): State<Arc<App>>, Json(q): Json<Poll>) -> Api {
    here(&app)?;
    let (h, a) = (hash(&q.secret), app.clone());
    let v = app
        .db(move |db| {
            let row = db.conn().query_row("SELECT license FROM activations WHERE secret = ?1 AND expires > ?2", params![h, now_ms()], |r| r.get::<_, Option<String>>(0)).optional()?;
            let Some(license) = row else { return Ok(json!({ "state": "expired" })) };
            let Some(license) = license else { return Ok(json!({ "state": "waiting" })) };
            // It stays until its time is over: an answer that is lost on the way is asked for again.
            Ok(answer(&a, db, license.parse()?, &h)?)
        })
        .await?;
    Ok(private(Json(v)))
}

#[derive(Deserialize)]
pub struct Mine {
    id: Uuid,
    secret: String,
}

/// Is it still good? What a server asks now and then while the payment may be given back.
pub async fn check(State(app): State<Arc<App>>, Json(q): Json<Mine>) -> Api {
    here(&app)?;
    let (h, a) = (hash(&q.secret), app.clone());
    let v = app.db(move |db| answer(&a, db, q.id, &h)).await?;
    Ok(private(Json(v)))
}

fn answer(app: &App, db: &Db, id: Uuid, token: &[u8]) -> anyhow::Result<Value> {
    let Some(l) = db.licenses(None)?.into_iter().find(|l| l.id == id) else { return Ok(json!({ "state": "moved" })) };
    let held = db.conn().query_row("SELECT install FROM licenses WHERE id = ?1 AND token = ?2 AND install IS NOT NULL", params![id.to_string(), token], |r| r.get::<_, String>(0)).optional()?;
    let Some(install) = held else { return Ok(json!({ "state": "moved" })) };
    if l.refunded.is_some() {
        db.conn().execute("UPDATE licenses SET seen_at = ?2 WHERE id = ?1", params![id.to_string(), now_ms()])?;
        return Ok(json!({ "state": "refunded" }));
    }
    let fixed = now_ms() > l.bought + WATCHED_MS;
    db.conn().execute("UPDATE licenses SET seen_at = ?2, fixed_at = CASE WHEN ?3 THEN COALESCE(fixed_at, ?2) END WHERE id = ?1", params![id.to_string(), now_ms(), fixed])?;
    let signed = Signed { id, install: install.parse()?, major: l.major, max_editors: l.max_editors, bought: l.bought, fixed };
    Ok(json!({ "state": "ok", "license": signed.seal(&key_of(&app.setup))?, "until_ms": l.bought + WATCHED_MS }))
}

/// The server lets it go, to be put in another. Said twice, it is the same.
pub async fn release(State(app): State<Arc<App>>, Json(q): Json<Mine>) -> Api {
    here(&app)?;
    let h = hash(&q.secret);
    app.db(move |db| {
        if db.conn().query_row("SELECT 1 FROM licenses WHERE id = ?1 AND token = ?2", params![q.id.to_string(), h], |_| Ok(())).optional()?.is_some() {
            db.free_license(q.id)?;
        }
        Ok(())
    })
    .await?;
    Ok(private(Json(json!({}))))
}

// ------------------------------------------------------------------ what the website asks

/// As it is typed: with its dash or without, in any case.
fn code_of(s: &str) -> String {
    s.chars().filter(char::is_ascii_alphanumeric).take(9).collect::<String>().to_ascii_uppercase()
}

pub async fn activation(State(app): State<Arc<App>>, headers: HeaderMap, Path(code): Path<String>) -> Api {
    here(&app)?;
    let who = caller(&app, &headers, "licenses").await?.account;
    few(&app, "code", who, 40)?;
    let v = app
        .db(move |db| {
            let Some(a) = db.activation(&code_of(&code))? else { return Ok(None) };
            let good: Vec<Uuid> = db.licenses(Some(who))?.into_iter().filter(|l| l.takes(&a)).map(|l| l.id).collect();
            Ok(Some(json!({ "server": { "name": a.name, "version": a.version }, "asked_ms": a.asked, "expires_ms": a.expires, "licenses": good })))
        })
        .await?
        .ok_or_else(gone)?;
    Ok(private(Json(v)))
}

#[derive(Deserialize)]
pub struct Approve {
    license_id: Uuid,
}

pub async fn approve(State(app): State<Arc<App>>, headers: HeaderMap, Path(code): Path<String>, body: Result<Json<Approve>, JsonRejection>) -> Api {
    here(&app)?;
    // Who asks comes before what they say.
    let who = caller(&app, &headers, "licenses").await?.account;
    let Ok(Json(q)) = body else { return Err(ApiErr(StatusCode::BAD_REQUEST, "bad_request", "not what this takes")) };
    few(&app, "code", who, 40)?;
    app.db(move |db| {
        let Some(a) = db.activation(&code_of(&code))? else { return Ok(Err(gone())) };
        let Some(l) = db.licenses(Some(who))?.into_iter().find(|l| l.id == q.license_id) else { return Ok(Err(gone())) };
        if l.refunded.is_some() || l.major < a.major {
            return Ok(Err(no("bad_license", "that licence is not good for this server")));
        }
        if !l.takes(&a) {
            return Ok(Err(no("already_activated", "that licence is in another server")));
        }
        let tx = db.conn().unchecked_transaction()?;
        // The one this server had, if it changes to a bigger one.
        tx.execute("UPDATE licenses SET install = NULL, token = NULL, server = NULL, active_at = NULL, released_at = ?2 WHERE install = ?1 AND id <> ?3", params![a.install, now_ms(), l.id.to_string()])?;
        tx.execute(
            "UPDATE licenses SET install = ?2, server = ?3, token = ?4, active_at = ?5, seen_at = ?5, released_at = NULL, move_asked = NULL WHERE id = ?1",
            params![l.id.to_string(), a.install, a.name, a.secret, now_ms()],
        )?;
        tx.execute("UPDATE activations SET license = ?2 WHERE code = ?1", params![a.code, l.id.to_string()])?;
        tx.commit()?;
        Ok(Ok(()))
    })
    .await??;
    Ok(private(Json(json!({}))))
}

/// The server it is in is broken and cannot let it go: Folio decides.
pub async fn ask_move(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<String>) -> Api {
    here(&app)?;
    let who = caller(&app, &headers, "licenses").await?.account;
    let id: Uuid = id.parse().map_err(|_| gone())?;
    let n = app
        .db(move |db| {
            Ok(db.conn().execute(
                "UPDATE licenses SET move_asked = COALESCE(move_asked, ?3) WHERE id = ?1 AND account_id = ?2 AND install IS NOT NULL AND refunded_at IS NULL",
                params![id.to_string(), who.to_string(), now_ms()],
            )?)
        })
        .await?;
    if n == 0 { Err(gone()) } else { Ok(private(Json(json!({})))) }
}

/// A server that asks, while its time lasts.
pub(crate) struct Asking {
    code: String,
    secret: Vec<u8>,
    install: String,
    name: String,
    version: String,
    major: u32,
    asked: i64,
    expires: i64,
}

impl crate::billing::store::License {
    pub(crate) fn status(&self) -> &'static str {
        match (self.refunded, &self.install, self.released) {
            (Some(_), ..) => "refunded",
            (_, Some(_), _) => "active",
            (_, None, Some(_)) => "moving",
            _ => "unused",
        }
    }

    /// May it be put in that server?
    fn takes(&self, a: &Asking) -> bool {
        self.refunded.is_none() && self.major >= a.major && self.install.as_deref().is_none_or(|i| i == a.install)
    }
}

impl Db {
    fn activation(&self, code: &str) -> anyhow::Result<Option<Asking>> {
        Ok(self
            .conn()
            .query_row("SELECT code, secret, install, name, version, major, asked, expires FROM activations WHERE code = ?1 AND expires > ?2 AND license IS NULL", params![code, now_ms()], |r| {
                Ok(Asking { code: r.get(0)?, secret: r.get(1)?, install: r.get(2)?, name: r.get(3)?, version: r.get(4)?, major: r.get(5)?, asked: r.get(6)?, expires: r.get(7)? })
            })
            .optional()?)
    }

    /// It is in no server. The one that had it stops when it asks, if it still does.
    pub(crate) fn free_license(&self, id: Uuid) -> anyhow::Result<bool> {
        Ok(self.conn().execute(
            "UPDATE licenses SET install = NULL, token = NULL, active_at = NULL, move_asked = NULL, released_at = ?2 WHERE id = ?1 AND install IS NOT NULL",
            params![id.to_string(), now_ms()],
        )? > 0)
    }

    pub(crate) fn keep_license(&self, id: Uuid) -> anyhow::Result<bool> {
        Ok(self.conn().execute("UPDATE licenses SET move_asked = NULL WHERE id = ?1 AND move_asked IS NOT NULL", [id.to_string()])? > 0)
    }
}

/// For the panel: the key to put in `license-keys.txt`.
pub(crate) fn public_key(app: &App) -> String {
    folio_cloud_proto::crypto::hex(&key_of(&app.setup).public())
}
