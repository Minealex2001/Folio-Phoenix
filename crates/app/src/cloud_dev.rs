//! Folio Cloud in development: two Folio windows (two data folders, one account) keep a notebook in
//! sync through a local `folio-cloud --dev`, with the real account system and keys (C3a).
//! **Development only**: everything here is off unless a debug build finds `FOLIO_SYNC_DEV`; a
//! release build never reads the variables. No UI (sign-in screens and the sync indicator are
//! C3b). How to try it: `docs/FOLIO_CLOUD_DESARROLLO.md`.
//!
//! - `FOLIO_SYNC_DEV=<http://host:port>` turns it on; `FOLIO_SYNC_EMAIL` (default `dev@folio.test`)
//!   is the account; `FOLIO_SYNC_PASSWORD` its encryption password (**required**, no default: without
//!   it sync stays off and the log says why). The first window creates the account; the others sign
//!   in with the same address and password. The sign-in code is read from the dev server
//!   (`folio_sync::dev`); the account key and session go to the system keychain (a file with
//!   `FOLIO_TEST_NO_KEYRING`). `FOLIO_SYNC_JOIN=<cloud notebook id>` makes this window build that
//!   notebook from the server into a new local notebook at start (or open the one already built).
//! - Only notebooks without their own cloud password are published here.
//! - Opening a notebook (on the background executor, before its reader and writer exist): a notebook
//!   not yet in the cloud is published with a new id, written to the log and to
//!   `<data>/cloud/last-published.txt` for the other window's `FOLIO_SYNC_JOIN`. Doing it before
//!   the app's connections open means they already act as the account (kv `local.sync.member`).
//! - Once the window has the notebook: one engine on a 2-worker tokio runtime, with its own store
//!   connection (`keys::open_store`, so an unlocked encrypted notebook works); closing, switching or
//!   locking the notebook stops it.
//! - Other devices' changes: the engine says which pages changed; the window reloads the tree and,
//!   if the open page changed, reopens it where it was, but never under someone typing (it waits
//!   until the page has been still for a second and the writer has saved).
//!
//! Every handle of a notebook file uses the file's own device id (kv `local.device_id`), the engine's
//! too, so they are one CRDT peer. Known limit (C3): the writer stores whole block texts; if both
//! windows type in the same block at once, the later save can undo the other's letters in that block.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use folio_cloud_proto::Uuid;
use folio_store::{Store, StoreOptions, Synchronous};
use folio_sync::account::linked_notebook;
use folio_sync::dev::DevAccount;
use folio_sync::{Engine, SyncEvent};
use zeroize::Zeroizing;
use gpui::prelude::*;
use gpui::{AsyncApp, Context, WeakEntity};
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use crate::app::FolioApp;
use crate::notebooks::{self, NotebookInfo};
use crate::writer::SaveState;

/// Remote changes arriving close together are applied to the window at once.
const COALESCE: Duration = Duration::from_millis(300);
/// The open page is not reloaded until it has been still this long.
const IDLE: Duration = Duration::from_secs(1);

/// The account used when `FOLIO_SYNC_EMAIL` is not set (an address, not a secret).
const DEFAULT_EMAIL: &str = "dev@folio.test";

struct Config {
    base: String,
    email: String,
    password: Zeroizing<String>,
    join: Option<Uuid>,
}

/// The variables, read once. Always `None` in a release build.
fn config() -> Option<&'static Config> {
    static CFG: OnceLock<Option<Config>> = OnceLock::new();
    CFG.get_or_init(read_config).as_ref()
}

#[cfg(debug_assertions)]
fn read_config() -> Option<Config> {
    let var = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let base = var("FOLIO_SYNC_DEV")?;
    let join = match var("FOLIO_SYNC_JOIN") {
        Some(j) => match j.parse() {
            Ok(id) => Some(id),
            Err(_) => {
                crate::diag::warn("sync: FOLIO_SYNC_JOIN is not a notebook id; ignored", &[]);
                None
            }
        },
        None => None,
    };
    // Not trimmed: a password is taken as typed.
    let Some(password) = std::env::var("FOLIO_SYNC_PASSWORD").ok().filter(|p| !p.is_empty()).map(Zeroizing::new) else {
        crate::diag::error("sync: FOLIO_SYNC_DEV is set but FOLIO_SYNC_PASSWORD is not; development sync stays off", &[]);
        return None;
    };
    if std::env::var_os("FOLIO_SYNC_SECRET").is_some() {
        crate::diag::warn("sync: FOLIO_SYNC_SECRET is no longer used (the notebook keys are the account's)", &[]);
    }
    let cfg = Config { base, email: var("FOLIO_SYNC_EMAIL").unwrap_or_else(|| DEFAULT_EMAIL.into()), password, join };
    crate::diag::warn("sync: development sync on (sign-in codes from the dev server; never in a release build)", &[("join", cfg.join.is_some().into())]);
    Some(cfg)
}

#[cfg(not(debug_assertions))]
fn read_config() -> Option<Config> {
    None
}

/// What is alive while sync is on: the runtime, this data folder's login, the running engine.
struct Cloud {
    rt: tokio::runtime::Runtime,
    account: Mutex<Option<(PathBuf, Arc<DevAccount>)>>,
    running: Mutex<Option<Running>>,
    /// Bumped by every [`stop`]: an engine that finishes starting after it is stopped at once.
    generation: AtomicU64,
}

struct Running {
    engine: Engine,
}

fn cloud() -> Option<&'static Cloud> {
    config()?;
    static CLOUD: OnceLock<Option<Cloud>> = OnceLock::new();
    CLOUD
        .get_or_init(|| {
            match tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("folio-sync").enable_all().build() {
                Ok(rt) => Some(Cloud { rt, account: Mutex::new(None), running: Mutex::new(None), generation: AtomicU64::new(0) }),
                Err(e) => {
                    crate::diag::error("sync: could not start the sync runtime", &[("error", crate::diag::err(&e))]);
                    None
                }
            }
        })
        .as_ref()
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// This data folder's sign-in (once per run; blocking, off the UI thread).
fn account(c: &Cloud, cfg: &Config, data: &Path) -> Result<Arc<DevAccount>> {
    if let Some((d, a)) = lock(&c.account).as_ref() {
        if d == data {
            return Ok(a.clone());
        }
    }
    let label = format!("Folio {}", std::env::consts::OS);
    let service = folio_update::identity().bundle_id;
    let acc = Arc::new(c.rt.block_on(DevAccount::enter(data, service, &cfg.base, &cfg.email, cfg.password.as_bytes(), &label))?);
    *lock(&c.account) = Some((data.to_path_buf(), acc.clone()));
    Ok(acc)
}

fn store_opts(actor: &str) -> StoreOptions {
    StoreOptions { synchronous: Synchronous::Normal, actor: actor.into(), cache_kib: 8 * 1024, ..Default::default() }
}

/// A connection of the engine or of the setup (default member: the file says which).
fn open(db: &Path) -> Result<Store> {
    crate::keys::open_store(db, store_opts("folio-sync"))
}

// ------------------------------------------------------------------ opening (background executor)

/// With `FOLIO_SYNC_JOIN`: the local notebook synced with that cloud notebook, built from the server
/// into a new notebook if there is none yet. `None` when the variable is not set or it failed (the
/// app then opens what it would have opened; the failure is in the log).
pub fn joined_notebook(data: &Path, existing: &[NotebookInfo]) -> Option<NotebookInfo> {
    let cfg = config()?;
    let id = cfg.join?;
    let c = cloud()?;
    for n in existing {
        if crate::keys::is_encrypted(&n.db) && !crate::keys::is_unlocked(&n.db) {
            continue;
        }
        let linked = crate::keys::open_store(&n.db, store_opts("folio-sync-reader")).ok().and_then(|s| linked_notebook(&s).ok().flatten());
        if linked == Some(id) {
            crate::diag::info("sync: opening the notebook already joined", &[("notebook", crate::diag::text(id.to_string())), ("id", crate::diag::text(&n.id))]);
            return Some(n.clone());
        }
    }
    match join_new(c, cfg, data, id) {
        Ok(info) => Some(info),
        Err(e) => {
            crate::diag::error("sync: could not join the cloud notebook", &[("notebook", crate::diag::text(id.to_string())), ("error", crate::diag::err(&e))]);
            None
        }
    }
}

fn join_new(c: &Cloud, cfg: &Config, data: &Path, id: Uuid) -> Result<NotebookInfo> {
    let acc = account(c, cfg, data)?;
    crate::paths::guard_not_old_app_data(data).map_err(|e| anyhow::anyhow!(e))?;
    std::fs::create_dir_all(data)?;
    // A notebook carries no name of its own (the name is the folder's, `notebooks.rs`).
    let info = notebooks::create(data, &folio_i18n::tr!("data-notebooks-synced-name"))?;
    let r = c.rt.block_on(acc.account.join(id, None, &info.db, store_opts("folio-sync")));
    match r {
        Ok(store) => {
            drop(store);
            crate::diag::info("sync: cloud notebook joined into a new notebook", &[("notebook", crate::diag::text(id.to_string())), ("id", crate::diag::text(&info.id))]);
            Ok(info)
        }
        Err(e) => {
            // Only ever the folder this call just made inside our own data dir.
            let _ = std::fs::remove_dir_all(&info.dir);
            Err(e)
        }
    }
}

/// Put the notebook in the cloud if it is not there yet. Runs before the app opens its reader and
/// writer, so they act as the account from the start. Never fails the open (logged).
pub fn publish_if_needed(data: &Path, info: &NotebookInfo) {
    let (Some(cfg), Some(c)) = (config(), cloud()) else { return };
    let r = (|| -> Result<()> {
        let store = Arc::new(Mutex::new(open(&info.db)?));
        if linked_notebook(&lock(&store))?.is_some() {
            return Ok(());
        }
        let acc = account(c, cfg, data)?;
        let (id, _, _) = c.rt.block_on(acc.account.publish(store, None, false))?;
        let file = data.join("cloud").join("last-published.txt");
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&file, format!("{id}\n")).with_context(|| format!("writing {}", file.display()))?;
        crate::diag::info("sync: notebook published; pass its id to the other window in FOLIO_SYNC_JOIN", &[("notebook", crate::diag::text(id.to_string())), ("id", crate::diag::text(&info.id)), ("file", file.as_path().into())]);
        Ok(())
    })();
    if let Err(e) = r {
        crate::diag::error("sync: could not publish the notebook", &[("id", crate::diag::text(&info.id)), ("error", crate::diag::err(&e))]);
    }
}

// ------------------------------------------------------------------ the engine

/// Stop the engine of the open notebook (closing, switching, locking). Waits a little for it to
/// write its cursor; never long.
pub fn stop() {
    let Some(c) = cloud() else { return };
    c.generation.fetch_add(1, Ordering::SeqCst);
    let Some(r) = lock(&c.running).take() else { return };
    let ok = c.rt.block_on(async { tokio::time::timeout(Duration::from_secs(5), r.engine.stop()).await.is_ok() });
    crate::diag::info("sync: engine stopped", &[("in_time", ok.into())]);
}

/// Start an engine for `db` (blocking, off the UI thread). Returns its events.
fn start(c: &Cloud, cfg: &Config, data: &Path, db: &Path, generation: u64) -> Result<tokio::sync::broadcast::Receiver<SyncEvent>> {
    let acc = account(c, cfg, data)?;
    let store = Arc::new(Mutex::new(open(db)?));
    if linked_notebook(&lock(&store))?.is_none() {
        anyhow::bail!("the notebook is not in the cloud (it could not be published)");
    }
    let (engine, rx) = c.rt.block_on(async {
        let engine = acc.account.start_engine(acc.engine_config());
        let rx = engine.events();
        match acc.account.attach(&engine, store, None).await {
            Ok(id) => {
                crate::diag::info("sync: engine started", &[("notebook", crate::diag::text(id.to_string()))]);
                Ok((engine, rx))
            }
            Err(e) => {
                engine.stop().await;
                Err(e)
            }
        }
    })?;
    let mut running = lock(&c.running);
    if c.generation.load(Ordering::SeqCst) != generation {
        drop(running);
        c.rt.block_on(engine.stop());
        anyhow::bail!("the notebook was closed while sync was starting");
    }
    *running = Some(Running { engine });
    Ok(rx)
}

/// Remote changes gathered for one refresh.
#[derive(Default)]
struct Pending {
    pages: BTreeSet<String>,
    tree: bool,
    /// Events were lost (a slow window): read everything again.
    all: bool,
}

impl Pending {
    fn add(&mut self, ev: SyncEvent) {
        match ev {
            SyncEvent::Applied { pages, tree, .. } => {
                self.pages.extend(pages);
                self.tree |= tree;
            }
            // The account's notices have no interface yet (C3c).
            SyncEvent::LinkRequested(r) => crate::diag::info("sync: a device of the account asks for the keys", &[("link", crate::diag::text(r.link.to_string()))]),
            SyncEvent::LinkEnded { link } => crate::diag::info("sync: a device's request for the keys ended", &[("link", crate::diag::text(link.to_string()))]),
            SyncEvent::PasskeysChanged => crate::diag::info("sync: the account's passkeys changed", &[]),
        }
    }
}

thread_local! {
    /// A page reload waiting for the person to stop typing (UI thread only).
    static WAITING: std::cell::RefCell<Option<(PathBuf, String)>> = const { std::cell::RefCell::new(None) };
    /// A later look at [`WAITING`] is already scheduled (one at a time, however many events come).
    static RETRY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl FolioApp {
    /// The window has the notebook `self.db` (opened or unlocked): keep it in sync.
    pub(crate) fn cloud_dev_opened(&mut self, data: PathBuf, cx: &mut Context<Self>) {
        let (Some(cfg), Some(c)) = (config(), cloud()) else { return };
        let Some(db) = self.db.clone() else { return };
        if self.in_memory {
            return;
        }
        stop();
        let generation = c.generation.load(Ordering::SeqCst);
        let db2 = db.clone();
        let task = cx.background_spawn(async move { start(c, cfg, &data, &db2, generation) });
        cx.spawn(async move |this, cx| {
            match task.await {
                Ok(rx) => pump(this, db, rx, cx).await,
                Err(e) => crate::diag::error("sync: could not start syncing the notebook", &[("error", crate::diag::err(&e))]),
            }
        })
        .detach();
    }

    /// Apply what other devices changed to the window.
    fn cloud_dev_apply(&mut self, db: &Path, p: Pending, cx: &mut Context<Self>) {
        if self.db.as_deref() != Some(db) {
            return;
        }
        crate::diag::debug("sync: remote changes shown", &[("pages", p.pages.len().into()), ("tree", p.tree.into()), ("all", p.all.into())]);
        self.screens_dirty(cx);
        let shown = self.page.read(cx).page_id().map(str::to_string);
        let reload = shown.filter(|id| p.all || p.pages.contains(id));
        if let Some(page) = &reload {
            WAITING.with(|w| *w.borrow_mut() = Some((db.to_path_buf(), page.clone())));
        }
        if p.tree || p.all {
            // The page is reopened from the new rows (a remote rename shows in its title too).
            if reload.is_some() {
                self.after_tree.push(Box::new(|this, cx| this.cloud_dev_reload_when_idle(cx)));
            }
            self.reload_tree(None, cx);
        } else if reload.is_some() {
            self.cloud_dev_reload_when_idle(cx);
        }
    }

    /// Reopen the page waiting in [`WAITING`] once nobody is typing in it.
    fn cloud_dev_reload_when_idle(&mut self, cx: &mut Context<Self>) {
        let Some((db, page)) = WAITING.with(|w| w.borrow().clone()) else { return };
        if self.db.as_deref() != Some(db.as_path()) || self.page.read(cx).page_id() != Some(page.as_str()) {
            WAITING.with(|w| *w.borrow_mut() = None);
            return;
        }
        let since_edit = self.page.read(cx).last_edit.map(|t| t.elapsed());
        let saved = self.writer.as_ref().is_none_or(|w| w.state() == SaveState::Saved);
        if since_edit.is_some_and(|d| d < IDLE) || !saved {
            if RETRY.with(|r| r.replace(true)) {
                return;
            }
            let wait = IDLE.saturating_sub(since_edit.unwrap_or(Duration::ZERO)).max(Duration::from_millis(100));
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                RETRY.with(|r| r.set(false));
                this.update(cx, |this, cx| this.cloud_dev_reload_when_idle(cx)).ok();
            })
            .detach();
            return;
        }
        WAITING.with(|w| *w.borrow_mut() = None);
        // The writer has nothing queued (checked above), so the page is read with every local change.
        if let Some(ix) = self.rows.iter().position(|r| r.id == page) {
            let scroll = self.page.read(cx).scroll_state();
            let t0 = Instant::now();
            self.open_row(ix, None, false, scroll, cx);
            crate::diag::debug("sync: open page reloaded with remote changes", &[("ms", crate::diag::since(t0))]);
        }
    }
}

/// Forward the engine's events to the window, a refresh at most every [`COALESCE`]. Ends when the
/// engine stops or the window goes.
async fn pump(this: WeakEntity<FolioApp>, db: PathBuf, mut rx: tokio::sync::broadcast::Receiver<SyncEvent>, cx: &mut AsyncApp) {
    loop {
        let mut p = Pending::default();
        match rx.recv().await {
            Ok(ev) => p.add(ev),
            Err(RecvError::Lagged(_)) => p.all = true,
            Err(RecvError::Closed) => break,
        }
        cx.background_executor().timer(COALESCE).await;
        let mut closed = false;
        loop {
            match rx.try_recv() {
                Ok(ev) => p.add(ev),
                Err(TryRecvError::Lagged(_)) => p.all = true,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Closed) => {
                    closed = true;
                    break;
                }
            }
        }
        if this.update(cx, |this, cx| this.cloud_dev_apply(&db, p, cx)).is_err() || closed {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_without_the_variable() {
        // Tests never set FOLIO_SYNC_DEV: nothing starts, nothing is touched.
        if std::env::var_os("FOLIO_SYNC_DEV").is_none() {
            assert!(config().is_none());
            assert!(cloud().is_none());
            let d = tempfile::TempDir::new().unwrap();
            assert!(joined_notebook(d.path(), &[]).is_none());
            stop();
        }
    }

    #[test]
    fn pending_gathers_events() {
        let mut p = Pending::default();
        let nb = Uuid::new_v4();
        p.add(SyncEvent::Applied { notebook: nb, pages: BTreeSet::from(["a".to_string()]), tree: false });
        p.add(SyncEvent::Applied { notebook: nb, pages: BTreeSet::from(["b".to_string()]), tree: true });
        assert_eq!(p.pages.len(), 2);
        assert!(p.tree && !p.all);
    }
}
