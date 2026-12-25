//! What takes an account's space, and deleting some of it without deleting the notebook (C4).

use std::sync::Arc;

use anyhow::Result;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::{CLEAN_CTX, Clean, CleanWhat, Cleaned, NotebookSpace, Signed, SpaceReport};
use folio_cloud_proto::wire::{self, Reject};
use rusqlite::params;

use crate::App;
use crate::account::{body, ready};
use crate::db::{Db, now_ms, uuid_of};
use crate::http::{HttpErr, Res, cbor, plain};

/// A signed request is good for this long (clocks differ).
const FRESH_MS: i64 = 15 * 60 * 1000;

impl Db {
    pub fn space_report(&self, account: Uuid, default_quota: u64) -> Result<SpaceReport> {
        let id = account.to_string();
        let mut st = self.conn.prepare(
            "SELECT n.id, n.bytes,
               (SELECT COALESCE(SUM(bytes), 0) FROM blobs b WHERE b.notebook_id = n.id AND b.kind IS NULL),
               (SELECT COALESCE(SUM(bytes), 0) FROM blobs b WHERE b.notebook_id = n.id AND b.kind IS NULL AND unused_since IS NOT NULL),
               (SELECT COALESCE(SUM(bytes), 0) FROM blobs b WHERE b.notebook_id = n.id AND b.kind = 'audio'),
               (SELECT COALESCE(SUM(bytes), 0) FROM versions v WHERE v.notebook_id = n.id)
             FROM notebooks n WHERE n.owner_id = ?1 AND n.deleted_at IS NULL ORDER BY n.bytes DESC, n.id",
        )?;
        let mut v: Vec<NotebookSpace> = st
            .query_map([&id], |r| {
                let n = |i: usize| r.get::<_, i64>(i).map(|v| v.max(0) as u64);
                let (all, files, audio, history) = (n(1)?, n(2)?, n(4)?, n(5)?);
                Ok(NotebookSpace { id: uuid_of(r.get(0)?)?, pages: all.saturating_sub(files + audio + history), files, unused: n(3)?, audio, history, backups: 0 })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut st = self.conn.prepare("SELECT notebook_id, SUM(bytes) FROM backups WHERE account_id = ?1 GROUP BY notebook_id ORDER BY 2 DESC")?;
        for r in st.query_map([&id], |r| Ok((uuid_of(r.get(0)?)?, r.get::<_, i64>(1)?.max(0) as u64)))? {
            let (nb, bytes) = r?;
            match v.iter_mut().find(|n| n.id == nb) {
                Some(n) => n.backups = bytes,
                None => v.push(NotebookSpace { id: nb, backups: bytes, ..Default::default() }),
            }
        }
        Ok(SpaceReport { quota_bytes: self.quota_of(account, default_quota)?, used_bytes: self.used_bytes(account)?, notebooks: v, published: self.published_bytes(account)? })
    }

    /// Forget a notebook's attachments, those no page uses or the recordings. Their files are the caller's to delete.
    fn clean_blobs(&mut self, notebook: Uuid, audio: bool) -> Result<Vec<(String, u64)>> {
        let nb = notebook.to_string();
        let tx = self.conn.transaction()?;
        let which = if audio { "kind = 'audio'" } else { "kind IS NULL AND unused_since IS NOT NULL" };
        let gone: Vec<(String, u64)> = tx
            .prepare(&format!("DELETE FROM blobs WHERE notebook_id = ?1 AND {which} RETURNING blob_id, bytes"))?
            .query_map([&nb], |r| Ok((r.get(0)?, r.get::<_, i64>(1)?.max(0) as u64)))?
            .collect::<rusqlite::Result<_>>()?;
        tx.execute("UPDATE notebooks SET bytes = MAX(0, bytes - ?2) WHERE id = ?1", params![nb, gone.iter().map(|g| g.1).sum::<u64>() as i64])?;
        tx.commit()?;
        Ok(gone)
    }
}

pub async fn report(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = ready(&app, &headers).await?;
    let quota = app.cfg.quota_bytes;
    Ok(cbor(wire::encode(&app.db(move |db| db.space_report(who.account, quota)).await?)))
}

pub async fn clean(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: Signed = body(&b)?;
    folio_cloud_proto::crypto::verify(&who.device_key, CLEAN_CTX, &req.body, &req.sig).map_err(|_| HttpErr::from(Reject::BadSignature))?;
    let c: Clean = wire::decode(&req.body).map_err(|_| plain(StatusCode::BAD_REQUEST, "bad request"))?;
    if c.notebook != id || (now_ms() - c.at_ms).abs() > FRESH_MS {
        return Err(plain(StatusCode::BAD_REQUEST, "bad request, or the device's clock is wrong"));
    }
    let app2 = app.clone();
    let bytes = app
        .db(move |db| {
            if db.leads(id, who.account)?.is_none() {
                return Ok(Err(plain(StatusCode::FORBIDDEN, "only the owner deletes what a notebook takes")));
            }
            let gone: Vec<(String, u64)> = match c.what {
                CleanWhat::Unused | CleanWhat::Audio => db.clean_blobs(id, c.what == CleanWhat::Audio)?.into_iter().map(|(b, n)| (format!("blob/{id}/{b}"), n)).collect(),
                CleanWhat::History => db.drop_versions(id, crate::versions::Which::All)?,
            };
            crate::delete_keys(&*app2.blobs, gone.iter().map(|g| g.0.as_str()));
            Ok(Ok(gone.iter().map(|g| g.1).sum::<u64>()))
        })
        .await??;
    folio_log::info("cloud: space made", &[("notebook", folio_log::text(id.to_string())), ("what", folio_log::text(format!("{:?}", c.what))), ("bytes", bytes.into())]);
    Ok(cbor(wire::encode(&Cleaned { bytes })))
}
