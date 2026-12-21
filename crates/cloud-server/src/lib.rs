//! `folio-cloud`, the Folio Cloud server (docs/PLAN_FOLIO_CLOUD.md 7; phase C2).
//!
//! It stores and forwards what devices seal and never opens any of it: it checks the header of
//! each sealed object, the device's signature, and that the device's account may write in the
//! notebook (owner or editor), assigns a per-notebook `seq`, stores the batch, acknowledges it and
//! forwards it to the notebook's other connections. Snapshots (asked for with `need_snapshot`) let
//! it delete old batches after a retention time without reading them. Attachments are sealed blobs
//! addressed by an HMAC id.
//!
//! - `db.rs`: SQLite (WAL), the C2 subset of 7.3.
//! - `blob.rs`: [`blob::BlobStore`] with a local-disk implementation (S3 later).
//! - `http.rs`: the HTTP API (7.5) and the dev account routes.
//! - `ws.rs`: one WebSocket per device, subscribed to several notebooks.
//! - `hub.rs`: who is subscribed to what, for forwarding.
//!
//! **Dev accounts.** Only with `--dev`: `POST /dev/login` makes an account from an email (no passkey,
//! no code) and a session for a device, and `POST /dev/notebooks/{id}/members` adds a member. Without
//! `--dev` these routes do not exist. Passkeys, OPAQUE, email codes and invites are C3/C7.

pub mod blob;
pub mod db;
mod http;
mod hub;
mod ws;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::wire::{Limits, Reject, Role};

pub use db::Db;

/// What the server is started with (see `folio-cloud --help`).
#[derive(Clone, Debug)]
pub struct Config {
    pub listen: SocketAddr,
    pub data_dir: PathBuf,
    /// Dev accounts without passkey (`/dev/*` routes). Never on a public server.
    pub dev: bool,
    pub max_batch_bytes: u64,
    pub max_snapshot_bytes: u64,
    pub max_blob_bytes: u64,
    /// Batches per second per account (sustained), and the burst allowed above it.
    pub batches_per_sec: u32,
    pub batch_burst: u32,
    /// Storage per account (the notebooks it owns). A stub until plans exist (C9).
    pub quota_bytes: u64,
    /// Ask for a whole-notebook snapshot after this many batches since the last one.
    pub snapshot_every: u64,
    /// Batches covered by a snapshot are deleted once older than this.
    pub retention: Duration,
    /// How often compaction runs.
    pub compact_every: Duration,
}

impl Config {
    pub fn new(data_dir: PathBuf) -> Config {
        Config {
            listen: "127.0.0.1:8787".parse().expect("valid address"),
            data_dir,
            dev: false,
            max_batch_bytes: 4 * 1024 * 1024,
            max_snapshot_bytes: 512 * 1024 * 1024,
            max_blob_bytes: 64 * 1024 * 1024,
            batches_per_sec: 50,
            batch_burst: 200,
            quota_bytes: 1024 * 1024 * 1024,
            snapshot_every: 500,
            retention: Duration::from_secs(30 * 24 * 3600),
            compact_every: Duration::from_secs(600),
        }
    }

    pub fn limits(&self) -> Limits {
        Limits {
            max_batch_bytes: self.max_batch_bytes,
            max_snapshot_bytes: self.max_snapshot_bytes,
            max_blob_bytes: self.max_blob_bytes,
            batches_per_sec: self.batches_per_sec,
            quota_bytes: self.quota_bytes,
        }
    }
}

/// Shared state of the running server.
pub struct App {
    pub cfg: Config,
    pub db: Mutex<Db>,
    pub blobs: Arc<dyn blob::BlobStore>,
    hub: hub::Hub,
    connections: AtomicU64,
    rate: Mutex<HashMap<Uuid, (f64, Instant)>>,
    snapshot_asked: Mutex<HashMap<Uuid, u64>>,
}

impl App {
    pub fn new(cfg: Config) -> Result<Arc<App>> {
        std::fs::create_dir_all(&cfg.data_dir).with_context(|| format!("creating {}", cfg.data_dir.display()))?;
        let db = Db::open(&cfg.data_dir.join("folio-cloud.db"))?;
        let blobs = Arc::new(blob::DiskBlobStore::new(cfg.data_dir.join("blobs"))?);
        Ok(Arc::new(App {
            cfg,
            db: Mutex::new(db),
            blobs,
            hub: hub::Hub::default(),
            connections: AtomicU64::new(0),
            rate: Mutex::new(HashMap::new()),
            snapshot_asked: Mutex::new(HashMap::new()),
        }))
    }

    /// Run `f` with the database on a blocking thread.
    pub(crate) async fn db<T: Send + 'static>(self: &Arc<Self>, f: impl FnOnce(&mut Db) -> Result<T> + Send + 'static) -> Result<T> {
        let app = self.clone();
        tokio::task::spawn_blocking(move || {
            let mut db = app.db.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut db)
        })
        .await
        .context("database task")?
    }

    /// Take one batch from the account's bucket, or say how long to wait.
    pub(crate) fn rate_check(&self, account: Uuid) -> Result<(), Reject> {
        let rate = self.cfg.batches_per_sec.max(1) as f64;
        let burst = self.cfg.batch_burst.max(1) as f64;
        let mut m = self.rate.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let (tokens, last) = m.entry(account).or_insert((burst, now));
        *tokens = (*tokens + now.duration_since(*last).as_secs_f64() * rate).min(burst);
        *last = now;
        if *tokens >= 1.0 {
            *tokens -= 1.0;
            Ok(())
        } else {
            Err(Reject::RateLimited { retry_after_ms: (((1.0 - *tokens) / rate) * 1000.0).ceil() as u64 })
        }
    }

    pub fn connections(&self) -> u64 {
        self.connections.load(Ordering::Relaxed)
    }

    /// Should the server ask for a whole-notebook snapshot now that `seq` was stored?
    pub(crate) fn want_snapshot(&self, notebook: Uuid, seq: u64, snapshot_upto: u64) -> bool {
        let mut m = self.snapshot_asked.lock().unwrap_or_else(|e| e.into_inner());
        let asked = m.get(&notebook).copied().unwrap_or(0);
        if seq.saturating_sub(snapshot_upto.max(asked)) >= self.cfg.snapshot_every.max(1) {
            m.insert(notebook, seq);
            true
        } else {
            false
        }
    }
}

/// Header and rights checks shared by pushes, snapshots and attachments: the parsed header if
/// `bytes` may be stored by `who` in `notebook`.
pub(crate) fn check_sealed(
    db: &Db,
    cfg: &Config,
    who: &db::Authed,
    notebook: Uuid,
    kind: folio_cloud_proto::Kind,
    aux: Option<&[u8]>,
    bytes: &[u8],
    max: u64,
) -> Result<(folio_cloud_proto::Header, db::NbState), Reject> {
    if bytes.len() as u64 > max {
        return Err(Reject::TooLarge { max });
    }
    let p = folio_cloud_proto::seal::parse(bytes).map_err(|e| Reject::BadHeader { detail: e.to_string() })?;
    let h = &p.header;
    if h.kind != kind {
        return Err(Reject::BadHeader { detail: format!("expected a {kind:?}, got a {:?}", h.kind) });
    }
    if h.notebook != notebook {
        return Err(Reject::BadHeader { detail: "sealed for another notebook".into() });
    }
    if let Some(a) = aux {
        if h.aux != a {
            return Err(Reject::BadHeader { detail: "aux field does not match the request".into() });
        }
    }
    if h.device != who.device {
        return Err(Reject::WrongDevice);
    }
    let nb = db.notebook(notebook).map_err(internal)?.ok_or(Reject::UnknownNotebook)?;
    match db.role(notebook, who.account).map_err(internal)? {
        None => return Err(Reject::NotMember),
        Some(r) if !r.may_write() => return Err(Reject::ReadOnly),
        Some(_) => {}
    }
    if h.epoch != nb.epoch {
        return Err(Reject::WrongEpoch { expected: nb.epoch });
    }
    p.verify(&who.device_key).map_err(|_| Reject::BadSignature)?;
    let owner = db.owner_of(notebook).map_err(internal)?.ok_or(Reject::UnknownNotebook)?;
    let used = db.used_bytes(owner).map_err(internal)?;
    if used + bytes.len() as u64 > cfg.quota_bytes {
        return Err(Reject::QuotaExceeded { quota: cfg.quota_bytes, used });
    }
    Ok((p.header.clone(), nb))
}

fn internal(e: anyhow::Error) -> Reject {
    folio_log::error("cloud: database error", &[("error", folio_log::err(&e))]);
    Reject::Internal
}

/// Is the member allowed to read the notebook? (`Err` with the refusal otherwise.)
pub(crate) fn check_member(db: &Db, notebook: Uuid, account: Uuid) -> Result<Role, Reject> {
    db.notebook(notebook).map_err(internal)?.ok_or(Reject::UnknownNotebook)?;
    db.role(notebook, account).map_err(internal)?.ok_or(Reject::NotMember)
}

/// Delete batches covered by whole-notebook snapshots and older than the retention.
pub fn compact_once(app: &App) -> Result<usize> {
    let cutoff = db::now_ms() - app.cfg.retention.as_millis() as i64;
    let mut db = app.db.lock().unwrap_or_else(|e| e.into_inner());
    let mut total = 0;
    for (nb, upto) in db.compactable(folio_cloud_proto::wire::WHOLE_NOTEBOOK)? {
        let (n, mark) = db.compact(nb, upto, cutoff)?;
        if n > 0 {
            folio_log::info("cloud: batches compacted", &[("notebook", folio_log::text(nb.to_string())), ("batches", n.into()), ("upto", (mark as i64).into())]);
        }
        total += n;
    }
    Ok(total)
}

/// Bind and serve until Ctrl+C. Prints `listening on <address>` on stdout once ready.
pub async fn serve(cfg: Config) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(cfg.listen).await.with_context(|| format!("binding {}", cfg.listen))?;
    let addr = listener.local_addr()?;
    let app = App::new(cfg)?;
    if app.cfg.dev {
        folio_log::warn("cloud: dev accounts enabled (no passkey); never use this on a public server", &[]);
        eprintln!("folio-cloud: --dev: accounts without passkey are enabled (/dev/login). Never use this on a public server.");
    }
    folio_log::info("cloud: listening", &[("address", folio_log::text(addr.to_string())), ("dev", app.cfg.dev.into())]);
    println!("listening on {addr}");
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
    {
        let app = app.clone();
        tokio::spawn(async move {
            let mut t = tokio::time::interval(app.cfg.compact_every);
            t.tick().await;
            loop {
                t.tick().await;
                let a = app.clone();
                match tokio::task::spawn_blocking(move || compact_once(&a)).await {
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => folio_log::error("cloud: compaction failed", &[("error", folio_log::err(&e))]),
                    Err(e) => folio_log::error("cloud: compaction task failed", &[("error", folio_log::err(&e))]),
                }
            }
        });
    }
    let router = http::router(app);
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    folio_log::info("cloud: stopped", &[]);
    Ok(())
}
