//! Folio Cloud in the app: the account of this data folder, its sync engine and what the screens show.
//!
//! - [`Cloud`] (one entity, `FolioApp::cloud`) owns the account, the engine and the latest status. Every
//!   network call goes through [`Cloud::run`], which runs it on a small tokio runtime made on first use:
//!   a Folio nobody signed in never starts it, nor touches the network or the keychain.
//! - `live.rs`: the open notebook in the engine, and other devices' changes shown in the window.
//! - `settings_ui.rs`, `status_ui.rs`, `notebooks_dialog.rs`, `sync_dialog.rs`: Ajustes › Folio Cloud, the status
//!   bar, «En Folio Cloud» and the dialogs of one notebook.
//! - `export.rs`, `export_dialog.rs`: «Descargar mis datos».
//! - `others.rs`, `boxes.rs`: the notebooks that are not open, and the locked ones.
//! - `notebooks.rs`: put the open notebook in the cloud, stop syncing it, bring one from the cloud.
//!
//! Every handle of a notebook file uses the file's own device id (kv `local.device_id`), the engine's
//! too, so they are one CRDT peer. The engine holds its own connection to the open notebook: whatever
//! needs the file for itself calls [`Cloud::release`] first (`release_connections`, closing, locking).
//! One task per opening ([`hold`]) opens that connection, gives it to the engine and takes it back; it
//! ends only when nobody has the file. Each has its own ticket, so one that ends late cannot touch the next.
//!
//! Development and tests: `docs/FOLIO_CLOUD_DESARROLLO.md`.

pub mod account_dialog;
mod away;
pub mod boxes;
pub mod conflict_ui;
pub mod conflicts;
pub mod copies;
mod export;
mod export_dialog;
pub mod live;
pub mod notebooks;
pub mod notebooks_dialog;
pub mod notebooks_page;
mod others;
pub mod password;
pub mod prefs_sync;
pub(crate) mod publish;
pub(crate) mod publish_ui;
pub mod settings_ui;
pub mod share;
pub mod share_dialog;
pub mod talk;
pub(crate) mod space_dialog;
pub mod status_ui;
pub mod sync_dialog;
mod team_ui;
pub mod ui;
#[cfg(not(target_arch = "wasm32"))]
mod web_page;

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use web_time::Duration;

use anyhow::{Result, anyhow};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::LinkRequest;
use folio_store::Store;
use folio_sync::engine::Ticket;
use folio_sync::{Account, AccountInfo, Engine, Place, SyncEvent, SyncState, SyncStatus};
use gpui::prelude::*;
use gpui::{Context, EventEmitter, Task};
use serde::{Deserialize, Serialize};

/// Folio's servers. Nightly and the development builds have theirs, with their own accounts: what is not
/// released yet never touches the notebooks of Beta and Estable.
const RELEASE_SERVER: &str = "https://api.folio.com.es";
const TEST_SERVER: &str = "https://cloud-dev.folio.com.es";

/// Folio's server for this build.
pub fn folio_server() -> &'static str {
    server_for(folio_update::identity().edition)
}

fn server_for(e: folio_update::Edition) -> &'static str {
    match e {
        folio_update::Edition::Main => RELEASE_SERVER,
        folio_update::Edition::Nightly | folio_update::Edition::Dev => TEST_SERVER,
    }
}

/// Whether this address, typed as one's own server, is Folio's server for the other builds.
pub fn other_builds(base: &str, mine: &str) -> bool {
    let host = |b: &str| url_parts(b).map(|(_, h)| h.trim_end_matches('.').to_string());
    [RELEASE_SERVER, TEST_SERVER].into_iter().filter(|s| *s != mine).any(|s| host(s) == host(base))
}

/// Which server this data folder uses (`<data>/cloud/server.json`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "kind", content = "base")]
pub enum Server {
    #[default]
    Folio,
    /// Someone's own `folio-cloud`: its address, without a final `/`.
    Own(String),
}

impl Server {
    pub fn base(&self) -> &str {
        match self {
            Server::Folio => folio_server(),
            Server::Own(b) => b,
        }
    }

    fn file(data: &Path) -> PathBuf {
        data.join("cloud").join("server.json")
    }

    fn load(data: &Path) -> Server {
        folio_store::fs::read(Self::file(data)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(Self::here)
    }

    /// The server of whoever has not said another one. A page that came from someone's own server is for that server.
    fn here() -> Server {
        #[cfg(target_arch = "wasm32")]
        if let Some(o) = crate::web::own_server().filter(|o| o != folio_server()) {
            return Server::Own(o);
        }
        Server::Folio
    }

    fn save(&self, data: &Path) -> Result<()> {
        let f = Self::file(data);
        folio_store::fs::create_dir_all(f.parent().expect("a folder"))?;
        folio_store::fs::write(f, serde_json::to_vec(self)?)?;
        Ok(())
    }
}

fn url_parts(u: &str) -> Option<(String, String)> {
    let (scheme, rest) = u.split_once("://")?;
    let rest = rest.split_once('#').map_or(rest, |(r, _)| r.trim_end_matches('/'));
    if rest.is_empty() || rest.contains(|c: char| c.is_whitespace() || matches!(c, '/' | '?' | '#' | '@' | '\\')) {
        return None;
    }
    let host = match rest.rsplit_once(':') {
        Some((h, p)) if !p.contains(']') => {
            p.parse::<u16>().ok()?;
            h
        }
        _ => rest,
    };
    (!host.is_empty()).then(|| (scheme.to_ascii_lowercase(), host.to_ascii_lowercase()))
}

/// An account its owner deleted from this computer: until then it can be kept by signing in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Going {
    pub email: String,
    pub at_ms: i64,
}

/// Small things remembered of Folio Cloud on this computer (`cloud/notes.json`).
#[derive(Default, Serialize, Deserialize)]
struct Notes {
    #[serde(default)]
    going: Option<Going>,
    /// The last «Descargar mis datos».
    #[serde(default)]
    exported_ms: Option<i64>,
    /// «Sincronizar con la libreta bloqueada» (`boxes.rs`).
    #[serde(default)]
    locked_sync: bool,
    /// Shared notebooks this account said yes to, not here yet (`share.rs`), with the name the invitation gave
    /// them.
    #[serde(default)]
    awaited: std::collections::BTreeMap<Uuid, String>,
}

impl Notes {
    fn file(data: &Path) -> PathBuf {
        data.join("cloud").join("notes.json")
    }

    fn load(data: &Path) -> Notes {
        folio_store::fs::read(Self::file(data)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Best effort.
    fn save(&self, data: &Path) {
        let f = Self::file(data);
        let r = folio_store::fs::create_dir_all(f.parent().expect("a folder")).and_then(|()| folio_store::fs::write(&f, serde_json::to_vec(self).unwrap_or_default()));
        if let Err(e) = r {
            crate::diag::warn("cloud: could not note something of the account", &[("error", crate::diag::err(&e))]);
        }
    }
}

/// The account of this data folder.
#[derive(Clone)]
pub enum Session {
    /// Not signed in.
    None,
    /// Signed in before; its keys are being read.
    Opening { email: String },
    In(Arc<Account>),
    /// The server ended this device's session: sign in again.
    Ended { email: String },
}

/// The open notebook, as far as Folio Cloud is concerned.
#[derive(Clone, Debug)]
pub struct OpenNotebook {
    pub db: PathBuf,
    /// Its id in the cloud; `None`: it is not synced.
    pub cloud: Option<Uuid>,
    /// Why the engine does not have it (the screens say it; `NeedsNotebookPassword` among them).
    pub problem: Option<Arc<anyhow::Error>>,
}

pub enum CloudEvent {
    /// Signed in or out, or what is known of the account changed.
    Account,
    /// The state of sync changed.
    Status,
    /// Other devices changed the open notebook.
    Applied(live::Pending),
    /// Another device of the account asks for help to open its keys («Usar un equipo con sesión»).
    LinkRequested(LinkRequest),
    LinkEnded(Uuid),
    PasskeysChanged,
    /// The list of the open notebook's versions in the cloud changed.
    Versions,
    /// An invitation this account made or received changed (`share.rs`).
    Invites,
    /// What Ajustes says of the shared settings changed (`prefs_sync.rs`).
    Settings,
    /// These came from another device (the keys are in the keychain already).
    SettingsCame(Vec<(String, String)>),
    /// The person has to say whose settings are used here.
    SettingsAsk,
    /// This setting was changed here and in another device.
    SettingsClash(String),
    /// Where another device is in a notebook, or that it left.
    Presence { notebook: Uuid, account: Uuid, device: Uuid, here: Option<folio_cloud_proto::presence::Here> },
    /// The cloud did not take the password put, changed or taken away on this computer.
    PasswordNotChanged,
    /// The account's recovery key ended with the key it opened (a device was taken out, and an older Folio had made it).
    RecoveryKeyEnded,
}

pub struct Cloud {
    data: PathBuf,
    /// «Este ordenador no es mío» was marked for the next account (`away.rs`).
    wants_away: bool,
    notes: Notes,
    /// The account is being deleted from here; true once the server ended the session, which it does before it
    /// answers.
    deleting: Option<bool>,
    rt: Option<Arc<Runtime>>,
    server: Server,
    session: Session,
    engine: Option<Arc<Engine>>,
    status: SyncStatus,
    /// How long what is on its way to the cloud may take.
    pub(super) climb: status_ui::Climb,
    /// Space, address and recovery key, as the server last said ([`Cloud::refresh_info`]).
    pub info: Option<AccountInfo>,
    /// Why [`Cloud::info`] could not be read the last time (for the person).
    pub info_failed: Option<String>,
    open: Option<OpenNotebook>,
    /// Whoever has the open notebook's file for the engine.
    held: Option<Held>,
    /// The notebooks that are here and not open.
    others: others::Others,
    /// The locked ones.
    boxes: boxes::Boxes,
    /// What the cloud needs for the password of the open notebook, while it waits (`password.rs`).
    typed: Option<Arc<password::Typed>>,
    sharing: prefs_sync::Sharing,
    password_waits: bool,
    /// Bumped whenever the open notebook changes: what an earlier one says later is ignored.
    generation: u64,
    _watch: Option<Task<()>>,
    _task: Option<Task<()>>,
}

impl EventEmitter<CloudEvent> for Cloud {}

#[cfg(not(target_arch = "wasm32"))]
#[cfg(not(target_arch = "wasm32"))]
use tokio::runtime::Runtime;

/// In a browser there is one thread, and what is to be done waits in its loop.
#[cfg(target_arch = "wasm32")]
struct Runtime;

#[cfg(target_arch = "wasm32")]
impl Runtime {
    fn spawn(&self, f: impl Future<Output = ()> + 'static) {
        folio_sync::rt::spawn(f);
    }
}

/// A tokio task that ends with whoever waits for it.
struct Joined<T>(tokio::task::JoinHandle<T>);

#[cfg(not(target_arch = "wasm32"))]
impl<T> Drop for Joined<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The other end of [`hold`] (or of the reading of a notebook with no account).
struct Held {
    /// Set, it does not open the file if it did not yet.
    given_up: Arc<AtomicBool>,
    /// Dropped, it lets go.
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    /// Ends when the file is closed.
    done: crate::threads::Receiver<()>,
}

impl Held {
    /// Ask it to let go, without waiting.
    fn tell(&mut self) {
        self.given_up.store(true, Ordering::SeqCst);
        self.stop = None;
    }

    /// Wait until the file is closed. Nothing here waits for the network; the limit is for a disk that does
    /// not answer.
    fn let_go(mut self) -> bool {
        self.tell();
        // In a browser it ends in the next turns, and nobody has to wait for the file: it can be open more than once
        // (`folio_store::web`).
        if cfg!(target_arch = "wasm32") {
            return true;
        }
        !matches!(self.done.recv_timeout(Duration::from_secs(5)), Err(std::sync::mpsc::RecvTimeoutError::Timeout))
    }
}

/// What [`hold`] tells the window.
enum Told {
    /// The notebook is this one of the cloud's; its keys are being opened.
    Linked(Uuid),
    /// What waited for the notebook's password ([`password::settle`]).
    Password(password::Settled),
    /// The engine has it.
    Attached,
    Failed(anyhow::Error),
}

/// Open the notebook (`open`), give it to the engine (`attach`, which must use the ticket) and keep it there until
/// `stop` ends. When this returns nobody holds the store.
async fn hold<F>(
    engine: Arc<Engine>,
    ticket: Ticket,
    open: impl FnOnce() -> Result<Option<(Uuid, Store)>> + Send + 'static,
    attach: impl FnOnce(Arc<Mutex<Store>>) -> F,
    told: tokio::sync::mpsc::UnboundedSender<Told>,
    mut stop: tokio::sync::oneshot::Receiver<()>,
) where
    F: Future<Output = Result<()>>,
{
    let (id, store) = match folio_sync::rt::spawn_blocking(open).await {
        Ok(Ok(Some(x))) => x,
        Ok(Ok(None)) => return,
        Ok(Err(e)) => return crate::diag::error("cloud: could not open the notebook to sync it", &[("error", crate::diag::err(&e))]),
        Err(e) => return crate::diag::error("cloud: opening the notebook to sync it stopped", &[("error", crate::diag::text(e.to_string()))]),
    };
    let store = Arc::new(Mutex::new(store));
    let _ = told.send(Told::Linked(id));
    let ok = tokio::select! {
        biased;
        _ = &mut stop => true, // the engine may have it already
        r = attach(store.clone()) => {
            let ok = r.is_ok();
            let _ = told.send(match r {
                Ok(()) => Told::Attached,
                Err(e) => Told::Failed(e),
            });
            if ok {
                let _ = stop.await;
            }
            ok
        }
    };
    if ok {
        // An error: the engine stopped, and holds nothing.
        let _ = engine.detach_as(id, ticket).await;
    }
    // What was reading it on another thread when it was given up ends by itself.
    while Arc::strong_count(&store) > 1 {
        folio_sync::rt::sleep(Duration::from_millis(2)).await;
    }
}

/// Opens a notebook's file for the engine, unless it was given up. `None`: that, or it is not synced by `me` (`None`:
/// signed out, by anyone).
fn opener(db: PathBuf, me: Option<Uuid>, given_up: Arc<AtomicBool>) -> impl FnOnce() -> Result<Option<(Uuid, Store)>> + Send + 'static {
    move || {
        if given_up.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let s = crate::keys::open_store(&db, live::store_opts())?;
        let id = folio_sync::account::linked_notebook(&s)?;
        notebooks::note_link(&db, id);
        if let Some(me) = me
            && id.is_some()
            && folio_sync::account::is_of_another(&s, me)?
        {
            crate::diag::info("cloud: a notebook of another account is not synced", &[]);
            return Ok(None);
        }
        Ok(id.map(|id| (id, s)))
    }
}

/// [`hold`] a notebook in the background.
fn start_hold(rt: &Runtime, account: Arc<Account>, engine: Arc<Engine>, db: PathBuf, typed: Option<Arc<password::Typed>>, tell: tokio::sync::mpsc::UnboundedSender<Told>) -> Held {
    let (closed, done) = crate::threads::channel::<()>();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let given_up = Arc::new(AtomicBool::new(false));
    let dir = db.parent().map(Path::to_path_buf);
    let open = opener(db.clone(), Some(account.account), given_up.clone());
    let ticket = engine.ticket();
    rt.spawn(async move {
        let e = engine.clone();
        let say = tell.clone();
        let attach = |store| async move {
            if typed.is_some() || password::due(&db).is_some() {
                let _ = say.send(Told::Password(password::settle(&account, &store, &db, typed.as_deref()).await));
            }
            // What came while it was locked goes in first.
            account.attach_boxed(&e, ticket, store, None, dir.as_deref()).await.map(|_| ())
        };
        hold(engine, ticket, open, attach, tell, stopped).await;
        drop(closed);
    });
    Held { given_up, stop: Some(stop), done }
}

/// Nobody has these files when it returns. All are told first.
fn let_go_all(mut held: Vec<Held>) {
    if held.is_empty() {
        return;
    }
    let t0 = web_time::Instant::now();
    held.iter_mut().for_each(Held::tell);
    let ok = held.into_iter().fold(true, |ok, h| h.let_go() && ok);
    crate::diag::info("cloud: notebook released", &[("in_time", ok.into()), ("ms", crate::diag::since(t0))]);
}

fn no_status() -> SyncStatus {
    SyncStatus { state: SyncState::Connecting, conflicts: 0, notebooks: Default::default() }
}

impl Cloud {
    /// `data`: the data folder. Reads which account it has, if any; opens it in the background.
    pub fn new(data: PathBuf, cx: &mut Context<Self>) -> Self {
        let server = Server::load(&data);
        notebooks::clear_unfinished(&data);
        let notes = Notes::load(&data);
        let mut me = Self { data, wants_away: false, notes, deleting: None, rt: None, server, session: Session::None, engine: None, status: no_status(), climb: Default::default(), info: None, info_failed: None, open: None, held: None, others: Default::default(), boxes: Default::default(), typed: None, sharing: Default::default(), password_waits: false, generation: 0, _watch: None, _task: None };
        me.settings_watch(cx);
        match folio_sync::account::saved_account(&me.data) {
            Ok(Some((base, email))) => {
                // The account says which server it is on.
                if base != me.server.base() {
                    me.server = if base == folio_server() { Server::Folio } else { Server::Own(base) };
                }
                me.session = Session::Opening { email };
                me.resume(cx);
            }
            Ok(None) => {}
            Err(e) => crate::diag::warn("cloud: could not read which account this folder has", &[("error", crate::diag::err(&e))]),
        }
        me
    }

    fn resume(&mut self, cx: &mut Context<Self>) {
        let place = self.place();
        let t = self.run(async move { Account::resume_local(&place).await }, cx);
        self._task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| match r {
                Ok(Some(a)) => this.signed_in(a, cx),
                Ok(None) => this.session_ended(cx),
                Err(e) => {
                    crate::diag::error("cloud: could not open the account of this folder", &[("error", crate::diag::err(&e))]);
                    this.session_ended(cx);
                }
            })
            .ok();
        }));
    }

    fn runtime(&mut self) -> Result<Arc<Runtime>> {
        if let Some(rt) = &self.rt {
            return Ok(rt.clone());
        }
        #[cfg(not(target_arch = "wasm32"))]
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("folio-cloud").enable_all().build()?;
        #[cfg(target_arch = "wasm32")]
        let rt = Runtime;
        let rt = Arc::new(rt);
        self.rt = Some(rt.clone());
        Ok(rt)
    }

    /// Run a network call. Dropping the task cancels it.
    pub fn run<T: Send + 'static>(&mut self, f: impl Future<Output = Result<T>> + Send + 'static, cx: &mut Context<Self>) -> Task<Result<T>> {
        let rt = match self.runtime() {
            Ok(rt) => rt,
            Err(e) => {
                crate::diag::error("cloud: could not start the runtime", &[("error", crate::diag::err(&e))]);
                return Task::ready(Err(e));
            }
        };
        #[cfg(target_arch = "wasm32")]
        {
            let _ = rt;
            cx.background_spawn(f)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut j = Joined(rt.spawn(f));
            cx.background_spawn(async move { (&mut j.0).await.map_err(|e| anyhow!("the task stopped: {e}"))? })
        }
    }

    /// [`Cloud::run`] with the account; signed out it fails.
    pub fn with_account<T: Send + 'static, F: Future<Output = Result<T>> + Send + 'static>(&mut self, f: impl FnOnce(Arc<Account>) -> F, cx: &mut Context<Self>) -> Task<Result<T>> {
        match self.account() {
            Some(a) => self.run(f(a), cx),
            None => Task::ready(Err(anyhow!("no account"))),
        }
    }

    // ---------------------------------------------------------------- the account

    /// Where the account's keys live on this computer.
    pub fn place(&self) -> Place {
        Place::new(&self.data, folio_update::identity().bundle_id)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data
    }

    pub fn server(&self) -> &Server {
        &self.server
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn account(&self) -> Option<Arc<Account>> {
        match &self.session {
            Session::In(a) => Some(a.clone()),
            _ => None,
        }
    }

    /// Use another server. Only while signed out.
    pub fn set_server(&mut self, s: Server, cx: &mut Context<Self>) -> Result<()> {
        if !matches!(self.session, Session::None) {
            return Err(anyhow!("sign out first"));
        }
        s.save(&self.data)?;
        self.server = s;
        cx.emit(CloudEvent::Account);
        cx.notify();
        Ok(())
    }

    /// The account just created, signed in to, recovered or opened from this computer: start syncing.
    pub fn signed_in(&mut self, a: Account, cx: &mut Context<Self>) {
        let a = Arc::new(a);
        self.away_in(&a, cx);
        let mut cfg = a.engine_config();
        // The writer already waits after typing: the engine waits less before sending.
        cfg.batch_delay = Duration::from_millis(150);
        cfg.device_name = account_dialog::parts::device_label();
        let engine = match self.runtime() {
            Ok(rt) => {
                #[cfg(not(target_arch = "wasm32"))]
                let _in = rt.enter();
                Arc::new(a.start_engine(cfg))
            }
            Err(e) => {
                crate::diag::error("cloud: could not start the runtime", &[("error", crate::diag::err(&e))]);
                return;
            }
        };
        if self.notes.going.take().is_some() {
            self.notes.save(&self.data);
        }
        self.settings_in(&a);
        folio_quill::cloud::set_account(Some(a.clone()));
        self.session = Session::In(a);
        self.status = engine.status().borrow().clone();
        self.watch(&engine, cx);
        engine.set_open(None);
        self.engine = Some(engine);
        crate::diag::info("cloud: account open, engine started", &[]);
        self.attach_open(cx);
        self.follow_others(cx);
        self.refresh_info(cx);
        cx.emit(CloudEvent::Account);
        cx.notify();
    }

    fn session_ended(&mut self, cx: &mut Context<Self>) {
        let email = match &self.session {
            Session::None | Session::Ended { .. } => return,
            _ => self.email().unwrap_or_default(),
        };
        if let Some(ended) = &mut self.deleting {
            *ended = true;
            return;
        }
        crate::diag::warn("cloud: this device's session is over", &[]);
        let lost = self.unsent();
        self.stop_engine();
        self.away_out(lost);
        self.session = Session::Ended { email };
        self.no_ink(cx);
        cx.emit(CloudEvent::Account);
        cx.notify();
    }

    /// «Cerrar sesión»: the account's keys leave this computer; its notebooks stay and stop syncing.
    pub fn sign_out(&mut self, cx: &mut Context<Self>) -> Task<Result<()>> {
        self.stop_engine();
        self.discard_boxes(cx);
        self.settings_out(cx);
        let was = std::mem::replace(&mut self.session, Session::None);
        self.no_ink(cx);
        self.info = None;
        if self.notes.exported_ms.take().is_some() {
            self.notes.save(&self.data);
        }
        cx.emit(CloudEvent::Account);
        cx.notify();
        match was {
            Session::In(a) => {
                let t = self.run(async move { a.sign_out_shared().await }, cx);
                if !self.is_away() {
                    return t;
                }
                cx.spawn(async move |this, cx| {
                    let r = t.await;
                    this.update(cx, |this, _| this.away_out(false)).ok();
                    r
                })
            }
            _ => {
                let place = self.place();
                self.run(async move { folio_sync::account::forget(&place) }, cx)
            }
        }
    }

    /// What Quill Cloud offers this account, and its ink (`folio_quill::cloud`).
    pub fn refresh_ink(&mut self, cx: &mut Context<Self>) {
        if self.account().is_none() {
            return;
        }
        let t = self.run(folio_quill::cloud::refresh(), cx);
        cx.spawn(async move |_, cx| match t.await {
            Ok(true) => cx.update(Self::tell_quill),
            Ok(false) => {}
            Err(e) => crate::diag::info("cloud: could not read what Quill Cloud offers", &[("error", crate::diag::err(&e))]),
        })
        .detach();
    }

    fn no_ink(&self, cx: &mut Context<Self>) {
        folio_quill::cloud::set_account(None);
        cx.defer(Self::tell_quill);
    }

    fn tell_quill(cx: &mut gpui::App) {
        if let Some(q) = crate::quill::inline_view::hub(cx) {
            q.update(cx, |q, cx| q.cloud_came(cx));
        }
    }

    /// Delete the account, once its password is right. The answer is dealt with here even if the dialog that
    /// asked is closed meanwhile.
    pub fn delete_account(&mut self, password: zeroize::Zeroizing<String>, cx: &mut Context<Self>) -> Task<Result<()>> {
        self.deleting = Some(false);
        let t = self.with_account(
            |a| async move {
                a.confirm_password(password.as_bytes()).await?;
                a.delete().await
            },
            cx,
        );
        let (tx, rx) = futures::channel::oneshot::channel();
        cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| {
                let ended = this.deleting.take() == Some(true);
                match &r {
                    Ok(at_ms) => this.account_deleted(*at_ms, cx),
                    Err(_) if ended => this.session_ended(cx),
                    Err(_) => {}
                }
            })
            .ok();
            let _ = tx.send(r.map(|_| ()));
        })
        .detach();
        cx.background_spawn(async move { rx.await.unwrap_or_else(|_| Err(anyhow!("Folio is closing"))) })
    }

    /// It goes at `at_ms`: this computer forgets it, as when signing out, and remembers until then that it can
    /// be kept.
    fn account_deleted(&mut self, at_ms: i64, cx: &mut Context<Self>) {
        self.notes.going = self.email().map(|email| Going { email, at_ms });
        let t = self.sign_out(cx);
        cx.background_spawn(async move {
            if let Err(e) = t.await {
                crate::diag::warn("cloud: could not forget a deleted account", &[("error", crate::diag::err(&e))]);
            }
        })
        .detach();
        self.notes.save(&self.data);
        cx.emit(CloudEvent::Account);
    }

    /// The account deleted from here that can still be kept.
    pub fn going(&self) -> Option<&Going> {
        self.notes.going.as_ref().filter(|g| g.at_ms > crate::keys::now_ms())
    }

    /// The address of the account now (another device may have changed it since it was opened).
    pub fn email(&self) -> Option<String> {
        match &self.session {
            Session::In(a) => Some(self.info.as_ref().map_or_else(|| a.email.clone(), |i| i.email.clone())),
            Session::Opening { email } | Session::Ended { email } => Some(email.clone()),
            Session::None => None,
        }
    }

    /// What its owner is called.
    pub fn called(&self) -> Option<String> {
        self.info.as_ref().and_then(|i| i.name.clone()).or_else(|| self.email().map(|e| share::person(&e)))
    }

    /// The account moved to another address from this computer.
    pub(super) fn address_changed(&mut self, email: String, cx: &mut Context<Self>) {
        if let Some(i) = &mut self.info {
            i.email = email;
        }
        self.refresh_info(cx);
        cx.emit(CloudEvent::Account);
        cx.notify();
    }

    pub(super) fn awaited(&self) -> &std::collections::BTreeMap<Uuid, String> {
        &self.notes.awaited
    }

    /// `name`: `None`, it is here.
    pub(super) fn set_awaited(&mut self, notebook: Uuid, name: Option<String>) {
        match name {
            Some(n) => self.notes.awaited.insert(notebook, n),
            None => self.notes.awaited.remove(&notebook),
        };
        self.notes.save(&self.data);
    }

    pub fn exported_ms(&self) -> Option<i64> {
        self.notes.exported_ms
    }

    pub(super) fn exported_now(&mut self, cx: &mut Context<Self>) {
        self.notes.exported_ms = Some(crate::keys::now_ms());
        self.notes.save(&self.data);
        cx.notify();
    }

    pub(crate) fn engine(&self) -> Option<Arc<Engine>> {
        self.engine.clone()
    }

    /// Ask the server for the account's space and dates again.
    pub fn refresh_info(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.account() else { return };
        self.refresh_ink(cx);
        let read = async move {
            let i = a.info().await?;
            // Another device may have moved the account to another address.
            if let Err(e) = a.remember_email(&i.email) {
                crate::diag::warn("cloud: could not keep the account's address", &[("error", crate::diag::err(&e))]);
            }
            Ok(i)
        };
        let t = self.run(read, cx);
        cx.spawn(async move |this, cx| match t.await {
            Ok(i) => {
                this.update(cx, |this, cx| {
                    if i.recovery_ms.is_none() && this.info.as_ref().is_some_and(|b| b.recovery_ms.is_some()) {
                        cx.emit(CloudEvent::RecoveryKeyEnded);
                    }
                    this.info = Some(i);
                    this.info_failed = None;
                    cx.emit(CloudEvent::Account);
                    cx.notify();
                })
                .ok();
            }
            Err(e) => {
                crate::diag::info("cloud: could not read the account's details", &[("error", crate::diag::err(&e))]);
                this.update(cx, |this, cx| {
                    this.info_failed = Some(sync_dialog::error_text(&e));
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    // ---------------------------------------------------------------- the engine

    pub fn status(&self) -> &SyncStatus {
        &self.status
    }

    pub fn open_notebook(&self) -> Option<&OpenNotebook> {
        self.open.as_ref()
    }

    /// Whether what is written in the open notebook goes to other devices.
    pub fn syncs_open(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.cloud.is_some())
    }

    /// The open notebook in the cloud, and what is known of it.
    pub(super) fn open_status(&self) -> Option<(Uuid, Option<&folio_sync::NotebookStatus>)> {
        let id = self.open.as_ref()?.cloud?;
        Some((id, self.status().notebooks.get(&id)))
    }

    /// Say where this person is in the notebook to the others who have it open.
    pub(super) fn set_here(&self, notebook: Uuid, here: Option<folio_cloud_proto::presence::Here>) {
        if let Some(e) = &self.engine {
            e.set_here(notebook, here);
        }
    }

    /// «Sincronizar ahora» / «Reintentar».
    pub fn sync_now(&mut self, cx: &mut Context<Self>) {
        if let Some(e) = &self.engine {
            e.set_online(true);
            e.nudge();
        }
        self.deliver_now(cx);
        self.retry_open(cx);
    }

    /// Try again to give the open notebook to the engine, if it could not take it.
    fn retry_open(&mut self, cx: &mut Context<Self>) {
        if self.open.as_mut().is_some_and(|o| o.problem.take().is_some()) {
            self.attach_open(cx);
            cx.emit(CloudEvent::Status);
            cx.notify();
        }
    }

    /// Open the keys of the open notebook, which has its own password in the cloud, and start syncing it.
    pub fn unlock_open(&mut self, unlock: notebooks::NotebookUnlock, cx: &mut Context<Self>) -> Task<Result<()>> {
        let Some(id) = self.open.as_ref().and_then(|o| o.cloud) else { return Task::ready(Err(anyhow!("no synced notebook"))) };
        let by_key = matches!(unlock, notebooks::NotebookUnlock::Recovery { .. });
        let t = self.with_account(
            move |a| async move {
                let u = match &unlock {
                    notebooks::NotebookUnlock::Password(p) => folio_sync::Unlock::Password(p.as_bytes()),
                    notebooks::NotebookUnlock::Recovery { key, .. } => folio_sync::Unlock::Recovery(key),
                };
                a.access(id, Some(u)).await.map(|_| ())
            },
            cx,
        );
        let forgotten = by_key.then(|| self.open.as_ref().map(|o| o.db.clone())).flatten();
        cx.spawn(async move |this, cx| {
            t.await?;
            if let Some(db) = forgotten.filter(|db| crate::keys::is_encrypted(db)) {
                // Nobody knows the one it has there: the one it has here, when it is typed again.
                password::want(&db, password::Due::Change);
            }
            this.update(cx, |this, cx| this.retry_open(cx))
        })
    }

    fn stop_engine(&mut self) {
        self._watch = None;
        self.generation += 1;
        self.stop_others();
        self.stop_boxes();
        self.let_go();
        if let (Some(e), Some(rt)) = (self.engine.take(), &self.rt) {
            #[cfg(target_arch = "wasm32")]
            let ok = {
                rt.spawn(async move { e.shutdown().await });
                true
            };
            #[cfg(not(target_arch = "wasm32"))]
            let ok = rt.block_on(async { folio_sync::rt::timeout(Duration::from_secs(5), e.shutdown()).await.is_ok() });
            crate::diag::info("cloud: engine stopped", &[("in_time", ok.into())]);
        }
        self.status = no_status();
        if let Some(o) = &mut self.open {
            o.problem = None;
        }
    }

    /// Nobody has the open notebook's file for the engine when this returns.
    fn let_go(&mut self) {
        let_go_all(self.held.take().into_iter().collect());
    }

    /// Follow the engine's status and events until it stops.
    fn watch(&mut self, engine: &Engine, cx: &mut Context<Self>) {
        let mut status = engine.status();
        let events = engine.first_events();
        let pump = cx.spawn(async move |this, cx| live::pump(this, events, cx).await);
        self._watch = Some(cx.spawn(async move |this, cx| {
            let _pump = pump;
            while status.changed().await.is_ok() {
                let s = status.borrow_and_update().clone();
                let ok = this.update(cx, |this, cx| {
                    // Its event is missed if the server said so before anyone listened.
                    let over = matches!(s.state, SyncState::Error { problem: folio_sync::SyncProblem::SessionEnded, .. });
                    if matches!(s.state, SyncState::Error { .. })
                        && let Some(l) = crate::links::links(cx)
                    {
                        l.update(cx, |l, cx| l.trouble(folio_i18n::tr!("connect-say-sync-failed"), cx));
                    }
                    if this.status != s {
                        this.status = s;
                        let left = this.open.as_ref().and_then(|o| this.status.notebooks.get(&o.cloud?)).map_or(0, |n| n.pending_changes);
                        this.climb.now(left, web_time::Instant::now());
                        let p = this.open.as_ref().and_then(|o| this.status.notebooks.get(&o.cloud?)?.problem.clone());
                        if p == Some(folio_sync::SyncProblem::OpensAnotherWay) {
                            this.opens_another_way(cx);
                        }
                        cx.emit(CloudEvent::Status);
                        cx.notify();
                    }
                    if over {
                        this.session_ended(cx);
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        }));
    }

    pub(crate) fn on_event(&mut self, ev: SyncEvent, cx: &mut Context<Self>) {
        match ev {
            SyncEvent::Applied { .. } | SyncEvent::Attachments { .. } => {}
            SyncEvent::LinkRequested(r) => cx.emit(CloudEvent::LinkRequested(r)),
            SyncEvent::LinkEnded { link } => cx.emit(CloudEvent::LinkEnded(link)),
            SyncEvent::SettingsChanged { .. } => self.settings_sync(cx),
            SyncEvent::PasskeysChanged => cx.emit(CloudEvent::PasskeysChanged),
            SyncEvent::InvitesChanged => cx.emit(CloudEvent::Invites),
            SyncEvent::Presence { notebook, account, device, here } => cx.emit(CloudEvent::Presence { notebook, account, device, here }),
            SyncEvent::Versions { notebook } => {
                if self.open.as_ref().is_some_and(|o| o.cloud == Some(notebook)) {
                    cx.emit(CloudEvent::Versions);
                }
            }
            SyncEvent::SessionEnded => self.session_ended(cx),
        }
    }

    // ---------------------------------------------------------------- the open notebook

    /// The window has this notebook (opened or unlocked).
    pub fn opened(&mut self, db: PathBuf, cx: &mut Context<Self>) {
        self.release();
        self.password_waits = false;
        self.typed = self.typed.take().filter(|t| t.is_of(&db));
        let changed = self.opened_among_others(&db);
        self.open = Some(OpenNotebook { db, cloud: None, problem: None });
        self.attach_open(cx);
        if changed {
            cx.emit(CloudEvent::Applied(live::Pending { all: true, ..Default::default() }));
        }
    }

    /// Let go of the open notebook's file (closing, switching, locking, converting). When this returns the
    /// engine has no connection to it. It does not wait for the network.
    pub fn release(&mut self) {
        self.generation += 1;
        if let Some(o) = self.open.take() {
            // Whoever asked has it for itself until a notebook opens.
            self.reserve(&o.db);
            if let Some(e) = &self.engine {
                e.set_open(None);
            }
        }
        self.let_go();
    }

    /// The server could not be reached when the notebook opened: the engine does not have it, so nobody else
    /// would try again.
    fn retry_later(&mut self, cx: &mut Context<Self>) {
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(20)).await;
            this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.retry_open(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn attach_open(&mut self, cx: &mut Context<Self>) {
        self.let_go();
        let Some(db) = self.open.as_ref().map(|o| o.db.clone()) else { return };
        let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
        let with = self.account().zip(self.engine.clone());
        self.held = Some(match (with, self.rt.clone()) {
            (Some((account, engine)), Some(rt)) => start_hold(&rt, account, engine, db.clone(), self.typed.clone().filter(|t| t.is_of(&db)), tell),
            // Signed out: only whether it is one of the cloud's. The runtime is not started for that.
            _ => {
                let (closed, done) = crate::threads::channel::<()>();
                let given_up = Arc::new(AtomicBool::new(false));
                let open = opener(db, None, given_up.clone());
                cx.background_spawn(async move {
                    match open() {
                        Ok(Some((id, s))) => {
                            drop(s);
                            let _ = tell.send(Told::Linked(id));
                        }
                        Ok(None) => {}
                        Err(e) => crate::diag::error("cloud: could not open the notebook to sync it", &[("error", crate::diag::err(&e))]),
                    }
                    drop(closed);
                })
                .detach();
                Held { given_up, stop: None, done }
            }
        });
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            while let Some(t) = told.recv().await {
                let ok = this.update(cx, |this, cx| {
                    if this.generation == generation {
                        this.told(t, cx);
                    }
                    this.generation == generation
                });
                if !ok.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    fn told(&mut self, t: Told, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else { return };
        match t {
            Told::Linked(id) => {
                o.cloud = Some(id);
                o.problem = None;
                if let Some(e) = &self.engine {
                    e.set_open(Some(id));
                }
            }
            Told::Attached => {}
            Told::Password(s) => return self.settled(s, cx),
            Told::Failed(e) => {
                crate::diag::warn("cloud: the open notebook could not start syncing", &[("error", crate::diag::err(&e))]);
                let offline = sync_dialog::is_offline(&e);
                let locked = e.downcast_ref() == Some(&folio_sync::AccountError::NeedsNotebookPassword);
                o.problem = Some(Arc::new(e));
                if locked {
                    self.open_once_unlocked(cx);
                }
                if offline {
                    self.retry_later(cx);
                }
            }
        }
        cx.emit(CloudEvent::Status);
        cx.notify();
    }
}

impl Drop for Cloud {
    fn drop(&mut self) {
        // Closing Folio does not wait for a call the server has not answered.
        if let Some(rt) = self.rt.take().and_then(Arc::into_inner) {
            #[cfg(not(target_arch = "wasm32"))]
            rt.shutdown_background();
            #[cfg(target_arch = "wasm32")]
            drop(rt);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_store::{StoreOptions, Synchronous};

    /// Closing a notebook while its attach waits for the server: the file is free at once, and the next opening is
    /// not disturbed by the first.
    #[test]
    fn letting_go_of_a_notebook_frees_its_file_at_once() {
        let dir = tempfile::TempDir::new().unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let place = Place { data_dir: dir.path().into(), secrets: Arc::new(folio_sync::secrets::FileSecrets::in_data_dir(dir.path())) };
        let device = Arc::new(folio_sync::Device::load_or_create(Box::new(folio_sync::FileKeyStore::in_data_dir(&place.data_dir))).unwrap());
        let (acc, nb) = (Uuid::new_v4(), Uuid::new_v4());
        let hub = folio_sync::MemoryHub::new();
        hub.set_online(false);
        let engine = Arc::new({
            let _in = rt.enter();
            Engine::start(hub.transport(acc), device, folio_sync::EngineConfig::new(acc, ""))
        });
        let db = dir.path().join("a.db");
        let opts = || StoreOptions { synchronous: Synchronous::Off, ..Default::default() };
        Store::create(&db, opts()).unwrap().kv_set("local.sync.notebook", nb.to_string().as_bytes()).unwrap();
        let start = |slow: bool| {
            let (stop, stopped) = tokio::sync::oneshot::channel();
            let (closed, done) = crate::threads::channel::<()>();
            let (tell, told) = tokio::sync::mpsc::unbounded_channel();
            let given_up = Arc::new(AtomicBool::new(false));
            let (e, ticket, db) = (engine.clone(), engine.ticket(), db.clone());
            rt.spawn(async move {
                let e2 = e.clone();
                let attach = |store: Arc<Mutex<Store>>| async move {
                    // Somebody reading the store on another thread when it is given up.
                    let s2 = store.clone();
                    folio_sync::rt::spawn_blocking(move || {
                        std::thread::sleep(Duration::from_millis(50));
                        drop(s2);
                    });
                    if slow {
                        std::future::pending::<()>().await;
                    }
                    let id = folio_cloud_proto::account::Identity::generate();
                    let access = folio_sync::NotebookAccess {
                        account: acc,
                        recipient: Arc::new(folio_cloud_proto::crypto::X25519Pair::from_secret(id.x25519.secret()).unwrap()),
                        kind: folio_cloud_proto::roster::Recipient::Identity,
                        identity_ed25519: id.ed25519.public(),
                    };
                    e2.attach_as(ticket, folio_sync::NotebookSync { notebook: nb, access, store }).await
                };
                hold(e, ticket, move || Ok(Some((nb, Store::open(&db, opts())?))), attach, tell, stopped).await;
                drop(closed);
            });
            (Held { given_up, stop: Some(stop), done }, told)
        };
        let moved = dir.path().join("b.db");
        for slow in [true, false, true, false] {
            let (h, mut told) = start(slow);
            assert!(matches!(told.blocking_recv(), Some(Told::Linked(id)) if id == nb));
            if !slow {
                assert!(matches!(told.blocking_recv(), Some(Told::Attached)));
                assert!(engine.status().borrow().notebooks.contains_key(&nb));
            }
            let t0 = web_time::Instant::now();
            assert!(h.let_go());
            assert!(t0.elapsed() < Duration::from_millis(400), "{:?}", t0.elapsed());
            assert!(engine.status().borrow().notebooks.is_empty());
            // On Windows this fails while anyone has it open.
            folio_store::fs::rename(&db, &moved).unwrap();
            folio_store::fs::rename(&moved, &db).unwrap();
        }
        rt.block_on(engine.shutdown());
    }

    #[test]
    fn nightly_never_reaches_the_released_server() {
        use folio_update::Edition;
        assert_eq!(server_for(Edition::Main), RELEASE_SERVER);
        for e in [Edition::Nightly, Edition::Dev] {
            assert_ne!(server_for(e), RELEASE_SERVER);
            for typed in ["api.folio.com.es", "https://API.folio.com.es/", "https://api.folio.com.es.", "api.folio.com.es:443", "api.folio.com.es#ABCD-EFGH-JKLM-NPQR"] {
                assert!(other_builds(&folio_sync::find::base_of(typed).unwrap(), server_for(e)), "{typed}");
            }
            assert!(!other_builds(server_for(e), server_for(e)));
        }
        assert!(other_builds(TEST_SERVER, RELEASE_SERVER));
        assert!(!other_builds("https://cloud.example.com", TEST_SERVER));
    }

    #[test]
    fn the_server_is_remembered() {
        let d = tempfile::TempDir::new().unwrap();
        assert_eq!(Server::load(d.path()), Server::Folio);
        let own = Server::Own("https://cloud.example.com".into());
        own.save(d.path()).unwrap();
        assert_eq!(Server::load(d.path()), own);
        Server::Folio.save(d.path()).unwrap();
        assert_eq!(Server::load(d.path()), Server::Folio);
    }
}
