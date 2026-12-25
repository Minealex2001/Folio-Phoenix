//! What people do with their own account: move it to another address, take what the server knows of it, delete
//! it and change their mind; and the notices the server mails them ([`tell`]).
//!
//! Deleting an account waits [`GRACE_MS`]. Until then its owner may sign in and prove it is them, as always, and
//! then only keep it ([`crate::http::Access::Returning`]); what an administrator deletes is not theirs to undo.
//! What it owned and others use is handed over first: they would lose it.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{ConnectInfo, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse as _;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::{ChangeEmail, ChangeEmailFinish, Deleting};
use folio_cloud_proto::opaque;
use folio_cloud_proto::wire::{self, Reject, Role};
use rusqlite::{OptionalExtension as _, params};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::App;
use crate::account::{EmailQuery, body, code_hash, has_reauth, may_send_code, needs_reauth, new_code, normalize_email, ready};
use crate::admin::db::GRACE_MS;
use crate::db::{CodeCheck, Db, now_ms};
use crate::http::{HttpErr, Res, auth_returning, cbor, plain};
use crate::mail::{Lang, Mail};

/// Mail a notice to an account, without making the request wait for it (or fail with it).
pub(crate) fn tell(app: &Arc<App>, account: Uuid, mail: Mail) {
    let app = app.clone();
    tokio::spawn(async move {
        match app.db(move |db| db.email_of(account)).await {
            // Its failure is noted by `App::mail`.
            Ok(Some(to)) => drop(app.mail(&to, mail, None).await),
            Ok(None) => {}
            Err(_) => folio_log::error("mail: the address of an account could not be read", &[]),
        }
    });
}

/// Under which a code to move `account` to `email` is kept: no address has spaces, so it is never a sign-in's.
fn change_key(account: Uuid, email: &str) -> String {
    format!("change {account} {email}")
}

fn address(e: &str) -> Result<String, HttpErr> {
    normalize_email(e).ok_or_else(|| plain(StatusCode::BAD_REQUEST, "invalid email"))
}

fn taken() -> HttpErr {
    plain(StatusCode::CONFLICT, "that address has an account already")
}

pub async fn email_start(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let email = address(&body::<ChangeEmail>(&b)?.email)?;
    if !has_reauth(&app, &who.token_hash, &opaque::owner_account(who.account)) {
        return Err(needs_reauth());
    }
    may_send_code(&app, peer, &email)?;
    let e2 = email.clone();
    // Who is signed in can look addresses up anyway.
    if app.db(move |db| db.account_by_email(&e2)).await?.is_some() {
        return Err(taken());
    }
    let (key, code) = (change_key(who.account, &email), Zeroizing::new(new_code()));
    let (h, ttl) = (code_hash(&app, &key, &code), app.cfg.code_ttl.as_millis() as i64);
    app.db(move |db| db.put_code(&key, &h, ttl)).await?;
    if app.mail(&email, Mail::ChangeCode { code }, Lang::of(&headers).or(who.lang)).await.is_err() {
        return Err(plain(StatusCode::BAD_GATEWAY, "the code could not be sent"));
    }
    Ok(StatusCode::OK.into_response())
}

/// The code is the proof: it was asked for with the password, by this account, for this address.
pub async fn email_finish(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: ChangeEmailFinish = body(&b)?;
    let email = address(&req.email)?;
    let code: String = req.code.chars().filter(char::is_ascii_digit).collect();
    let (key, tries, acc) = (change_key(who.account, &email), app.cfg.code_tries, who.account);
    let h = code_hash(&app, &key, &code);
    let old = app
        .db(move |db| {
            match db.check_code(&key, &h, tries)? {
                CodeCheck::Ok => {}
                CodeCheck::Wrong => return Ok(Err(plain(StatusCode::UNAUTHORIZED, "wrong code"))),
                CodeCheck::Gone => return Ok(Err(plain(StatusCode::GONE, "no valid code: ask for a new one"))),
            }
            Ok(db.change_email(acc, &email)?.ok_or_else(taken))
        })
        .await??;
    folio_log::info("auth: address changed", &[("account", folio_log::text(acc.to_string()))]);
    let (app2, lang) = (app.clone(), Lang::of(&headers).or(who.lang));
    tokio::spawn(async move { drop(app2.mail(&old, Mail::AddressChanged, lang).await) });
    Ok(StatusCode::OK.into_response())
}

/// Everything the server knows of the account, but for what it cannot read (the notebooks, which the app takes
/// itself, and the keys).
pub async fn export(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = ready(&app, &headers).await?;
    let quota = app.cfg.quota_bytes;
    let v = app.db(move |db| db.export(who.account, quota)).await?.ok_or_else(|| plain(StatusCode::NOT_FOUND, "no such account"))?;
    Ok(Json(v).into_response())
}

pub async fn delete(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = ready(&app, &headers).await?;
    let acc = who.account;
    if !has_reauth(&app, &who.token_hash, &opaque::owner_account(acc)) {
        return Err(needs_reauth());
    }
    let (at_ms, devices) = app
        .db(move |db| {
            if db.books_of(acc)?.0.iter().any(|b| b["shared"] == true) {
                return Ok(Err(plain(StatusCode::CONFLICT, "it owns notebooks others use: they need another owner first")));
            }
            if db.holds_a_team(acc)? {
                return Ok(Err(plain(StatusCode::CONFLICT, "nobody else administrates a team of others")));
            }
            let at = now_ms() + GRACE_MS;
            // Not while an administrator's deletion or suspension got in first.
            if !db.leave(acc, at)? {
                return Ok(Err(Reject::Suspended.into()));
            }
            Ok(Ok((at, db.sign_out(acc, None)?)))
        })
        .await??;
    for (d, _) in devices {
        app.hub.revoke_device(d);
        app.links.end_of_device(&app, d);
    }
    folio_log::info("auth: account to be deleted by its owner", &[("account", folio_log::text(acc.to_string()))]);
    tell(&app, acc, Mail::Deleting { at_ms });
    Ok(cbor(wire::encode(&Deleting { at_ms })))
}

pub async fn keep(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = auth_returning(&app, &headers).await?;
    if !who.proven {
        return Err(Reject::Unproven.into());
    }
    let acc = who.account;
    if app.db(move |db| db.stay(acc)).await? {
        folio_log::info("auth: account kept by its owner", &[("account", folio_log::text(acc.to_string()))]);
    }
    Ok(StatusCode::OK.into_response())
}

pub async fn dev_mails(State(app): State<Arc<App>>, Query(q): Query<EmailQuery>) -> Res {
    Ok(Json(app.mailer().sent(&address(&q.email)?)).into_response())
}

impl Db {
    /// Move `account` to `email`, and its invitation, so that the old address is not one more. The old address;
    /// `None` if the new one has an account.
    fn change_email(&mut self, account: Uuid, email: &str) -> anyhow::Result<Option<String>> {
        let id = account.to_string();
        let tx = self.conn.transaction()?;
        let old: String = tx.query_row("SELECT email FROM accounts WHERE id = ?1", [&id], |r| r.get(0))?;
        if tx.query_row("SELECT 1 FROM accounts WHERE email = ?1 AND id <> ?2", params![email, id], |_| Ok(())).optional()?.is_some() {
            return Ok(None);
        }
        if old != email {
            tx.execute("UPDATE accounts SET email = ?2 WHERE id = ?1", params![id, email])?;
            tx.execute("UPDATE OR REPLACE invites SET email = ?2, accepted_at = COALESCE(accepted_at, ?3) WHERE email = ?1", params![old, email, now_ms()])?;
            tx.execute("DELETE FROM email_codes WHERE email = ?1", [&old])?;
        }
        tx.commit()?;
        self.log_admin(email, "acc", "email_own", json!({ "email": email, "from": old }))?;
        Ok(Some(old))
    }

    /// Its owner deletes the account. False if it is not theirs to do (suspended, or going already).
    fn leave(&self, account: Uuid, at: i64) -> anyhow::Result<bool> {
        let n = self.conn.execute("UPDATE accounts SET delete_after = ?2, delete_own = 1 WHERE id = ?1 AND suspended_at IS NULL AND delete_after IS NULL", params![account.to_string(), at])?;
        self.log_own(n, account, "delete_own")
    }

    /// Its owner keeps it after all. False if it was not going.
    fn stay(&self, account: Uuid) -> anyhow::Result<bool> {
        let n = self.conn.execute("UPDATE accounts SET delete_after = NULL, delete_own = 0 WHERE id = ?1 AND delete_own = 1", [account.to_string()])?;
        self.log_own(n, account, "keep_own")
    }

    fn log_own(&self, changed: usize, account: Uuid, action: &str) -> anyhow::Result<bool> {
        if changed > 0 {
            let email = self.email_of(account)?.unwrap_or_default();
            self.log_admin(&email, "acc", action, json!({ "email": email }))?;
        }
        Ok(changed > 0)
    }

    fn export(&self, account: Uuid, default_quota: u64) -> anyhow::Result<Option<Value>> {
        let id = account.to_string();
        let Some(space) = self.space(account, default_quota)? else { return Ok(None) };
        let (created, lang): (i64, Option<String>) =
            self.conn.query_row("SELECT created_at, lang FROM accounts WHERE id = ?1", [&id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let (plan, _) = self.plan_of(account)?;
        let backups: Vec<Value> = self
            .copies(account, None)?
            .into_iter()
            .map(|b| json!({ "notebook": b.notebook, "made_ms": b.at_ms, "bytes": b.bytes, "protected_until_ms": b.locked_until_ms }))
            .collect();
        let invited: Option<i64> = self.conn.query_row("SELECT at FROM invites WHERE email = ?1", [&space.email], |r| r.get(0)).optional()?;
        let devices: Vec<Value> =
            self.devices_of(account)?.into_iter().map(|d| json!({ "id": d.id, "name": d.label, "added_ms": d.added_ms, "last_seen_ms": d.last_seen_ms, "removed": d.revoked })).collect();
        let passkeys: Vec<Value> = self.passkeys_of(account)?.into_iter().map(|p| json!({ "name": p.label, "added_ms": p.created_ms, "last_used_ms": p.last_used_ms })).collect();
        let mut notebooks = Vec::new();
        for n in self.notebooks_of(account)? {
            let others: i64 = self.conn.query_row("SELECT COUNT(*) FROM members WHERE notebook_id = ?1 AND account_id <> ?2 AND account_id NOT IN (SELECT id FROM team_identities)", [&n.id.to_string(), &id], |r| r.get(0))?;
            notebooks.push(json!({ "id": n.id, "owner": n.role == Role::Owner, "bytes": n.bytes, "changed_ms": n.changed_ms, "own_password": n.own_password, "other_members": others, "team": n.team }));
        }
        let mut st = self.conn.prepare("SELECT team_id, role, added_at FROM team_members WHERE account_id = ?1 ORDER BY added_at")?;
        let teams: Vec<Value> =
            st.query_map([&id], |r| Ok(json!({ "id": r.get::<_, String>(0)?, "role": r.get::<_, String>(1)?, "since_ms": r.get::<_, i64>(2)? })))?.collect::<rusqlite::Result<_>>()?;
        let settings: Option<i64> = self.conn.query_row("SELECT updated_at FROM account_settings WHERE account_id = ?1", [&id], |r| r.get(0)).optional()?;
        let mut st = self.conn.prepare("SELECT notebook_id, slug, open, find, at, bytes, withdrawn_at IS NOT NULL FROM pages WHERE account_id = ?1 ORDER BY at")?;
        let pages: Vec<Value> = st
            .query_map([&id], |r| {
                Ok(json!({ "notebook": r.get::<_, String>(0)?, "address": r.get::<_, String>(1)?, "encrypted": !r.get::<_, bool>(2)?, "search_engines": r.get::<_, bool>(3)?, "published_ms": r.get::<_, i64>(4)?, "bytes": r.get::<_, i64>(5)?, "taken_down": r.get::<_, bool>(6)? }))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Some(json!({
            "format": 1,
            "made_ms": now_ms(),
            "account": {
                "id": account, "email": space.email, "created_ms": created, "invited_ms": invited, "plan": plan, "language": lang,
                "used_bytes": space.used_bytes, "limit_bytes": space.quota_bytes, "recovery_key_ms": space.recovery_ms,
            },
            "devices": devices,
            "passkeys": passkeys,
            "notebooks": notebooks,
            "backups": backups,
            "teams": teams,
            "pages": pages,
            // Encrypted: only when they changed.
            "settings_changed_ms": settings,
        })))
    }
}
