//! Pages' versions (C4): sealed, listed by when they were taken, kept for as many days as the plan of the
//! notebook's owner says. The server does not know of which page each one is.
//!
//! Every change of the list (one more, one less) gets the notebook's next number, so a device asks for what
//! changed after the last one it saw. A version that goes leaves its row, without its card, for [`FORGET_MS`].

use std::sync::Arc;

use anyhow::Result;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse as _;
use folio_cloud_proto::api::{DropVersions, MAX_VERSIONS, PutVersion, VersionRow, Versions};
use folio_cloud_proto::wire::{self, Reject};
use folio_cloud_proto::{Kind, Uuid};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;

use crate::App;
use crate::account::{body, ready};
use crate::admin::db::DAY_MS;
use crate::db::{Db, now_ms, uuid_of};
use crate::http::{Res, cbor, octets, plain};

const FORGET_MS: i64 = 90 * DAY_MS;

pub(crate) fn key(notebook: Uuid, version: &str) -> String {
    format!("hist/{notebook}/{version}")
}

/// Which versions of a notebook go.
#[derive(Clone, Copy)]
pub(crate) enum Which<'a> {
    All,
    /// Sealed with the keys of an earlier epoch.
    BeforeEpoch(u32),
    /// Taken before this moment.
    BeforeMs(i64),
    These(&'a [Uuid]),
}

impl Db {
    /// How many days the notebook's owner keeps versions.
    fn version_days(&self, notebook: Uuid) -> Result<u32> {
        Ok(match self.owner_of(notebook)? {
            Some(o) => self.plan_for(o)?.history_days.max(self.history_until_lately(o)?),
            None => 0,
        })
    }

    fn put_version(&mut self, notebook: Uuid, id: Uuid, device: Uuid, epoch: u32, at: i64, bytes: u64, about: &[u8]) -> Result<()> {
        let nb = notebook.to_string();
        let tx = self.conn.transaction()?;
        let n: i64 = tx.query_row("UPDATE notebooks SET versions_n = versions_n + 1, bytes = bytes + ?2 WHERE id = ?1 RETURNING versions_n", params![nb, bytes as i64], |r| r.get(0))?;
        tx.execute(
            "INSERT OR REPLACE INTO versions(notebook_id, id, n, device_id, epoch, at, bytes, about) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![nb, id.to_string(), n, device.to_string(), epoch, at, bytes as i64, about],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Is it kept?
    fn has_version(&self, notebook: Uuid, id: Uuid) -> Result<bool> {
        Ok(self.conn.query_row("SELECT about IS NOT NULL FROM versions WHERE notebook_id = ?1 AND id = ?2", [notebook.to_string(), id.to_string()], |r| r.get(0)).optional()?.unwrap_or(false))
    }

    fn versions_after(&self, notebook: Uuid, after: u64) -> Result<(Vec<VersionRow>, bool)> {
        let mut st = self.conn.prepare_cached("SELECT n, id, at, epoch, about FROM versions WHERE notebook_id = ?1 AND n > ?2 AND (?2 > 0 OR about IS NOT NULL) ORDER BY n LIMIT ?3")?;
        let mut v: Vec<VersionRow> = st
            .query_map(params![notebook.to_string(), after.min(i64::MAX as u64) as i64, MAX_VERSIONS as i64 + 1], |r| {
                Ok(VersionRow { n: r.get::<_, i64>(0)? as u64, id: uuid_of(r.get(1)?)?, at_ms: r.get(2)?, epoch: r.get(3)?, about: r.get::<_, Option<Vec<u8>>>(4)?.map(Into::into) })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let more = v.len() > MAX_VERSIONS;
        v.truncate(MAX_VERSIONS);
        Ok((v, more))
    }

    /// Forget versions of a notebook. Returns their files and sizes: the files are the caller's to delete.
    pub(crate) fn drop_versions(&mut self, notebook: Uuid, which: Which) -> Result<Vec<(String, u64)>> {
        let nb = notebook.to_string();
        let tx = self.conn.transaction()?;
        let mut ids: Vec<(String, i64)> = Vec::new();
        {
            let mut add = |cond: &str, arg: &dyn rusqlite::ToSql| -> Result<()> {
                let mut st = tx.prepare_cached(&format!("SELECT id, bytes FROM versions WHERE notebook_id = ?1 AND about IS NOT NULL AND {cond} ORDER BY n"))?;
                ids.extend(st.query_map(params![nb, arg], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?);
                Ok(())
            };
            match which {
                Which::All => add("?2 = ?2", &0)?,
                Which::BeforeEpoch(e) => add("epoch < ?2", &e)?,
                Which::BeforeMs(at) => add("at < ?2", &at)?,
                Which::These(l) => {
                    for id in l {
                        add("id = ?2", &id.to_string())?;
                    }
                }
            }
        }
        let mut n: i64 = tx.query_row("SELECT versions_n FROM notebooks WHERE id = ?1", [&nb], |r| r.get(0))?;
        for (id, _) in &ids {
            n += 1;
            tx.prepare_cached("UPDATE versions SET n = ?3, about = NULL, bytes = 0, gone_at = ?4 WHERE notebook_id = ?1 AND id = ?2")?.execute(params![nb, id, n, now_ms()])?;
        }
        tx.execute("UPDATE notebooks SET versions_n = ?2, bytes = MAX(0, bytes - ?3) WHERE id = ?1", params![nb, n, ids.iter().map(|i| i.1).sum::<i64>()])?;
        tx.commit()?;
        Ok(ids.into_iter().map(|(id, b)| (key(notebook, &id), b.max(0) as u64)).collect())
    }

    /// The versions older than each owner's plan keeps.
    fn expire_versions(&mut self) -> Result<Vec<(String, u64)>> {
        let nbs: Vec<(Uuid, i64)> = {
            let mut st = self.conn.prepare("SELECT notebook_id, MIN(at) FROM versions WHERE about IS NOT NULL GROUP BY notebook_id")?;
            st.query_map([], |r| Ok((uuid_of(r.get(0)?)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let mut gone = Vec::new();
        for (nb, oldest) in nbs {
            let cut = now_ms() - i64::from(self.version_days(nb)?) * DAY_MS;
            if oldest < cut {
                gone.extend(self.drop_versions(nb, Which::BeforeMs(cut))?);
            }
        }
        self.conn.execute("DELETE FROM versions WHERE gone_at < ?1", [now_ms() - FORGET_MS])?;
        Ok(gone)
    }
}

/// What runs every few minutes.
pub(crate) fn expire(app: &App) -> Result<()> {
    let mut db = app.db.lock().unwrap_or_else(|e| e.into_inner());
    let gone = db.expire_versions()?;
    crate::delete_keys(&*app.blobs, gone.iter().map(|g| g.0.as_str()));
    if !gone.is_empty() {
        folio_log::info("cloud: old versions deleted", &[("count", gone.len().into()), ("bytes", gone.iter().map(|g| g.1).sum::<u64>().into())]);
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct After {
    after: Option<u64>,
}

pub async fn list(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, Query(q): Query<After>) -> Res {
    let who = ready(&app, &headers).await?;
    let v = app
        .db(move |db| {
            if let Err(r) = crate::check_member(db, id, who.account) {
                return Ok(Err(r));
            }
            let (rows, more) = db.versions_after(id, q.after.unwrap_or(0))?;
            let last: i64 = db.conn.query_row("SELECT versions_n FROM notebooks WHERE id = ?1", [id.to_string()], |r| r.get(0))?;
            Ok(Ok(Versions { days: db.version_days(id)?, rows, more, last: last as u64 }))
        })
        .await??;
    Ok(cbor(wire::encode(&v)))
}

pub async fn put(State(app): State<Arc<App>>, headers: HeaderMap, Path((id, version)): Path<(Uuid, Uuid)>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: PutVersion = body(&b)?;
    if !folio_cloud_proto::versions::valid_len(req.about.len()) {
        return Err(plain(StatusCode::BAD_REQUEST, "invalid card"));
    }
    let app2 = app.clone();
    app.db(move |db| {
        let device = who.device;
        let (h, _) = match crate::check_sealed(db, &who, id, Kind::Version, Some(version.as_bytes()), &req.sealed, app2.cfg.max_blob_bytes) {
            Ok(v) => v,
            Err(r) => return Ok(Err(r)),
        };
        let at = i64::try_from(h.counter).unwrap_or(i64::MAX).min(now_ms());
        if db.has_version(id, version)? || at < now_ms() - i64::from(db.version_days(id)?) * DAY_MS {
            return Ok(Ok(()));
        }
        let len = req.sealed.len() as u64;
        if let Err(r) = crate::check_space(db, &app2.cfg, id, len, false) {
            return Ok(Err(r));
        }
        app2.blobs.put(&key(id, &version.to_string()), &req.sealed)?;
        db.put_version(id, version, device, h.epoch, at, len, &req.about)?;
        Ok(Ok(()))
    })
    .await??;
    Ok(StatusCode::OK.into_response())
}

pub async fn get(State(app): State<Arc<App>>, headers: HeaderMap, Path((id, version)): Path<(Uuid, Uuid)>) -> Res {
    let who = ready(&app, &headers).await?;
    let app2 = app.clone();
    let got = app
        .db(move |db| {
            if let Err(r) = crate::check_member(db, id, who.account) {
                return Ok(Err(r));
            }
            Ok(Ok(if db.has_version(id, version)? { app2.blobs.get(&key(id, &version.to_string()))? } else { None }))
        })
        .await??;
    got.map(octets).ok_or_else(|| plain(StatusCode::NOT_FOUND, "no such version"))
}

/// A device tidies up what it sent: the versions its own history no longer has.
pub async fn drop_some(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let mut req: DropVersions = body(&b)?;
    if req.ids.len() > MAX_VERSIONS {
        return Err(plain(StatusCode::BAD_REQUEST, "too many"));
    }
    let app2 = app.clone();
    app.db(move |db| {
        match crate::check_member(db, id, who.account) {
            Ok(r) if r.may_write() => {}
            Ok(_) => return Ok(Err(Reject::ReadOnly)),
            Err(r) => return Ok(Err(r)),
        }
        let mine: std::collections::HashSet<Uuid> = {
            let mut st = db.conn.prepare("SELECT id FROM versions WHERE notebook_id = ?1 AND device_id = ?2")?;
            st.query_map([id.to_string(), who.device.to_string()], |r| uuid_of(r.get(0)?))?.collect::<rusqlite::Result<_>>()?
        };
        req.ids.retain(|v| mine.contains(v));
        let gone = db.drop_versions(id, Which::These(&req.ids))?;
        crate::delete_keys(&*app2.blobs, gone.iter().map(|g| g.0.as_str()));
        Ok(Ok(()))
    })
    .await??;
    Ok(StatusCode::OK.into_response())
}
