//! Published pages (C8; what they are made of: `folio_cloud_proto::page`). Two halves:
//!
//! - The app's: a page comes as a draft, file by file, and [`done`] puts it in the place of what there was, all at
//!   once. One that anybody may read is looked at first: only the HTML Folio writes is taken.
//! - Everybody's, under `/p/`, with no session: the page itself, its files, the page to make a copy and the one to
//!   tell of a problem. A private page is served as it came, sealed, with a few lines of script that open it in the
//!   browser with the key after the `#`, which never comes here.
//!
//! What people wrote is shown in a sandbox, with no script of theirs and nothing from elsewhere, so that at this address
//! (which may be Folio's own) it can touch nothing. A name of its own for the pages is in the settings: at
//! that name nothing else answers ([`own_name`]).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use axum::body::Bytes;
use axum::extract::{ConnectInfo, Extension, Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::middleware::Next;
use axum::response::{IntoResponse as _, Response};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::{PageFile, PageRow, PageStart, Pages, PutPage, kept_for_sync};
use folio_cloud_proto::page::{ABOUT_LEN, HTML, MAX_FILE, MAX_FILES, MAX_TEXT, Manifest, SEAL_OVERHEAD, To, is_slug, render};
use folio_cloud_proto::wire::{self, Reject, Role};
use rusqlite::{OptionalExtension, params};
use sha2::{Digest as _, Sha256};

use crate::App;
use crate::account::{body, ready, under_limit};
use crate::admin::db::DAY_MS;
use crate::db::{Db, now_ms, uuid_of};
use crate::desktop::{Lang, accept_lang, asset};
use crate::http::{HttpErr, Res, cbor, plain};

/// Schema 14. `rev`: the folder of its files. `files`: JSON, a [`Kept`] of each. `page_editors`: the notebooks whose
/// editors may publish, and not only who leads them.
pub(crate) const SCHEMA_14: &str = "
CREATE TABLE pages (
  id TEXT PRIMARY KEY, account_id TEXT NOT NULL, notebook_id TEXT NOT NULL, slug TEXT NOT NULL UNIQUE, open INTEGER NOT NULL, find INTEGER NOT NULL,
  at INTEGER NOT NULL, bytes INTEGER NOT NULL, files TEXT NOT NULL, rev TEXT NOT NULL, about BLOB NOT NULL, withdrawn_at INTEGER
);
CREATE INDEX pages_account ON pages(account_id);
CREATE INDEX pages_notebook ON pages(notebook_id);
CREATE TABLE page_drafts (
  id TEXT PRIMARY KEY, account_id TEXT NOT NULL, notebook_id TEXT NOT NULL, slug TEXT NOT NULL, open INTEGER NOT NULL, find INTEGER NOT NULL,
  about BLOB NOT NULL, files TEXT NOT NULL, rev TEXT NOT NULL, started_at INTEGER NOT NULL
);
CREATE TABLE page_reports (id INTEGER PRIMARY KEY, page_id TEXT NOT NULL, at INTEGER NOT NULL, text TEXT NOT NULL, link TEXT);
CREATE TABLE page_editors (notebook_id TEXT PRIMARY KEY);
CREATE INDEX page_reports_page ON page_reports(page_id);
UPDATE plans SET published = json_set(published, '$.publish', json('true')) WHERE published IS NOT NULL;
UPDATE plans SET draft = json_set(draft, '$.publish', json('true')) WHERE draft IS NOT NULL;
";

/// A draft that did not finish coming keeps its place this long.
const COMING_MS: i64 = DAY_MS;
const MAX_COMING: i64 = 4;
/// Of an account.
const MAX_PAGES: i64 = 1000;
const REPORTS_PER_IP_HOUR: u32 = 10;
const REPORTS_PER_PAGE: i64 = 50;

/// Addresses that would look like something of Folio's.
const RESERVED: &[&str] = &["admin", "api", "app", "folio", "folio-cloud", "help", "ayuda", "login", "account", "cuenta", "legal", "privacy", "privacidad", "terms", "terminos", "support", "soporte", "status", "security", "seguridad", "robots", "sitemap"];

pub(crate) fn folder_of(account: Uuid) -> String {
    format!("page/{account}")
}

fn folder(account: Uuid, id: Uuid, rev: &str) -> String {
    format!("page/{account}/{id}/{rev}")
}

struct Row {
    id: Uuid,
    account: Uuid,
    open: bool,
    find: bool,
    files: u32,
    rev: String,
    withdrawn: bool,
}

/// The size of a file and its SHA-256, in hexadecimal.
type Kept = (u64, String);

struct Draft {
    account: Uuid,
    notebook: Uuid,
    open: bool,
    files: Vec<Kept>,
    rev: String,
}

impl Db {
    fn page(&self, by: &str, what: &str) -> Result<Option<Row>> {
        Ok(self
            .conn
            .query_row(&format!("SELECT id, account_id, open, find, json_array_length(files), rev, withdrawn_at IS NOT NULL FROM pages WHERE {by} = ?1"), [what], |r| {
                Ok(Row { id: uuid_of(r.get(0)?)?, account: uuid_of(r.get(1)?)?, open: r.get(2)?, find: r.get(3)?, files: r.get(4)?, rev: r.get(5)?, withdrawn: r.get(6)? })
            })
            .optional()?)
    }

    fn page_draft(&self, account: Uuid, id: Uuid) -> Result<Option<Draft>> {
        let d = self
            .conn
            .query_row("SELECT account_id, notebook_id, open, files, rev FROM page_drafts WHERE id = ?1 AND account_id = ?2", [id.to_string(), account.to_string()], |r| {
                Ok((uuid_of(r.get(0)?)?, uuid_of(r.get(1)?)?, r.get(2)?, r.get::<_, String>(3)?, r.get(4)?))
            })
            .optional()?;
        d.map(|(account, notebook, open, files, rev)| Ok(Draft { account, notebook, open, files: serde_json::from_str(&files)?, rev })).transpose()
    }

    /// The account's, and those others published from the notebooks it leads.
    pub(crate) fn pages_of(&self, account: Uuid) -> Result<Vec<PageRow>> {
        let me = account.to_string();
        let mut st = self.conn.prepare(
            "SELECT p.id, p.notebook_id, p.slug, p.open, p.find, p.at, p.bytes, p.about, p.withdrawn_at IS NOT NULL, a.email, p.account_id
             FROM pages p JOIN accounts a ON a.id = p.account_id
             WHERE p.account_id = ?1 OR p.notebook_id IN (SELECT notebook_id FROM members WHERE account_id = ?1) ORDER BY p.at DESC, p.id",
        )?;
        let rows: Vec<PageRow> = st
            .query_map([&me], |r| {
                let mine = r.get::<_, String>(10)? == me;
                Ok(PageRow {
                    id: uuid_of(r.get(0)?)?,
                    notebook: uuid_of(r.get(1)?)?,
                    slug: r.get(2)?,
                    open: r.get(3)?,
                    find: r.get(4)?,
                    at_ms: r.get(5)?,
                    bytes: r.get::<_, i64>(6)?.max(0) as u64,
                    about: if mine { r.get(7)? } else { Vec::new() },
                    withdrawn: r.get(8)?,
                    by: if mine { None } else { r.get(9)? },
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            if r.by.is_none() || self.leads(r.notebook, account)?.is_some() {
                out.push(r);
            }
        }
        Ok(out)
    }

    fn editors_publish(&self, notebook: Uuid) -> Result<bool> {
        Ok(self.conn.query_row("SELECT EXISTS (SELECT 1 FROM page_editors WHERE notebook_id = ?1)", [notebook.to_string()], |r| r.get(0))?)
    }

    pub(crate) fn published_bytes(&self, account: Uuid) -> Result<u64> {
        let n: i64 = self.conn.query_row("SELECT COALESCE(SUM(bytes), 0) FROM pages WHERE account_id = ?1", [account.to_string()], |r| r.get(0))?;
        Ok(n.max(0) as u64)
    }

    fn drop_page(&mut self, id: Uuid) -> Result<()> {
        let (tx, id) = (self.conn.transaction()?, id.to_string());
        for sql in ["DELETE FROM pages WHERE id = ?1", "DELETE FROM page_drafts WHERE id = ?1", "DELETE FROM page_reports WHERE page_id = ?1"] {
            tx.execute(sql, [&id])?;
        }
        tx.commit()?;
        Ok(())
    }
}

/// Everything of an account that goes for good.
pub(crate) fn purge(tx: &rusqlite::Transaction, account: &str) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM page_reports WHERE page_id IN (SELECT id FROM pages WHERE account_id = ?1)", [account])?;
    tx.execute("DELETE FROM pages WHERE account_id = ?1", [account])?;
    tx.execute("DELETE FROM page_drafts WHERE account_id = ?1", [account])?;
    Ok(())
}

pub(crate) fn forget_unfinished(app: &App) -> Result<()> {
    let db = app.db.lock().unwrap_or_else(|e| e.into_inner());
    let old: Vec<(Uuid, Uuid, String)> = {
        let mut st = db.conn.prepare("SELECT account_id, id, rev FROM page_drafts WHERE started_at < ?1")?;
        st.query_map([now_ms() - COMING_MS], |r| Ok((uuid_of(r.get(0)?)?, uuid_of(r.get(1)?)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for (account, id, rev) in old {
        db.conn.execute("DELETE FROM page_drafts WHERE id = ?1", [id.to_string()])?;
        app.blobs.delete_all(&folder(account, id, &rev))?;
    }
    Ok(())
}

fn delete_files(app: &App, prefix: &str) {
    // What cannot be deleted is only space: nothing names it any more.
    if let Err(e) = app.blobs.delete_all(prefix) {
        folio_log::error("cloud: deleting a published page's files failed", &[("error", folio_log::err(&e))]);
    }
}

impl App {
    /// Where the pages are, with its slash. `None`: at this server's own address, wherever that is.
    pub(crate) fn pages_base(&self) -> Option<String> {
        if let Some(n) = self.pages_name() {
            return Some(format!("https://{n}/"));
        }
        self.cfg.public_url.as_ref().map(|u| format!("{}/p/", u.trim_end_matches('/')))
    }

    /// The name only the pages have.
    pub(crate) fn pages_name(&self) -> Option<String> {
        Some(self.settings().pages.clone()).filter(|n| !n.is_empty()).or_else(|| self.cfg.pages_domain.clone())
    }
}

// ------------------------------------------------------------------ the app's half

fn gone() -> HttpErr {
    plain(StatusCode::NOT_FOUND, "no such page")
}

pub async fn list(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = ready(&app, &headers).await?;
    let base = app.pages_base();
    let v = app.db(move |db| Ok(Pages { allowed: db.plan_of(who.account)?.1.publish, base, pages: db.pages_of(who.account)?, editors: editors(db, who.account)? })).await?;
    Ok(cbor(wire::encode(&v)))
}

/// Of the notebooks of the account, those whose editors may publish.
fn editors(db: &Db, account: Uuid) -> Result<Vec<Uuid>> {
    let mut st = db.conn.prepare("SELECT e.notebook_id FROM page_editors e JOIN members m ON m.notebook_id = e.notebook_id WHERE m.account_id = ?1 ORDER BY 1")?;
    let v = st.query_map([account.to_string()], |r| uuid_of(r.get(0)?))?.collect::<rusqlite::Result<_>>()?;
    Ok(v)
}

/// Whether the editors of a notebook may publish: for who leads it to say. What they published stays until somebody
/// takes it out.
pub async fn put_editors(State(app): State<Arc<App>>, headers: HeaderMap, Path(notebook): Path<Uuid>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let on: bool = body(&b)?;
    app.db(move |db| {
        if db.leads(notebook, who.account)?.is_none() {
            return Ok(Err(Reject::NotMember.into()));
        }
        let sql = if on { "INSERT OR IGNORE INTO page_editors(notebook_id) VALUES (?1)" } else { "DELETE FROM page_editors WHERE notebook_id = ?1" };
        db.conn.execute(sql, [notebook.to_string()])?;
        Ok(Ok::<_, HttpErr>(()))
    })
    .await??;
    Ok(StatusCode::OK.into_response())
}

pub async fn start(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: PutPage = body(&b)?;
    let over = if req.open { 0 } else { SEAL_OVERHEAD as u64 };
    let fits = req.files.iter().enumerate().all(|(i, f)| f.sum.len() == 32 && (1..=if i == 0 { MAX_TEXT } else { MAX_FILE } as u64).contains(&f.bytes.saturating_sub(over)));
    if !is_slug(&req.slug) || req.about.len() != ABOUT_LEN || !(2..=MAX_FILES).contains(&req.files.len()) || !fits || (req.find && !req.open) {
        return Err(plain(StatusCode::BAD_REQUEST, "bad request"));
    }
    if req.open && RESERVED.contains(&req.slug.as_str()) {
        return Err(taken());
    }
    let (default, page) = (app.cfg.quota_bytes, req.id);
    let app2 = app.clone();
    let (d, had) = app.db(move |db| {
        let acc = who.account;
        match crate::check_member(db, req.notebook, acc) {
            Err(r) => return Ok(Err(HttpErr::from(r))),
            Ok(Role::Reader) => return Ok(Err(Reject::ReadOnly.into())),
            Ok(_) if db.leads(req.notebook, acc)?.is_none() && !db.editors_publish(req.notebook)? => return Ok(Err(plain(StatusCode::FORBIDDEN, "only who leads the notebook publishes"))),
            Ok(_) => {}
        }
        if !db.plan_of(acc)?.1.publish {
            return Ok(Err(plain(StatusCode::FORBIDDEN, "the plan does not publish pages")));
        }
        let (id, a) = (req.id.to_string(), acc.to_string());
        let there = db.page("id", &id)?;
        if there.as_ref().is_some_and(|p| p.account != acc) {
            return Ok(Err(plain(StatusCode::CONFLICT, "there is a page with that id")));
        }
        if there.as_ref().is_some_and(|p| p.withdrawn) {
            return Ok(Err(plain(StatusCode::GONE, "the administrator took the page out")));
        }
        if db.page("slug", &req.slug)?.is_some_and(|p| p.id != req.id) {
            return Ok(Err(taken()));
        }
        let count = |sql: &str| db.conn.query_row(sql, [&a, &id], |r| r.get::<_, i64>(0));
        if there.is_none() && count("SELECT COUNT(*) FROM pages WHERE account_id = ?1 AND id <> ?2")? >= MAX_PAGES
            || count("SELECT COUNT(*) FROM page_drafts WHERE account_id = ?1 AND id <> ?2")? >= MAX_COMING
        {
            return Ok(Err(plain(StatusCode::CONFLICT, "too many pages")));
        }
        let bytes = req.files.iter().fold(0u64, |n, f| n.saturating_add(f.bytes));
        let before: i64 = db.conn.query_row("SELECT COALESCE(SUM(bytes), 0) FROM pages WHERE id = ?1", [&id], |r| r.get(0))?;
        let (quota, used) = (db.quota_of(acc, default)?, db.used_bytes(acc)?);
        if used.saturating_sub(before.max(0) as u64).saturating_add(bytes) > quota - kept_for_sync(quota) {
            return Ok(Err(Reject::QuotaExceeded { quota, used }.into()));
        }
        let old: Option<(String, String)> = db.conn.query_row("SELECT account_id, rev FROM page_drafts WHERE id = ?1", [&id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        if let Some((of, rev)) = old {
            if of != a {
                return Ok(Err(plain(StatusCode::CONFLICT, "there is a page with that id")));
            }
            delete_files(&app2, &folder(acc, req.id, &rev));
        }
        let files: Vec<Kept> = req.files.iter().map(|PageFile { bytes, sum }| (*bytes, hex(sum))).collect();
        let rev = Uuid::new_v4().simple().to_string();
        db.conn.execute(
            "INSERT OR REPLACE INTO page_drafts(id, account_id, notebook_id, slug, open, find, about, files, rev, started_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![id, a, req.notebook.to_string(), req.slug, req.open, req.find, req.about, serde_json::to_string(&files)?, rev, now_ms()],
        )?;
        let had = match there {
            Some(p) => {
                let f: String = db.conn.query_row("SELECT files FROM pages WHERE id = ?1", [&id], |r| r.get(0))?;
                Some((folder(acc, req.id, &p.rev), serde_json::from_str::<Vec<Kept>>(&f)?))
            }
            None => None,
        };
        Ok(Ok((Draft { account: acc, notebook: req.notebook, open: req.open, files, rev }, had)))
    })
    .await??;
    // What did not change since the version before is here already.
    let app2 = app.clone();
    let missing = tokio::task::spawn_blocking(move || -> Result<Vec<u32>> {
        let (from, old) = had.unwrap_or_default();
        let old: HashMap<&Kept, usize> = old.iter().enumerate().map(|(i, f)| (f, i)).collect();
        let to = folder(d.account, page, &d.rev);
        let mut missing = Vec::new();
        for (n, f) in d.files.iter().enumerate() {
            match old.get(f).map(|i| app2.blobs.get(&format!("{from}/{i}"))).transpose()?.flatten() {
                Some(b) => app2.blobs.put(&format!("{to}/{n}"), &b)?,
                None => missing.push(n as u32),
            }
        }
        Ok(missing)
    })
    .await
    .context("the files of a page")??;
    Ok(cbor(wire::encode(&PageStart { missing })))
}

fn hex(b: &[u8]) -> String {
    folio_cloud_proto::crypto::hex(b)
}

fn taken() -> HttpErr {
    plain(StatusCode::CONFLICT, "that address is taken")
}

pub async fn put_file(State(app): State<Arc<App>>, headers: HeaderMap, Path((id, n)): Path<(Uuid, u32)>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let d = app.db(move |db| db.page_draft(who.account, id)).await?.ok_or_else(gone)?;
    if d.files.get(n as usize) != Some(&(b.len() as u64, hex(&Sha256::digest(&b)))) {
        return Err(plain(StatusCode::BAD_REQUEST, "that file is not of this page"));
    }
    let app2 = app.clone();
    tokio::task::spawn_blocking(move || app2.blobs.put(&format!("{}/{n}", folder(d.account, id, &d.rev)), &b)).await.context("a file of a page")??;
    Ok(StatusCode::OK.into_response())
}

/// Is a draft whole, and if anybody may read it, what Folio writes?
fn look(app: &App, d: &Draft, at: &str) -> Result<Result<(), HttpErr>> {
    let bad = |m: &str| Ok(Err(plain(StatusCode::BAD_REQUEST, m)));
    let get = |n: usize| -> Result<Option<Vec<u8>>> { Ok(app.blobs.get(&format!("{at}/{n}"))?.filter(|b| b.len() as u64 == d.files[n].0)) };
    let mut manifest = None;
    for n in 0..d.files.len() {
        let Some(b) = get(n)? else { return Ok(Err(plain(StatusCode::CONFLICT, "files are missing"))) };
        if !d.open {
            continue;
        }
        if n == 0 {
            manifest = serde_json::from_slice::<Manifest>(&b).ok().filter(|m| m.is_sound(d.files.len()));
        }
        let Some(m) = &manifest else { return bad("not a page of Folio's") };
        if m.file(n as u32).is_some_and(|f| f.mime == HTML) && !(b.len() <= MAX_TEXT && std::str::from_utf8(&b).ok().and_then(|h| shown(h, m, "")).is_some()) {
            return bad("not a page of Folio's");
        }
    }
    Ok(Ok(()))
}

/// The HTML of a page of `m`, whose address is `at`.
fn shown(html: &str, m: &Manifest, at: &str) -> Option<String> {
    render(html, &|t| match t {
        To::Page(n, id) => {
            m.pages.get(n as usize)?;
            let page = page_at(at, n as usize);
            Some(if id.is_empty() { page } else { format!("{page}#{id}") })
        }
        To::File(n) => m.file(n).map(|_| format!("{at}/f/{n}")),
    })
}

fn page_at(at: &str, n: usize) -> String {
    if n == 0 { at.to_string() } else { format!("{at}/{n}") }
}

pub async fn done(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let Some(d) = app.db(move |db| db.page_draft(who.account, id)).await? else {
        // Said twice: the first answer was lost.
        return if app.db(move |db| db.page("id", &id.to_string())).await?.is_some_and(|p| p.account == who.account) { Ok(StatusCode::OK.into_response()) } else { Err(gone()) };
    };
    let app2 = app.clone();
    let d = tokio::task::spawn_blocking(move || -> Result<Result<Draft, HttpErr>> { Ok(look(&app2, &d, &folder(d.account, id, &d.rev))?.map(|()| d)) }).await.context("looking at a page")???;
    let app2 = app.clone();
    let bytes = d.files.iter().map(|f| f.0).sum::<u64>();
    app.db(move |db| {
        // What it asked for when it started may not be so any more.
        match crate::check_member(db, d.notebook, d.account) {
            Err(r) => return Ok(Err(HttpErr::from(r))),
            Ok(Role::Reader) => return Ok(Err(Reject::ReadOnly.into())),
            Ok(_) => {}
        }
        let old = db.page("id", &id.to_string())?;
        if old.as_ref().is_some_and(|p| p.withdrawn) {
            return Ok(Err(plain(StatusCode::GONE, "the administrator took the page out")));
        }
        let tx = db.conn.transaction()?;
        let put = tx.execute(
            "INSERT INTO pages(id, account_id, notebook_id, slug, open, find, at, bytes, files, rev, about)
             SELECT id, account_id, notebook_id, slug, open, find, ?3, ?4, files, rev, about FROM page_drafts WHERE id = ?1 AND rev = ?2
             ON CONFLICT(id) DO UPDATE SET notebook_id = excluded.notebook_id, slug = excluded.slug, open = excluded.open, find = excluded.find, at = excluded.at,
               bytes = excluded.bytes, files = excluded.files, rev = excluded.rev, about = excluded.about",
            params![id.to_string(), d.rev, now_ms(), bytes as i64],
        );
        match put {
            Err(rusqlite::Error::SqliteFailure(e, _)) if e.code == rusqlite::ErrorCode::ConstraintViolation => return Ok(Err(taken())),
            Err(e) => return Err(e.into()),
            // Another one began meanwhile.
            Ok(0) => return Ok(Err(plain(StatusCode::CONFLICT, "another version is coming"))),
            Ok(_) => {}
        }
        tx.execute("DELETE FROM page_drafts WHERE id = ?1", [id.to_string()])?;
        tx.commit()?;
        if let Some(p) = old {
            delete_files(&app2, &folder(p.account, id, &p.rev));
        }
        Ok(Ok(()))
    })
    .await??;
    folio_log::info("cloud: a page published", &[("bytes", bytes.into())]);
    Ok(StatusCode::OK.into_response())
}

pub async fn put_about(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    if b.len() != ABOUT_LEN {
        return Err(plain(StatusCode::BAD_REQUEST, "bad request"));
    }
    let n = app.db(move |db| Ok(db.conn.execute("UPDATE pages SET about = ?3 WHERE id = ?1 AND account_id = ?2", params![id.to_string(), who.account.to_string(), &b[..]])?)).await?;
    if n == 0 { Err(gone()) } else { Ok(StatusCode::OK.into_response()) }
}

/// By who published it, or whoever leads the notebook it is from.
pub async fn delete(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let app2 = app.clone();
    app.db(move |db| {
        if !db.pages_of(who.account)?.iter().any(|p| p.id == id) {
            return Ok(Err(gone()));
        }
        let Some(p) = db.page("id", &id.to_string())? else { return Ok(Err(gone())) };
        db.drop_page(id)?;
        delete_files(&app2, &format!("{}/{id}", folder_of(p.account)));
        Ok(Ok(()))
    })
    .await??;
    folio_log::info("cloud: a page is no longer published", &[]);
    Ok(StatusCode::OK.into_response())
}

// ------------------------------------------------------------------ everybody's half

const ES: &[(&str, &str)] = &[
    ("made", "Hecho con Folio"),
    ("report", "Avisar de un problema"),
    ("copy", "Duplicar en mi Folio"),
    ("toc", "En esta página"),
    ("pages", "Páginas"),
    ("gone", "Esta página ya no está"),
    ("gone_how", "Pide el enlace a quien te lo dio."),
    ("opening", "Abriendo…"),
    ("cut", "Falta parte del enlace"),
    ("cut_how", "Cópialo entero o pide otro."),
    ("insecure", "El navegador no puede abrirla aquí"),
    ("insecure_how", "Hace falta que la dirección empiece por https."),
    ("failed", "No se ha podido abrir"),
    ("again", "Reintentar"),
    ("copy_how", "En Folio: Libretas › Importar › Tengo un enlace."),
    ("copy_link", "Copiar enlace"),
    ("copied", "Copiado"),
    ("copy_web", "Abrir en la web"),
    ("get", "Descargar Folio"),
    ("what", "Qué pasa con esta página"),
    ("with_link", "Enviar también el enlace completo, para que se pueda leer"),
    ("send", "Enviar"),
    ("thanks", "Gracias"),
    ("thanks_how", "Lo revisaremos."),
    ("too_many", "Ya hay varios avisos. Prueba más tarde."),
    ("back", "Volver a la página"),
];
const EN: &[(&str, &str)] = &[
    ("made", "Made with Folio"),
    ("report", "Report a problem"),
    ("copy", "Duplicate in my Folio"),
    ("toc", "On this page"),
    ("pages", "Pages"),
    ("gone", "This page is no longer here"),
    ("gone_how", "Ask whoever gave you the link."),
    ("opening", "Opening…"),
    ("cut", "Part of the link is missing"),
    ("cut_how", "Copy all of it, or ask for another one."),
    ("insecure", "The browser cannot open it here"),
    ("insecure_how", "The address has to start with https."),
    ("failed", "It could not be opened"),
    ("again", "Try again"),
    ("copy_how", "In Folio: Notebooks › Import › I have a link."),
    ("copy_link", "Copy link"),
    ("copied", "Copied"),
    ("copy_web", "Open on the web"),
    ("get", "Download Folio"),
    ("what", "What is wrong with this page"),
    ("with_link", "Send the whole link too, so that it can be read"),
    ("send", "Send"),
    ("thanks", "Thank you"),
    ("thanks_how", "We will look at it."),
    ("too_many", "There are several reports already. Try later."),
    ("back", "Back to the page"),
];

fn texts(l: Lang) -> &'static [(&'static str, &'static str)] {
    if matches!(l, Lang::Es) { ES } else { EN }
}

fn say(l: Lang, k: &str) -> &'static str {
    texts(l).iter().find(|(x, _)| *x == k).map_or("", |(_, v)| v)
}

const HEAD: &str = r#"<!DOCTYPE html>
<html lang="{{lang}}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
"#;
const LEAF: &str = r#"<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M11 20A7 7 0 0 1 9.8 6.1C15.5 5 17 4.48 19 2c1 2 2 4.18 2 8 0 5.5-4.78 10-10 10Z"/><path d="M2 21c0-3 1.85-5.36 5.08-6C9.5 14.52 12 13 13 12"/></svg>"#;

/// The sandbox has an origin of its own: nothing kept at this address is within its reach.
const CSP_OPEN: &str = "default-src 'none'; style-src 'self'; img-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; sandbox allow-popups allow-popups-to-escape-sandbox allow-downloads";
const CSP_SEALED: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src blob:; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; sandbox allow-scripts allow-popups allow-popups-to-escape-sandbox allow-downloads";
/// A file on its own is never a page.
const CSP_FILE: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox";
/// Pictures a browser shows by itself.
const PICTURES: &[&str] = &["image/png", "image/jpeg", "image/gif", "image/webp", "image/avif", "image/bmp", "image/svg+xml"];

/// The request came to the name only the pages have.
#[derive(Clone, Copy)]
pub(crate) struct OwnName;

type Here = Option<Extension<OwnName>>;

fn root(here: &Here) -> &'static str {
    if here.is_some() { "" } else { "/p" }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn send(status: StatusCode, kind: &str, csp: &'static str, body: impl Into<axum::body::Body>) -> Response {
    let mut r = (status, body.into()).into_response();
    let h = r.headers_mut();
    for (k, v) in [
        (header::CONTENT_SECURITY_POLICY, csp),
        // Asked every time: what is no longer published is gone at once.
        (header::CACHE_CONTROL, "no-cache"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::VARY, "accept-language"),
        // The sandbox and Folio in the browser read them from another origin. Nothing here depends on who asks.
        (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
        (header::HeaderName::from_static("x-robots-tag"), "noindex, nofollow"),
        (header::HeaderName::from_static("permissions-policy"), "camera=(), microphone=(), geolocation=()"),
    ] {
        h.insert(k, HeaderValue::from_static(v));
    }
    h.insert(header::CONTENT_TYPE, HeaderValue::from_str(kind).unwrap_or(HeaderValue::from_static("application/octet-stream")));
    r
}

/// Folio in the browser, to take a copy there: this server's own if it has one, and if not Folio's website.
fn folio_web(app: &App, here: &Here) -> String {
    let own = app.cfg.web_dir.as_ref().and_then(|_| if here.is_none() { Some(String::new()) } else { app.cfg.public_url.clone() });
    format!("{}/", own.as_deref().unwrap_or("https://app.folio.com.es").trim_end_matches('/'))
}

/// One of the small pages around a published one. `view`: which of its sections.
fn aside(here: &Here, lang: Lang, slug: &str, view: &str, web: &str, status: StatusCode) -> Response {
    let mut t = include_str!("web/page/aside.html").replace("{{web}}", &esc(web)).replace("{{lang}}", lang.code()).replace("{{root}}", root(here)).replace("{{slug}}", slug).replace("{{view}}", view);
    for (k, v) in texts(lang) {
        t = t.replace(&format!("{{{{{k}}}}}"), v);
    }
    let mut r = asset("text/html; charset=utf-8", t);
    *r.status_mut() = status;
    r.headers_mut().insert("x-robots-tag", HeaderValue::from_static("noindex, nofollow"));
    r
}

/// A page people may see now, by its address.
async fn live(app: &Arc<App>, slug: &str) -> Result<Option<Row>, HttpErr> {
    if !is_slug(slug) {
        return Ok(None);
    }
    let slug = slug.to_string();
    Ok(app
        .db(move |db| {
            let Some(p) = db.page("slug", &slug)? else { return Ok(None) };
            Ok((!p.withdrawn && db.is_active(p.account)?).then_some(p))
        })
        .await?)
}

async fn file_of(app: &Arc<App>, p: &Row, n: u32) -> Result<Option<Vec<u8>>, HttpErr> {
    if n >= p.files {
        return Ok(None);
    }
    let (app, key) = (app.clone(), format!("{}/{n}", folder(p.account, p.id, &p.rev)));
    Ok(tokio::task::spawn_blocking(move || app.blobs.get(&key)).await.context("a file of a page")??)
}

async fn manifest_of(app: &Arc<App>, p: &Row) -> Result<Manifest, HttpErr> {
    let b = file_of(app, p, 0).await?.context("a published page without its manifest")?;
    Ok(serde_json::from_slice(&b).context("a published page's manifest")?)
}

pub async fn view(app: State<Arc<App>>, here: Here, headers: HeaderMap, Path(slug): Path<String>) -> Res {
    view_n(app, here, headers, Path((slug, "0".into()))).await
}

pub async fn view_n(State(app): State<Arc<App>>, here: Here, headers: HeaderMap, Path((slug, n)): Path<(String, String)>) -> Res {
    let lang = accept_lang(&headers);
    // (not a number: no page has it)
    let n: u32 = n.parse().unwrap_or(u32::MAX);
    if here.is_none()
        && let Some(name) = app.pages_name()
        && is_slug(&slug)
    {
        let to = page_at(&format!("https://{name}/{slug}"), n as usize);
        return Ok((StatusCode::PERMANENT_REDIRECT, [(header::LOCATION, to)]).into_response());
    }
    let none = || Ok(aside(&here, lang, "", "gone", "", StatusCode::NOT_FOUND));
    let Some(p) = live(&app, &slug).await? else { return none() };
    let at = format!("{}/{slug}", root(&here));
    let head = HEAD.replace("{{lang}}", lang.code()) + &format!("<link rel=\"stylesheet\" href=\"{}/_/page.css\">\n", root(&here));
    let foot = |copy: bool| {
        let copy = if copy { format!("<a href=\"{at}/copy\" data-copy>{}</a>", say(lang, "copy")) } else { String::new() };
        format!("<footer><span class=\"made\">{LEAF} {}</span>{copy}<a href=\"{at}/report\" data-report>{}</a></footer>", say(lang, "made"), say(lang, "report"))
    };
    if !p.open {
        let words = ["opening", "cut", "cut_how", "insecure", "insecure_how", "failed", "again", "toc", "pages", "gone", "gone_how"].iter().map(|k| format!(" data-{}=\"{}\"", k.replace('_', "-"), esc(say(lang, k)))).collect::<String>();
        let t = format!("{head}<title>Folio</title>\n<script src=\"{}/_/view.js\" defer></script>\n</head>\n<body data-at=\"{at}\" data-slug=\"{slug}\"{words}>\n<main id=\"page\"><p class=\"wait\">{}</p></main>\n{}\n</body>\n</html>\n", root(&here), say(lang, "opening"), foot(true).replace("<footer>", "<footer hidden>"));
        return Ok(send(StatusCode::OK, "text/html; charset=utf-8", CSP_SEALED, t));
    }
    let m = manifest_of(&app, &p).await?;
    let Some(card) = m.pages.get(n as usize) else { return none() };
    let html = file_of(&app, &p, card.file).await?.context("a published page without its text")?;
    let html = shown(std::str::from_utf8(&html).context("a published page's text")?, &m, &at).context("a published page Folio did not write")?;
    let mut t = format!("{head}<title>{0}</title>\n<meta property=\"og:title\" content=\"{0}\">\n<meta property=\"og:type\" content=\"article\">\n</head>\n<body>\n<main id=\"page\">", esc(&card.title));
    if card.toc.len() > 1 {
        t += &format!("<nav class=\"toc\" aria-label=\"{0}\"><b>{0}</b>", say(lang, "toc"));
        for h in &card.toc {
            t += &format!("<a class=\"t{}\" href=\"#{}\">{}</a>", h.level.min(3), h.id, esc(&h.text));
        }
        t += "</nav>";
    }
    t += &format!("<article lang=\"{}\">", esc(&m.lang));
    let mut up = Vec::new();
    let mut a = card.parent;
    while let Some(i) = a {
        up.push(i as usize);
        a = m.pages[i as usize].parent;
    }
    if !up.is_empty() {
        t += "<nav class=\"crumbs\">";
        for i in up.into_iter().rev() {
            t += &format!("<a href=\"{}\">{}</a><span>›</span>", page_at(&at, i), esc(&m.pages[i].title));
        }
        t += "</nav>";
    }
    let emoji = card.emoji.as_deref().map(|e| format!("<span class=\"emoji\">{}</span>", esc(e))).unwrap_or_default();
    t += &format!("{emoji}<h1 class=\"title\">{}</h1>", esc(&card.title));
    if let Some(a) = m.author.as_deref().filter(|_| n == 0) {
        t += &format!("<p class=\"author\">{}</p>", esc(a));
    }
    t += &html;
    let kids: Vec<usize> = (0..m.pages.len()).filter(|i| m.pages[*i].parent == Some(n)).collect();
    if !kids.is_empty() {
        t += &format!("<nav class=\"kids\"><h2>{}</h2>", say(lang, "pages"));
        for i in kids {
            let k = &m.pages[i];
            t += &format!("<a href=\"{}\"><span>{}</span>{}</a>", page_at(&at, i), esc(k.emoji.as_deref().unwrap_or("›")), esc(&k.title));
        }
        t += "</nav>";
    }
    t += &format!("</article></main>\n{}\n</body>\n</html>\n", foot(m.copy.is_some()));
    let mut r = send(StatusCode::OK, "text/html; charset=utf-8", CSP_OPEN, t);
    if p.find {
        r.headers_mut().remove("x-robots-tag");
    }
    Ok(r)
}

pub async fn file(State(app): State<Arc<App>>, Path((slug, n)): Path<(String, u32)>) -> Res {
    let Some(p) = live(&app, &slug).await? else { return Err(gone()) };
    let bytes = file_of(&app, &p, n).await?.ok_or_else(gone)?;
    if !p.open || n == 0 {
        return Ok(send(StatusCode::OK, if p.open { "application/json" } else { "application/octet-stream" }, CSP_FILE, bytes));
    }
    let m = manifest_of(&app, &p).await?;
    let Some(f) = m.file(n) else { return Err(gone()) };
    if PICTURES.contains(&f.mime.as_str()) {
        return Ok(send(StatusCode::OK, &f.mime, CSP_FILE, bytes));
    }
    let mut r = send(StatusCode::OK, "application/octet-stream", CSP_FILE, bytes);
    let name: String = f.name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    if let Ok(v) = format!("attachment; filename*=UTF-8''{name}").parse() {
        r.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(r)
}

/// How to make a copy of it one's own.
pub async fn copy(State(app): State<Arc<App>>, here: Here, headers: HeaderMap, Path(slug): Path<String>) -> Res {
    let lang = accept_lang(&headers);
    Ok(match live(&app, &slug).await? {
        Some(p) if !p.open || manifest_of(&app, &p).await?.copy.is_some() => {
            let web = folio_web(&app, &here);
            aside(&here, lang, &slug, "copy", &web, StatusCode::OK)
        },
        _ => aside(&here, lang, "", "gone", "", StatusCode::NOT_FOUND),
    })
}

pub async fn report(State(app): State<Arc<App>>, here: Here, headers: HeaderMap, Path(slug): Path<String>) -> Res {
    let lang = accept_lang(&headers);
    Ok(match live(&app, &slug).await? {
        Some(p) => aside(&here, lang, &slug, if p.open { "report" } else { "report sealed" }, "", StatusCode::OK),
        None => aside(&here, lang, "", "gone", "", StatusCode::NOT_FOUND),
    })
}

#[derive(serde::Deserialize)]
pub struct Report {
    text: String,
    /// Of a private one, whole, if who writes wants it read.
    #[serde(default)]
    link: Option<String>,
}

pub async fn put_report(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, Path(slug): Path<String>, b: Bytes) -> Res {
    let req: Report = serde_json::from_slice(&b).map_err(|_| plain(StatusCode::BAD_REQUEST, "bad request"))?;
    let text: String = req.text.trim().chars().filter(|c| !c.is_control() || *c == '\n').take(1000).collect();
    if text.is_empty() || b.len() > 16 * 1024 {
        return Err(plain(StatusCode::BAD_REQUEST, "bad request"));
    }
    let link = req.link.filter(|l| l.len() <= 400 && folio_cloud_proto::page::Link::parse(l).is_some_and(|l| l.slug == slug));
    let Some(p) = live(&app, &slug).await? else { return Err(gone()) };
    if !under_limit(&app, format!("report:{}", crate::proxy::limit_key(peer.ip())), REPORTS_PER_IP_HOUR) {
        return Err(Reject::RateLimited { retry_after_ms: 3_600_000 }.into());
    }
    let kept = app
        .db(move |db| {
            let id = p.id.to_string();
            if db.conn.query_row("SELECT COUNT(*) FROM page_reports WHERE page_id = ?1", [&id], |r| r.get::<_, i64>(0))? >= REPORTS_PER_PAGE {
                return Ok(false);
            }
            db.conn.execute("INSERT INTO page_reports(page_id, at, text, link) VALUES (?1, ?2, ?3, ?4)", params![id, now_ms(), text, link])?;
            Ok(true)
        })
        .await?;
    if !kept {
        return Err(Reject::RateLimited { retry_after_ms: 3_600_000 }.into());
    }
    folio_log::info("cloud: a published page was reported", &[]);
    Ok(StatusCode::OK.into_response())
}

pub async fn part(Path(name): Path<String>) -> Response {
    let (kind, bytes): (&str, &'static [u8]) = match name.as_str() {
        "page.css" => ("text/css; charset=utf-8", include_bytes!("web/page/page.css")),
        "aside.css" => ("text/css; charset=utf-8", concat!(include_str!("web/desktop.css"), include_str!("web/page/aside.css")).as_bytes()),
        "view.js" => ("text/javascript; charset=utf-8", include_bytes!("web/page/view.js")),
        "aside.js" => ("text/javascript; charset=utf-8", include_bytes!("web/page/aside.js")),
        "inter.woff2" => ("font/woff2", include_bytes!("web/admin/fonts/inter.woff2")),
        "serif.woff2" => ("font/woff2", include_bytes!("web/admin/fonts/serif.woff2")),
        _ => return gone().into_response(),
    };
    send(StatusCode::OK, kind, CSP_FILE, bytes)
}

pub async fn nothing(here: Here, headers: HeaderMap) -> Response {
    aside(&here, accept_lang(&headers), "", "gone", "", StatusCode::NOT_FOUND)
}

/// Before any route: at the pages' own name, `/x` is `/p/x`, and nothing else of this server answers.
pub(crate) async fn own_name(State(app): State<Arc<App>>, mut req: Request, next: Next) -> Response {
    let Some(name) = app.pages_name() else { return next.run(req).await };
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).or_else(|| req.uri().host()).unwrap_or_default();
    if !host.split(':').next().is_some_and(|h| h.eq_ignore_ascii_case(&name)) {
        return next.run(req).await;
    }
    let path = req.uri().path_and_query().map_or("/", |p| p.as_str());
    let Ok(uri) = format!("/p{path}").parse::<Uri>() else { return StatusCode::BAD_REQUEST.into_response() };
    *req.uri_mut() = uri;
    req.extensions_mut().insert(OwnName);
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_say_the_same_things() {
        assert_eq!(ES.iter().map(|t| t.0).collect::<Vec<_>>(), EN.iter().map(|t| t.0).collect::<Vec<_>>());
        for l in [Lang::Es, Lang::En] {
            for v in ["gone", "copy", "report"] {
                let t = include_str!("web/page/aside.html");
                let all = texts(l).iter().fold(t.to_string(), |t, (k, v)| t.replace(&format!("{{{{{k}}}}}"), v));
                assert!(all.contains(&format!("data-is=\"{v}\"")));
                let left: Vec<&str> = all.split("{{").skip(1).filter_map(|p| p.split("}}").next()).filter(|k| !["lang", "root", "slug", "view", "web"].contains(k)).collect();
                assert!(left.is_empty(), "{left:?}");
            }
        }
    }
}
