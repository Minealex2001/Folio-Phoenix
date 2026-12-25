//! The settings an account's devices share (`folio_cloud_proto::settings`): one sealed document and its revision. A
//! device puts another only over the one it has seen; the others are told.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use folio_cloud_proto::api::AccountSettings;
use folio_cloud_proto::settings::valid_len;
use folio_cloud_proto::wire::{self, ServerMsg};
use rusqlite::{OptionalExtension as _, params};

use crate::App;
use crate::account::{body, ready, under_limit};
use crate::db::now_ms;
use crate::http::{Res, cbor, plain};

pub(crate) const SCHEMA_15: &str = "
CREATE TABLE account_settings (account_id TEXT PRIMARY KEY, rev INTEGER NOT NULL, sealed BLOB NOT NULL, updated_at INTEGER NOT NULL);
";

/// Changes an account may make in an hour.
const PER_HOUR: u32 = 1200;

pub async fn get(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = ready(&app, &headers).await?;
    let got = app
        .db(move |db| {
            Ok(db
                .conn()
                .query_row("SELECT rev, sealed FROM account_settings WHERE account_id = ?1", [who.account.to_string()], |r| Ok(AccountSettings { rev: r.get::<_, i64>(0)? as u64, sealed: r.get(1)? }))
                .optional()?)
        })
        .await?;
    Ok(cbor(wire::encode(&got.unwrap_or(AccountSettings { rev: 0, sealed: Vec::new() }))))
}

pub async fn put(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: AccountSettings = body(&b)?;
    if !valid_len(req.sealed.len()) {
        return Err(plain(StatusCode::BAD_REQUEST, "bad sealed settings"));
    }
    if !under_limit(&app, format!("settings:{}", who.account), PER_HOUR) {
        return Err(plain(StatusCode::TOO_MANY_REQUESTS, "too many changes"));
    }
    let rev = req.rev.saturating_add(1).min(i64::MAX as u64);
    let done = app
        .db(move |db| {
            let account = who.account.to_string();
            let n = if req.rev == 0 {
                db.conn().execute("INSERT OR IGNORE INTO account_settings(account_id, rev, sealed, updated_at) VALUES (?1, 1, ?2, ?3)", params![account, req.sealed, now_ms()])?
            } else {
                db.conn().execute(
                    "UPDATE account_settings SET rev = ?2, sealed = ?3, updated_at = ?4 WHERE account_id = ?1 AND rev = ?5",
                    params![account, rev as i64, req.sealed, now_ms(), req.rev.min(i64::MAX as u64) as i64],
                )?
            };
            Ok(n > 0)
        })
        .await?;
    if !done {
        return Err(plain(StatusCode::CONFLICT, "there are newer settings"));
    }
    app.hub.notify(who.account, ServerMsg::SettingsChanged { rev });
    Ok(cbor(wire::encode(&rev)))
}
