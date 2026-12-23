//! The backups of their notebooks that accounts keep here (C4; owner, 2026-12-23: on the server itself, nowhere
//! else). Not to be confused with the server's own, `admin/backup.rs`.
//!
//! A backup comes in pieces, already sealed with the account's key, and counts once [`done`] found them all.
//! From then on nobody can delete it for as many days as the plan says: a stolen session, or a program that
//! encrypts everything it reaches, cannot take the backups with it. That is enforced here, in [`Db::delete_copy`]
//! and in [`Db::rotate`]; only the end of the account deletes them before.
//!
//! They are the account's, not the notebook's: they stay when the notebook is deleted from the cloud.

use std::sync::Arc;

use anyhow::Result;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse as _;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::{BackupPolicy, BackupRow, Backups, StartBackup};
use folio_cloud_proto::backup::{ABOUT_LEN, MAX_PIECES, PIECE};
use folio_cloud_proto::crypto::WRAP_OVERHEAD;
use folio_cloud_proto::wire::{self, Reject};
use rusqlite::{OptionalExtension, params};

use crate::App;
use crate::account::{body, ready};
use crate::admin::db::DAY_MS;
use crate::db::{Db, now_ms, uuid_of};
use crate::http::{HttpErr, Res, cbor, octets, plain};

/// A backup that did not finish coming keeps its place this long.
const COMING_MS: i64 = DAY_MS;
/// Of each account's space, the part backups leave free (one in five): notes must not stop syncing because of
/// backups nobody can delete yet.
const LEAVE_FREE: u64 = 5;
/// Backups of an account coming at once.
const MAX_COMING: i64 = 4;

fn folder(account: Uuid, id: &str) -> String {
    format!("copy/{account}/{id}")
}

/// The folder of all of an account's.
pub(crate) fn folder_of(account: Uuid) -> String {
    format!("copy/{account}")
}

/// What there is of a backup.
struct Copy {
    bytes: u64,
    pieces: u32,
    done: bool,
    locked_until: i64,
}

impl Db {
    fn copy(&self, account: Uuid, id: Uuid) -> Result<Option<Copy>> {
        Ok(self
            .conn
            .query_row("SELECT bytes, pieces, at IS NOT NULL, locked_until FROM backups WHERE id = ?1 AND account_id = ?2", [id.to_string(), account.to_string()], |r| {
                Ok(Copy { bytes: r.get::<_, i64>(0)?.max(0) as u64, pieces: r.get(1)?, done: r.get(2)?, locked_until: r.get(3)? })
            })
            .optional()?)
    }

    /// The account's whole backups, newest first.
    pub fn copies(&self, account: Uuid, policy: Option<BackupPolicy>) -> Result<Vec<BackupRow>> {
        let now = now_ms();
        let mut st = self.conn.prepare("SELECT id, notebook_id, at, bytes, pieces, about, locked_until FROM backups WHERE account_id = ?1 AND at IS NOT NULL ORDER BY at DESC, rowid DESC")?;
        let mut v: Vec<BackupRow> = st
            .query_map([account.to_string()], |r| {
                Ok(BackupRow {
                    id: uuid_of(r.get(0)?)?,
                    notebook: uuid_of(r.get(1)?)?,
                    at_ms: r.get(2)?,
                    bytes: r.get::<_, i64>(3)?.max(0) as u64,
                    pieces: r.get(4)?,
                    about: r.get(5)?,
                    locked_until_ms: r.get(6)?,
                    next_out: false,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut seen = std::collections::HashMap::new();
        for b in &mut v {
            let n: &mut u32 = seen.entry(b.notebook).or_default();
            *n += 1;
            b.next_out = b.locked_until_ms <= now && policy.is_some_and(|p| *n >= p.keep);
        }
        Ok(v)
    }

    fn forget_copy(&mut self, id: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM backup_pieces WHERE backup_id = ?1", [id])?;
        tx.execute("DELETE FROM backups WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    /// Of a notebook's backups, those past the plan's number that nobody protects any more go. Their ids.
    fn rotate(&mut self, account: Uuid, notebook: Uuid, policy: BackupPolicy) -> Result<Vec<Uuid>> {
        let now = now_ms();
        let gone: Vec<Uuid> = self
            .copies(account, Some(policy))?
            .into_iter()
            .filter(|b| b.notebook == notebook)
            .skip(policy.keep as usize)
            .filter(|b| b.locked_until_ms <= now)
            .map(|b| b.id)
            .collect();
        for id in &gone {
            self.forget_copy(&id.to_string())?;
        }
        Ok(gone)
    }

    /// False: it is still protected.
    fn delete_copy(&mut self, c: &Copy, id: Uuid) -> Result<bool> {
        if c.done && c.locked_until > now_ms() {
            return Ok(false);
        }
        self.forget_copy(&id.to_string())?;
        Ok(true)
    }
}

/// Backups that never finished coming.
pub(crate) fn forget_unfinished(app: &App) -> Result<()> {
    let mut db = app.db.lock().unwrap_or_else(|e| e.into_inner());
    let old: Vec<(String, Uuid)> = {
        let mut st = db.conn.prepare("SELECT id, account_id FROM backups WHERE at IS NULL AND started_at < ?1")?;
        st.query_map([now_ms() - COMING_MS], |r| Ok((r.get(0)?, uuid_of(r.get(1)?)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for (id, account) in old {
        db.forget_copy(&id)?;
        app.blobs.delete_all(&folder(account, &id))?;
    }
    Ok(())
}

fn delete_folder(app: &App, account: Uuid, id: Uuid) {
    // One that cannot be deleted is only space: nothing names it any more.
    if let Err(e) = app.blobs.delete_all(&folder(account, &id.to_string())) {
        folio_log::error("cloud: deleting a backup's files failed", &[("error", folio_log::err(&e))]);
    }
}

fn gone() -> HttpErr {
    plain(StatusCode::NOT_FOUND, "no such backup")
}

pub async fn list(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = ready(&app, &headers).await?;
    let v = app
        .db(move |db| {
            let policy = db.plan_of(who.account)?.1.policy();
            Ok(Backups { policy, backups: db.copies(who.account, policy)? })
        })
        .await?;
    Ok(cbor(wire::encode(&v)))
}

pub async fn start(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: StartBackup = body(&b)?;
    let most = u64::from(req.pieces) * (PIECE + WRAP_OVERHEAD) as u64;
    if req.about.len() != ABOUT_LEN || !(1..=MAX_PIECES).contains(&req.pieces) || req.bytes == 0 || req.bytes > most {
        return Err(plain(StatusCode::BAD_REQUEST, "bad request"));
    }
    let default = app.cfg.quota_bytes;
    app.db(move |db| {
        let acc = who.account;
        if let Err(r) = crate::check_member(db, req.notebook, acc) {
            return Ok(Err(HttpErr::from(r)));
        }
        if db.plan_of(acc)?.1.policy().is_none() {
            return Ok(Err(plain(StatusCode::FORBIDDEN, "the plan has no backups")));
        }
        let (id, a) = (req.id.to_string(), acc.to_string());
        if db.conn.query_row("SELECT 1 FROM backups WHERE id = ?1", [&id], |_| Ok(())).optional()?.is_some() {
            return Ok(Err(plain(StatusCode::CONFLICT, "there is a backup with that id")));
        }
        if db.conn.query_row("SELECT COUNT(*) FROM backups WHERE account_id = ?1 AND at IS NULL", [&a], |r| r.get::<_, i64>(0))? >= MAX_COMING {
            return Ok(Err(plain(StatusCode::CONFLICT, "too many backups are coming already")));
        }
        let (quota, used) = (db.quota_of(acc, default)?, db.used_bytes(acc)?);
        if used.saturating_add(req.bytes) > quota - quota / LEAVE_FREE {
            return Ok(Err(Reject::QuotaExceeded { quota, used }.into()));
        }
        db.conn.execute(
            "INSERT INTO backups(id, account_id, notebook_id, device_id, started_at, bytes, pieces, about) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![id, a, req.notebook.to_string(), who.device.to_string(), now_ms(), req.bytes as i64, req.pieces, req.about],
        )?;
        Ok(Ok(()))
    })
    .await??;
    Ok(StatusCode::OK.into_response())
}

pub async fn put_piece(State(app): State<Arc<App>>, headers: HeaderMap, Path((id, n)): Path<(Uuid, u32)>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let app2 = app.clone();
    app.db(move |db| {
        let Some(c) = db.copy(who.account, id)? else { return Ok(Err(gone())) };
        if c.done {
            return Ok(Err(plain(StatusCode::CONFLICT, "that backup is whole already")));
        }
        let others: i64 = db.conn.query_row("SELECT COALESCE(SUM(bytes), 0) FROM backup_pieces WHERE backup_id = ?1 AND n <> ?2", params![id.to_string(), n], |r| r.get(0))?;
        if n >= c.pieces || b.is_empty() || b.len() > PIECE + WRAP_OVERHEAD || others as u64 + b.len() as u64 > c.bytes {
            return Ok(Err(plain(StatusCode::BAD_REQUEST, "that piece is not of this backup")));
        }
        app2.blobs.put(&format!("{}/{n}", folder(who.account, &id.to_string())), &b)?;
        db.conn.execute("INSERT OR REPLACE INTO backup_pieces(backup_id, n, bytes) VALUES (?1, ?2, ?3)", params![id.to_string(), n, b.len() as i64])?;
        Ok(Ok(()))
    })
    .await??;
    Ok(StatusCode::OK.into_response())
}

pub async fn get_piece(State(app): State<Arc<App>>, headers: HeaderMap, Path((id, n)): Path<(Uuid, u32)>) -> Res {
    let who = ready(&app, &headers).await?;
    let app2 = app.clone();
    let got = app
        .db(move |db| {
            Ok(match db.copy(who.account, id)? {
                Some(c) if c.done && n < c.pieces => app2.blobs.get(&format!("{}/{n}", folder(who.account, &id.to_string())))?,
                _ => None,
            })
        })
        .await?;
    got.map(octets).ok_or_else(gone)
}

pub async fn done(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let app2 = app.clone();
    let (bytes, out) = app
        .db(move |db| {
            let Some(c) = db.copy(who.account, id)? else { return Ok(Err(gone())) };
            if c.done {
                // Said twice: the first answer was lost.
                return Ok(Ok((0, 0)));
            }
            let (n, bytes): (i64, i64) = db.conn.query_row("SELECT COUNT(*), COALESCE(SUM(bytes), 0) FROM backup_pieces WHERE backup_id = ?1", [id.to_string()], |r| Ok((r.get(0)?, r.get(1)?)))?;
            if n != i64::from(c.pieces) || bytes as u64 != c.bytes {
                return Ok(Err(plain(StatusCode::CONFLICT, "pieces are missing")));
            }
            // The plan may have lost its backups while this one came: it is kept, protected as short as none.
            let policy = db.plan_of(who.account)?.1.policy();
            let now = now_ms();
            db.conn.execute(
                "UPDATE backups SET at = ?2, locked_until = ?3 WHERE id = ?1",
                params![id.to_string(), now, now + policy.map_or(0, |p| i64::from(p.lock_days) * DAY_MS)],
            )?;
            let nb = db.conn.query_row("SELECT notebook_id FROM backups WHERE id = ?1", [id.to_string()], |r| uuid_of(r.get(0)?))?;
            let out = match policy {
                Some(p) => db.rotate(who.account, nb, p)?,
                None => Vec::new(),
            };
            for old in &out {
                delete_folder(&app2, who.account, *old);
            }
            Ok(Ok((bytes, out.len())))
        })
        .await??;
    folio_log::info("cloud: a notebook's backup stored", &[("bytes", bytes.into()), ("old_deleted", out.into())]);
    Ok(StatusCode::OK.into_response())
}

pub async fn delete(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let app2 = app.clone();
    app.db(move |db| {
        let Some(c) = db.copy(who.account, id)? else { return Ok(Err(gone())) };
        if !db.delete_copy(&c, id)? {
            return Ok(Err(plain(StatusCode::CONFLICT, "it is still protected")));
        }
        delete_folder(&app2, who.account, id);
        Ok(Ok(()))
    })
    .await??;
    Ok(StatusCode::OK.into_response())
}
