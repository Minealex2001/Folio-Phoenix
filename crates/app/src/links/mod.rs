//! Tasks kept in step with Jira, GitHub, GitLab, Trello and YouTrack, and notices to a Slack, Teams or Discord
//! channel (`folio-connect` talks to them). Mockup: `crates/ui/mockup/conectar/`.
//!
//! - A connection and a channel are of one person in one notebook (`settings.notebook`, a field each). The key is
//!   only in this device's keyring, or in the encrypted notebook: another device asks for it again.
//! - A board says what it is linked to in its own block, so whoever shares the notebook sees the cards; only the
//!   owner of the connection keeps them in step.
//! - [`Links`] lives while a notebook is open: every few minutes, and a few seconds after a change here.
//!
//! `board.rs`: «Traer tareas de…» and the pill. `cards.rs`: Ajustes › Integraciones. `notices.rs`: the channels.

pub mod apps;
pub mod board;
pub mod cards;
pub mod notices;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use folio_connect::desk::{self, Conn, Status};
pub use folio_connect::desk::{CHANNEL, CONN};
use folio_secrets::{Place, SecretStore};
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global, Task};
use web_time::Duration;
use zeroize::Zeroizing;

use crate::clock::Clock;
use crate::diag;
use crate::writer::WriterHandle;

const SETTLE: Duration = Duration::from_millis(2500);
const TICK: Duration = Duration::from_secs(20);
/// After a change here: the person may still be at it.
const CALM: Duration = Duration::from_secs(4);

fn now_ms() -> i64 {
    Clock::now().now_ms
}

pub fn conns() -> Vec<Conn> {
    crate::notebook_prefs::own(CONN).into_iter().filter_map(|(id, v)| Conn::of(id, &v)).collect()
}

pub fn conn(id: &str) -> Option<Conn> {
    conns().into_iter().find(|c| c.id == id)
}

/// The open notebook, for the background.
#[derive(Clone)]
pub struct Ctx {
    pub db: PathBuf,
    pub writer: WriterHandle,
    pub encrypted: bool,
}

const PLACES: [Place; 3] = [Place::Session, Place::Keyring, Place::Notebook];

impl Ctx {
    fn stores(&self) -> impl Iterator<Item = Arc<dyn SecretStore>> + '_ {
        PLACES.into_iter().filter(|p| *p != Place::Notebook || self.encrypted).map(|p| crate::acct_secrets::store_for(p, &self.db, &self.writer))
    }

    /// The key of a connection or a channel on this device. Blocking.
    fn key_of(&self, id: &str) -> Option<Zeroizing<String>> {
        let key = desk::secret_key(id);
        self.stores().find_map(|s| s.get(&key).ok().flatten()).and_then(|b| String::from_utf8(b.to_vec()).ok().map(Zeroizing::new))
    }

    fn keep_key(&self, id: &str, secret: &str) -> Result<(), String> {
        let place = crate::acct_secrets::best_place(self.encrypted);
        self.forget_secret(id);
        crate::acct_secrets::store_for(place, &self.db, &self.writer).put(&desk::secret_key(id), secret.as_bytes()).map_err(|e| e.message)
    }

    pub fn forget_secret(&self, id: &str) {
        for s in self.stores() {
            let _ = s.delete(&desk::secret_key(id));
        }
    }
}

pub enum LinksEvent {
    /// The page was written from outside.
    Wrote { page: String },
    Report { ok: bool, message: String },
}

type Key = (String, String);

pub struct Links {
    ctx: Option<Ctx>,
    /// Told to every pass that is running: its notebook closed.
    stop: Arc<AtomicBool>,
    boards: HashMap<Key, Status>,
    calm: Option<Task<()>>,
    _loop: Option<Task<()>>,
    pub(crate) channels: notices::Channels,
}

impl EventEmitter<LinksEvent> for Links {}

struct Held(Entity<Links>);
impl Global for Held {}

/// The one of the app: the boards look at it.
pub fn links(cx: &App) -> Option<Entity<Links>> {
    cx.try_global::<Held>().map(|h| h.0.clone())
}

const WAIT: Duration = Duration::from_secs(30);

impl desk::Room for Ctx {
    fn read(&self) -> anyhow::Result<folio_store::Store> {
        crate::opener::open_reader(&self.db)
    }
    fn write(&self, name: &'static str, f: Box<dyn FnOnce(&mut folio_store::Store) -> anyhow::Result<()> + Send>) -> Result<(), String> {
        self.writer.run_job(name, f).recv_timeout(WAIT).unwrap_or_else(|_| Err("timeout".into()))
    }
    fn secret(&self, id: &str) -> Option<Zeroizing<String>> {
        self.key_of(id)
    }
    fn keep_secret(&self, id: &str, secret: &str) -> Result<(), String> {
        self.keep_key(id, secret)
    }
    fn device(&self) -> String {
        crate::meetings_glue::this_device()
    }
    fn new_block_id(&self, page: &str) -> String {
        crate::ids::new_block_id(page)
    }
}

impl Links {
    pub fn new(cx: &mut App) -> Entity<Self> {
        let me = cx.new(|_| Self { ctx: None, stop: Arc::default(), boards: HashMap::new(), calm: None, _loop: None, channels: Default::default() });
        cx.set_global(Held(me.clone()));
        me
    }

    pub fn start(&mut self, ctx: Ctx, cx: &mut Context<Self>) {
        self.stop(cx);
        // A browser does not let a page talk to them.
        if cfg!(target_arch = "wasm32") {
            return;
        }
        self.ctx = Some(ctx);
        self._loop = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            loop {
                if this.update(cx, |this, cx| this.look(false, cx)).is_err() {
                    break;
                }
                cx.background_executor().timer(TICK).await;
            }
        }));
    }

    /// The notebook closed or locked.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.stop.store(true, Ordering::Relaxed);
        self.stop = Arc::default();
        self.ctx = None;
        self._loop = None;
        self.calm = None;
        self.boards.clear();
        self.channels = Default::default();
        cx.notify();
    }

    pub fn status(&self, page: &str, board: &str) -> Status {
        self.boards.get(&(page.to_string(), board.to_string())).cloned().unwrap_or_default()
    }

    /// The notebook changed: what is waiting to be sent goes soon.
    pub fn changed(&mut self, cx: &mut Context<Self>) {
        if self.ctx.is_none() {
            return;
        }
        self.calm = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CALM).await;
            this.update(cx, |this, cx| this.look(true, cx)).ok();
        }));
    }

    /// The boards whose time has come (`waiting`: also those with something to send), and the channels.
    fn look(&mut self, waiting: bool, cx: &mut Context<Self>) {
        self.look_channels(cx);
        let Some(ctx) = self.ctx.clone() else { return };
        let mine = conns();
        if mine.is_empty() {
            return;
        }
        let stop = self.stop.clone();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move {
                    desk::boards(&ctx, &mine, waiting)
                })
                .await;
            this.update(cx, |this, cx| {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let found = match found {
                    Ok(f) => f,
                    Err(e) => return diag::warn("links: could not look for linked boards", &[("error", diag::err(&e))]),
                };
                this.boards.retain(|k, _| found.iter().any(|b| (&b.page, &b.board) == (&k.0, &k.1)));
                let now = now_ms();
                for b in found {
                    if this.status(&b.page, &b.board).due(now, b.waiting) {
                        this.run(b.page, b.board, b.conn, false, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Now, asked by hand.
    pub fn sync_now(&mut self, page: &str, board: &str, conn_id: &str, cx: &mut Context<Self>) {
        if let Some(c) = conn(conn_id) {
            self.run(page.into(), board.into(), c, true, cx);
        }
    }

    fn run(&mut self, page: String, board: String, conn: Conn, by_hand: bool, cx: &mut Context<Self>) {
        let Some(ctx) = self.ctx.clone() else { return };
        let key = (page.clone(), board.clone());
        let st = self.boards.entry(key.clone()).or_default();
        if std::mem::replace(&mut st.running, true) {
            return;
        }
        cx.notify();
        let stop = self.stop.clone();
        cx.spawn(async move |this, cx| {
            let started = web_time::Instant::now();
            let (service, halt) = (conn.service, stop.clone());
            let (p, b) = key.clone();
            let r = cx.background_spawn(async move { desk::pass(&ctx, &p, &b, &conn, now_ms(), &halt) }).await;
            this.update(cx, |this, cx| {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let now = now_ms();
                let st = this.boards.entry(key.clone()).or_default();
                st.ended(&r, service, now, started.elapsed().as_millis() as u64);
                let message = st.error.clone();
                if let Ok(d) = &r {
                    if !d.is_empty() {
                        cx.emit(LinksEvent::Wrote { page: key.0.clone() });
                    }
                    if by_hand && message.is_none() {
                        cx.emit(LinksEvent::Report { ok: true, message: desk::said(d) });
                    }
                }
                if let Some(m) = message.filter(|_| by_hand) {
                    cx.emit(LinksEvent::Report { ok: false, message: m });
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl crate::app::FolioApp {
    pub(crate) fn on_links(&mut self, ev: &LinksEvent, cx: &mut Context<Self>) {
        match ev {
            LinksEvent::Wrote { page } => {
                self.screens_dirty(cx);
                crate::page_embed::page_changed(page, None, cx);
                if self.page.read(cx).page_id() == Some(page.as_str()) {
                    self.page.update(cx, |p, cx| p.live_refresh(cx));
                }
            }
            LinksEvent::Report { ok: true, message } => self.toast_info(message.clone(), cx),
            LinksEvent::Report { ok: false, message } => self.toast_error(message.clone(), cx),
        }
    }
}
