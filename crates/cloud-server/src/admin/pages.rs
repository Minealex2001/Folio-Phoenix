//! Published pages in the panel (C8): what people complained of, and taking a page down. The panel never says who
//! published one, and of a private one it knows nothing but its address: it can only stop its link.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::response::IntoResponse;
use folio_cloud_proto::Uuid;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

use super::db::AdminWho;
use super::{Admin, AdminErr, Res, done};
use crate::db::{Db, now_ms, uuid_of};
use crate::mail::Mail;

/// Of each page: the newest.
const TEXTS: i64 = 20;

impl Db {
    /// Is there a page somebody complained of, still in sight?
    pub(crate) fn pages_to_look_at(&self) -> anyhow::Result<bool> {
        Ok(self.conn.query_row("SELECT EXISTS(SELECT 1 FROM page_reports r JOIN pages p ON p.id = r.page_id WHERE p.withdrawn_at IS NULL)", [], |r| r.get(0))?)
    }

    fn reported(&self) -> anyhow::Result<Vec<Value>> {
        let mut st = self.conn.prepare(
            "SELECT p.id, p.slug, p.open, p.bytes, p.withdrawn_at, COUNT(r.id) FROM pages p LEFT JOIN page_reports r ON r.page_id = p.id
             GROUP BY p.id HAVING COUNT(r.id) > 0 OR p.withdrawn_at IS NOT NULL ORDER BY p.withdrawn_at IS NOT NULL, MAX(r.at) DESC, p.withdrawn_at DESC",
        )?;
        let mut texts = self.conn.prepare("SELECT at, text, link FROM page_reports WHERE page_id = ?1 ORDER BY at DESC, id DESC LIMIT ?2")?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?, r.get::<_, i64>(3)?, r.get::<_, Option<i64>>(4)?, r.get::<_, i64>(5)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(id, slug, open, bytes, withdrawn, n)| {
                let said = texts.query_map(params![id, TEXTS], |r| Ok(json!({ "at": r.get::<_, i64>(0)?, "text": r.get::<_, String>(1)?, "link": r.get::<_, Option<String>>(2)? })))?.collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(json!({ "id": id, "slug": slug, "open": open, "bytes": bytes, "withdrawn": withdrawn, "reports": n, "texts": said }))
            })
            .collect()
    }

    /// What its publisher has to be told: whose it is, and its address if it is not a private one.
    fn withdraw(&self, id: Uuid) -> anyhow::Result<Option<(Uuid, String, bool)>> {
        let row = self
            .conn
            .query_row("UPDATE pages SET withdrawn_at = ?2 WHERE id = ?1 AND withdrawn_at IS NULL RETURNING account_id, slug, open", params![id.to_string(), now_ms()], |r| Ok((uuid_of(r.get(0)?)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        Ok(row)
    }

    fn slug_of_page(&self, id: Uuid) -> anyhow::Result<Option<String>> {
        Ok(self.conn.query_row("SELECT slug FROM pages WHERE id = ?1", [id.to_string()], |r| r.get(0)).optional()?)
    }
}

pub async fn list(State(a): State<Arc<Admin>>) -> Res {
    let (base, name) = (a.app.pages_base(), a.app.settings().pages.clone());
    let v = a
        .app
        .db(move |db| {
            let n = |open: bool| db.conn.query_row("SELECT COUNT(*) FROM pages WHERE open = ?1 AND withdrawn_at IS NULL", [open], |r| r.get::<_, i64>(0));
            Ok(json!({ "open": n(true)?, "sealed": n(false)?, "base": base, "name": name, "pages": db.reported()? }))
        })
        .await?;
    Ok(Json(v).into_response())
}

pub async fn withdraw(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<Uuid>) -> Res {
    let (account, slug, open) = a
        .app
        .db(move |db| {
            let gone = db.withdraw(id)?;
            if let Some((_, slug, _)) = &gone {
                db.log_admin(&who.email, "page", "page_withdraw", json!({ "slug": slug }))?;
            }
            Ok(gone)
        })
        .await?
        .ok_or_else(AdminErr::gone)?;
    crate::own::tell(&a.app, account, Mail::PageWithdrawn { slug: open.then_some(slug) });
    Ok(done().into_response())
}

/// In sight again, and what was said of it is forgotten.
pub async fn restore(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<Uuid>) -> Res {
    settle(&a, who, id, "page_restore").await
}

/// There is nothing wrong with it.
pub async fn dismiss(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<Uuid>) -> Res {
    settle(&a, who, id, "page_dismiss").await
}

async fn settle(a: &Admin, who: AdminWho, id: Uuid, what: &'static str) -> Res {
    let there = a
        .app
        .db(move |db| {
            let Some(slug) = db.slug_of_page(id)? else { return Ok(false) };
            if what == "page_restore" {
                db.conn.execute("UPDATE pages SET withdrawn_at = NULL WHERE id = ?1", [id.to_string()])?;
            }
            db.conn.execute("DELETE FROM page_reports WHERE page_id = ?1", [id.to_string()])?;
            db.log_admin(&who.email, "page", what, json!({ "slug": slug }))?;
            Ok(true)
        })
        .await?;
    if there { Ok(done().into_response()) } else { Err(AdminErr::gone()) }
}
