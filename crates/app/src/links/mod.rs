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

use folio_connect::sync::{self, Pass};
use folio_connect::{Error, Login, Service, linked};
use folio_i18n::tr;
use folio_interop::kanban;
use folio_secrets::{Place, SecretStore};
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global, Task};
use serde_json::{Value, json};
use web_time::Duration;
use zeroize::Zeroizing;

use crate::clock::Clock;
use crate::diag;
use crate::writer::WriterHandle;

/// Fields of `settings.notebook`: `link.<id>` and `chan.<id>`.
pub const CONN: &str = "link.";
pub const CHANNEL: &str = "chan.";

const SETTLE: Duration = Duration::from_millis(2500);
const TICK: Duration = Duration::from_secs(20);
const EVERY_MS: i64 = 3 * 60_000;
/// After a change here: the person may still be at it.
const CALM: Duration = Duration::from_secs(4);

fn now_ms() -> i64 {
    Clock::now().now_ms
}

/// One of the person's connections.
#[derive(Clone, Debug, PartialEq)]
pub struct Conn {
    pub id: String,
    pub service: Service,
    /// Who the key says it is.
    pub name: String,
    pub base: String,
    pub user: String,
}

impl Conn {
    fn of(id: String, v: &Value) -> Option<Self> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Some(Self { id, service: Service::parse(&s("service"))?, name: s("name"), base: s("base"), user: s("user") })
    }

    fn to_json(&self) -> Value {
        json!({"service": self.service.id(), "name": self.name, "base": self.base, "user": self.user})
    }

    pub fn login(&self, secret: Zeroizing<String>) -> Login {
        Login { service: self.service, base: self.base.clone(), user: self.user.clone(), secret }
    }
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

fn secret_key(id: &str) -> String {
    format!("connect/{id}")
}

impl Ctx {
    fn stores(&self) -> impl Iterator<Item = Arc<dyn SecretStore>> + '_ {
        PLACES.into_iter().filter(|p| *p != Place::Notebook || self.encrypted).map(|p| crate::acct_secrets::store_for(p, &self.db, &self.writer))
    }

    /// The key of a connection or a channel on this device. Blocking.
    pub fn secret(&self, id: &str) -> Option<Zeroizing<String>> {
        let key = secret_key(id);
        self.stores().find_map(|s| s.get(&key).ok().flatten()).and_then(|b| String::from_utf8(b.to_vec()).ok().map(Zeroizing::new))
    }

    pub fn keep_secret(&self, id: &str, secret: &str) -> Result<(), String> {
        let place = crate::acct_secrets::best_place(self.encrypted);
        self.forget_secret(id);
        crate::acct_secrets::store_for(place, &self.db, &self.writer).put(&secret_key(id), secret.as_bytes()).map_err(|e| e.message)
    }

    pub fn forget_secret(&self, id: &str) {
        for s in self.stores() {
            let _ = s.delete(&secret_key(id));
        }
    }
}

/// How the sync of a board is going, for its pill.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub running: bool,
    /// When it last went well.
    pub at: Option<i64>,
    pub error: Option<String>,
    next: i64,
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

enum Fail {
    /// The key is not on this device.
    NoKey,
    Service(Error),
    Here(String),
}

impl From<Error> for Fail {
    fn from(e: Error) -> Self {
        Fail::Service(e)
    }
}

const WAIT: Duration = Duration::from_secs(30);

fn job<T: Send + 'static>(ctx: &Ctx, name: &'static str, f: impl FnOnce(&mut folio_store::Store) -> anyhow::Result<T> + Send + 'static) -> Result<T, Fail> {
    match ctx.writer.run_job(name, f).recv_timeout(WAIT) {
        Ok(r) => r.map_err(Fail::Here),
        Err(_) => Err(Fail::Here("timeout".into())),
    }
}

/// One pass over one board: read, ask, send, and write what came. Blocking.
fn pass(ctx: &Ctx, page: &str, board: &str, conn: &Conn, stop: &AtomicBool) -> Result<sync::Done, Fail> {
    let login = conn.login(ctx.secret(&conn.id).ok_or(Fail::NoKey)?);
    let tracker = folio_connect::tracker::of(&login);
    let p = page.to_string();
    let blocks = job(ctx, "links: read", move |s| s.load_blocks(&p))?;
    let done = Pass {
        blocks: &blocks,
        board,
        tracker: &*tracker,
        me: &crate::meetings_glue::this_device(),
        now: now_ms(),
        new_id: &|| crate::ids::new_block_id(page),
        stop: &|| stop.load(Ordering::Relaxed),
    }
    .run()?;
    if done.is_empty() || stop.load(Ordering::Relaxed) {
        return Ok(done);
    }
    let (p, b) = (page.to_string(), board.to_string());
    let (edits, adds, drops) = (done.edits.clone(), done.adds.clone(), done.drops.clone());
    job(ctx, "links: write", move |s| {
        for (id, base, text) in &edits {
            s.edit_block_text(&p, id, base, text)?;
        }
        // After the last task, or after the board.
        let now = s.load_blocks(&p)?;
        let at = now.iter().rposition(|x| x.kind == "task" && x.depth == 0).or_else(|| now.iter().position(|x| x.id == b));
        let mut prev = at.map(|i| now[i + 1..].iter().take_while(|x| x.depth > now[i].depth).last().unwrap_or(&now[i]).id.clone());
        for a in &adds {
            s.insert_block(&p, prev.as_deref(), None, a)?;
            prev = Some(a.id.clone());
        }
        for id in &drops {
            s.delete_block(&p, id)?;
        }
        Ok(())
    })?;
    Ok(done)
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
                    let s = crate::opener::open_reader(&ctx.db)?;
                    if !s.may(folio_store::Action::Edit) {
                        return Ok(Vec::new());
                    }
                    let mut out = Vec::new();
                    for (page, board, text) in s.linked_boards()? {
                        let Some(link) = linked::link(&text) else { continue };
                        let Some(conn) = mine.iter().find(|c| c.id == link.conn).cloned() else { continue };
                        let now = waiting && sync::waiting(&s.load_blocks(&page)?, &link, &kanban::parse_config(&text).columns);
                        out.push((page, board, conn, now));
                    }
                    anyhow::Ok(out)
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
                this.boards.retain(|k, _| found.iter().any(|(p, b, ..)| (p, b) == (&k.0, &k.1)));
                let now = now_ms();
                for (page, board, conn, soon) in found {
                    let st = this.status(&page, &board);
                    // (a busy service is left alone, whatever was changed here)
                    if now >= st.next || soon && st.error.is_none() {
                        this.run(page, board, conn, false, cx);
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
            let r = cx.background_spawn(async move { pass(&ctx, &p, &b, &conn, &halt) }).await;
            this.update(cx, |this, cx| {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let now = now_ms();
                let st = this.boards.entry(key.clone()).or_default();
                st.running = false;
                let took = started.elapsed().as_millis() as u64;
                let problem = match &r {
                    Ok(d) => {
                        diag::info(
                            "links: board synced",
                            &[
                                ("service", diag::Value::Word(service.id())),
                                ("came", d.came.into()),
                                ("changed", d.changed.into()),
                                ("sent", d.sent.into()),
                                ("clashes", d.clashes.into()),
                                ("not_sent", d.failed.is_some().into()),
                                ("ms", took.into()),
                            ],
                        );
                        st.at = Some(now);
                        st.next = now + if d.again { 5_000 } else { EVERY_MS };
                        d.failed.as_ref().map(|e| (e.message(), e.to_string()))
                    }
                    Err(f) => {
                        let (wait, message, why) = match f {
                            Fail::NoKey => (EVERY_MS * 10, tr!("connect-no-key", name = service.name()), "no key here".to_string()),
                            Fail::Service(Error::Busy(s)) => ((*s as i64 * 1000).max(EVERY_MS), Error::Busy(*s).message(), "rate limited".into()),
                            Fail::Service(e) => (if *e == Error::Key { EVERY_MS * 10 } else { EVERY_MS }, e.message(), e.to_string()),
                            Fail::Here(e) => (EVERY_MS, tr!("connect-err-here"), e.clone()),
                        };
                        st.next = now + wait;
                        Some((message, why))
                    }
                };
                if let Some((_, why)) = &problem {
                    diag::warn("links: sync problem", &[("service", diag::Value::Word(service.id())), ("error", diag::text(why)), ("ms", took.into())]);
                }
                let message = problem.map(|p| p.0);
                st.error = message.clone();
                if let Ok(d) = &r {
                    if !d.is_empty() {
                        cx.emit(LinksEvent::Wrote { page: key.0.clone() });
                    }
                    if by_hand && message.is_none() {
                        cx.emit(LinksEvent::Report { ok: true, message: tr!("connect-synced", came = d.came, changed = d.changed + d.sent) });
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
