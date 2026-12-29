//! The single writer: one thread owns the notebook's `Store` connection and
//! executes every change in order, off the UI thread.
//!
//! Guarantees (all covered by tests below):
//!
//! * **Order.** Changes are executed in the order they were sent. Typing is
//!   coalesced: a pending text change for a block is replaced by a newer one
//!   (debounce 300 ms after the last keystroke, never later than 2 s after the
//!   first; 200 and 500 ms in a notebook that syncs), but any other kind of
//!   change ends the typing run and makes pending text changes due immediately,
//!   so structure never overtakes text.
//! * **Durability.** Each executed change is one SQLite transaction on a
//!   connection with `synchronous = FULL`: once the writer has *acknowledged*
//!   a change (`flush`/`shutdown` returned, or `state()` says `Saved` after it
//!   was sent) it survives a crash or power cut.
//! * **Atomicity.** A change is applied completely or not at all; killing the
//!   writer at any moment (`abort`, or the process dying) leaves a consistent
//!   store that holds every acknowledged change and a prefix of the rest.
//! * **Clean exit.** Dropping the last handle, or `shutdown`, first writes
//!   everything still queued.
//! * **Errors never crash the app.** A failing change is retried a few times,
//!   then dropped and reported through `state()`; later changes still run.

use std::collections::{BTreeSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::thread::JoinHandle;
use web_time::{Duration, Instant};

use anyhow::Result;
use folio_core::PageMeta;
use folio_store::{Store, StoreOptions, Synchronous};

use crate::threads::{Receiver, channel};

use crate::edit::{BlockOp, apply};
use folio_store::maintenance::{MaintenanceConfig, Runner};

#[derive(Clone, Debug)]
pub struct WriterOptions {
    pub debounce: Duration,
    pub max_delay: Duration,
    /// The same two while others see what is written as it is written ([`WriterHandle::set_live`]).
    pub live: (Duration, Duration),
    pub synchronous: Synchronous,
    pub actor: String,
    pub retries: u32,
    pub retry_delay: Duration,
    /// Automatic snapshots, pruning, trash purge and attachment GC (see `folio_store::maintenance`).
    pub maintenance: MaintenanceConfig,
}

impl Default for WriterOptions {
    fn default() -> Self {
        Self {
            debounce: Duration::from_millis(300),
            max_delay: Duration::from_secs(2),
            live: (Duration::from_millis(200), Duration::from_millis(500)),
            synchronous: Synchronous::Full,
            actor: "folio-app".into(),
            retries: 3,
            retry_delay: Duration::from_millis(250),
            maintenance: MaintenanceConfig::default(),
        }
    }
}

/// What the status line shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveState {
    Saved,
    /// Changes are queued (typing is waiting out its debounce).
    Unsaved(u64),
    /// A commit is running right now.
    Saving,
    /// Some change could not be written (the message is the last error).
    Error(String),
}

#[derive(Clone, Copy, Debug)]
pub struct LatencyStats {
    pub n: usize,
    pub min_ms: f64,
    pub median_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
}

#[derive(Default)]
struct Shared {
    sent: AtomicU64,
    /// Changes finished: committed, merged into another one, or given up.
    done: AtomicU64,
    inflight: AtomicBool,
    /// The notebook syncs.
    live: AtomicBool,
    errors: AtomicU64,
    /// Changes that addressed a block that no longer exists (should stay 0).
    misses: AtomicU64,
    /// Blocks (page, id) typed in after another device deleted them: the open page puts them back.
    lost: Mutex<Vec<(String, String)>>,
    /// Pages changed because a synced block was written in another one.
    synced: Mutex<BTreeSet<String>>,
    last_error: Mutex<Option<String>>,
    /// Latest failure of the automatic maintenance (shown in the status bar; never blocks saving).
    maint_error: Mutex<Option<String>>,
    latencies_us: Mutex<Vec<u32>>,
}

enum Cmd {
    Ops { page: String, ops: Vec<BlockOp> },
    Title { page: String, title: String },
    CreatePage { parent: Option<String>, title: String, reply: Sender<Result<PageMeta, String>> },
    Trash { page: String, reply: Sender<Result<Vec<String>, String>> },
    RepairIds { page: String, reply: Sender<Result<usize, String>> },
    /// Run store code on the writer thread (it writes its own reply). `now`: straight away, without
    /// waiting for queued edits and without ending a typing run (picture reads); otherwise in order.
    Job { name: &'static str, run: Box<dyn FnOnce(&mut Store) + Send>, now: bool },
    /// The page is no longer shown: make it durable and snapshot it if it changed.
    PageClosed(String),
    Flush(Sender<()>),
    Stop(Sender<()>),
    /// Test hook: die without writing anything else (a crash).
    #[cfg(test)]
    Abort,
}

enum Kind {
    Block { page: String, op: BlockOp },
    Title { page: String, title: String },
    CreatePage { parent: Option<String>, title: String, reply: Sender<Result<PageMeta, String>> },
    Trash { page: String, reply: Sender<Result<Vec<String>, String>> },
    RepairIds { page: String, reply: Sender<Result<usize, String>> },
    Job { name: &'static str, run: Box<dyn FnOnce(&mut Store) + Send> },
}

struct Item {
    kind: Kind,
    first: Instant,
    last: Instant,
    force: bool,
}

impl Item {
    fn new(kind: Kind) -> Self {
        let now = Instant::now();
        Item { kind, first: now, last: now, force: false }
    }

    fn coalescible(&self) -> bool {
        matches!(self.kind, Kind::Title { .. } | Kind::Block { op: BlockOp::Text { .. }, .. })
    }

    fn deadline(&self, o: &WriterOptions, live: bool) -> Instant {
        if self.force || !self.coalescible() {
            self.first
        } else {
            let (quiet, most) = if live { o.live } else { (o.debounce, o.max_delay) };
            (self.last + quiet).min(self.first + most)
        }
    }
}

struct Inner {
    tx: Sender<Cmd>,
    shared: Arc<Shared>,
    #[cfg(not(target_arch = "wasm32"))]
    join: Mutex<Option<JoinHandle<()>>>,
    #[cfg(target_arch = "wasm32")]
    turns: Arc<Mutex<Option<Turns>>>,
    stopped: AtomicBool,
}

/// Every writer still running, for [`emergency_flush`] (weak: this list never keeps one alive).
fn live_writers() -> &'static Mutex<Vec<std::sync::Weak<Inner>>> {
    static L: std::sync::OnceLock<Mutex<Vec<std::sync::Weak<Inner>>>> = std::sync::OnceLock::new();
    L.get_or_init(Default::default)
}

/// The panic hook calls this: every running writer writes what it has queued (typing still waiting out
/// its debounce included) before the process goes away. True when all of them answered within `timeout`.
/// Must not be called from a writer thread (it would wait for itself).
pub fn emergency_flush(timeout: Duration) -> bool {
    let writers: Vec<Arc<Inner>> = match live_writers().try_lock() {
        Ok(l) => l.iter().filter_map(|w| w.upgrade()).collect(),
        Err(_) => return false,
    };
    let deadline = Instant::now() + timeout;
    let mut ok = true;
    for inner in writers {
        if inner.stopped.load(Ordering::SeqCst) {
            continue;
        }
        let (reply, rx) = channel();
        if !inner.tell(Cmd::Flush(reply)) {
            continue;
        }
        ok &= rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).is_ok();
    }
    ok
}

/// Cloneable handle to the writer thread.
#[derive(Clone)]
pub struct WriterHandle {
    inner: Arc<Inner>,
}

impl WriterHandle {
    /// Whether both handles talk to the same writer thread (a notebook locked and unlocked gets a new one).
    pub fn same(&self, other: &WriterHandle) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }

    /// Open the store at `path` (it must exist) and start the writer thread.
    pub fn spawn(path: &Path, opts: WriterOptions) -> Result<Self> {
        // With the remembered key for an unlocked encrypted notebook, a plain open otherwise.
        let store = crate::keys::open_store(
            path,
            StoreOptions { synchronous: opts.synchronous, actor: opts.actor.clone(), cache_kib: 16 * 1024, ..Default::default() },
        )?;
        let (tx, rx) = channel();
        let shared = Arc::new(Shared::default());
        let work = Work::new(store, shared.clone(), opts);
        #[cfg(not(target_arch = "wasm32"))]
        let join = Mutex::new(Some(std::thread::Builder::new().name("folio-writer".into()).spawn(move || run(rx, work))?));
        let inner = Arc::new(Inner {
            tx,
            shared,
            #[cfg(not(target_arch = "wasm32"))]
            join,
            #[cfg(target_arch = "wasm32")]
            turns: Arc::new(Mutex::new(Some(Turns { rx, work, alarm: None }))),
            stopped: AtomicBool::new(false),
        });
        #[cfg(target_arch = "wasm32")]
        turn(&inner.turns);
        if let Ok(mut live) = live_writers().lock() {
            live.retain(|w| w.strong_count() > 0);
            live.push(Arc::downgrade(&inner));
        }
        Ok(Self { inner })
    }

    /// The notebook syncs: what is typed is saved sooner, so it is seen on other devices while it is typed.
    pub fn set_live(&self, on: bool) {
        self.inner.shared.live.store(on, Ordering::Relaxed);
    }

    /// A handle with no thread behind it: every write fails with «the writer is not running». For the
    /// calendar of a locked notebook, which must not be able to write anything.
    pub fn detached() -> Self {
        let (tx, _rx) = channel();
        Self {
            inner: Arc::new(Inner {
                tx,
                shared: Arc::new(Shared::default()),
                #[cfg(not(target_arch = "wasm32"))]
                join: Mutex::new(None),
                #[cfg(target_arch = "wasm32")]
                turns: Default::default(),
                stopped: AtomicBool::new(true),
            }),
        }
    }

    fn send(&self, cmd: Cmd, count: u64) -> bool {
        let sh = &self.inner.shared;
        sh.sent.fetch_add(count, Ordering::SeqCst);
        if !self.inner.tell(cmd) {
            sh.done.fetch_add(count, Ordering::SeqCst);
            sh.errors.fetch_add(1, Ordering::SeqCst);
            *sh.last_error.lock().unwrap() = Some("the writer is not running".into());
            return false;
        }
        true
    }

    /// Queue block changes of `page` (in order).
    pub fn send_ops(&self, page: &str, ops: Vec<BlockOp>) {
        if ops.is_empty() {
            return;
        }
        let n = ops.len() as u64;
        self.send(Cmd::Ops { page: page.to_string(), ops }, n);
    }

    /// Queue a page rename (coalesced like typing).
    pub fn rename(&self, page: &str, title: &str) {
        self.send(Cmd::Title { page: page.to_string(), title: title.to_string() }, 1);
    }

    pub fn create_page(&self, parent: Option<&str>, title: &str) -> Receiver<Result<PageMeta, String>> {
        let (reply, rx) = channel();
        let cmd = Cmd::CreatePage { parent: parent.map(str::to_string), title: title.to_string(), reply };
        self.send(cmd, 1);
        rx
    }

    pub fn trash_page(&self, page: &str) -> Receiver<Result<Vec<String>, String>> {
        let (reply, rx) = channel();
        self.send(Cmd::Trash { page: page.to_string(), reply }, 1);
        rx
    }

    /// A new section, last (`folio_store::sections`; the first one gathers the pages at the top).
    pub fn create_section(&self, title: &str) -> Receiver<Result<PageMeta, String>> {
        let title = title.to_string();
        self.run_job("new section", move |s| s.create_section(&title))
    }

    /// Delete section `id`: its pages move to the end of section `to`, or (`None`) go to the trash with it.
    pub fn delete_section(&self, id: &str, to: Option<&str>) -> Receiver<Result<(), String>> {
        let (id, to) = (id.to_string(), to.map(str::to_string));
        self.run_job("delete section", move |s| s.delete_section(&id, to.as_deref()))
    }

    pub fn repair_ids(&self, page: &str) -> Receiver<Result<usize, String>> {
        let (reply, rx) = channel();
        self.send(Cmd::RepairIds { page: page.to_string(), reply }, 1);
        rx
    }

    /// Run `f` on the writer thread after everything queued so far (history, trash and restore
    /// operations). The receiver gets its result; an error or panic arrives as `Err`.
    pub fn run_job<T: Send + 'static>(
        &self,
        name: &'static str,
        f: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
    ) -> Receiver<Result<T, String>> {
        self.job(name, false, f)
    }

    /// Like `run_job` but straight away: it does not wait for queued edits nor force them out
    /// (attachments: add a blob, read a picture).
    pub fn run_job_now<T: Send + 'static>(
        &self,
        name: &'static str,
        f: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
    ) -> Receiver<Result<T, String>> {
        self.job(name, true, f)
    }

    fn job<T: Send + 'static>(
        &self,
        name: &'static str,
        now: bool,
        f: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
    ) -> Receiver<Result<T, String>> {
        let (reply, rx) = channel();
        let run = Box::new(move |store: &mut Store| {
            let r = match catch_unwind(AssertUnwindSafe(|| f(store))) {
                Ok(Ok(v)) => Ok(v),
                Ok(Err(e)) if e.is::<folio_store::PermissionDenied>() => Err(folio_i18n::tr!("cloud-share-read-only")),
                Ok(Err(e)) => Err(format!("{e:#}")),
                Err(p) => Err(format!(
                    "internal error: {}",
                    p.downcast_ref::<String>()
                        .cloned()
                        .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                        .unwrap_or_else(|| "panic".into())
                )),
            };
            let _ = reply.send(r);
        });
        self.send(Cmd::Job { name, run, now }, if now { 0 } else { 1 });
        rx
    }

    /// The blocks of `page` whose text could not be saved because another device had deleted them.
    pub fn take_lost(&self, page: &str) -> Vec<String> {
        let mut lost = self.inner.shared.lost.lock().unwrap();
        let (mine, rest) = lost.drain(..).partition::<Vec<_>, _>(|(p, _)| p == page);
        *lost = rest;
        mine.into_iter().map(|(_, id)| id).collect()
    }

    /// The pages a synced block of another one changed, since the last call.
    pub fn take_synced(&self) -> BTreeSet<String> {
        std::mem::take(&mut *self.inner.shared.synced.lock().unwrap())
    }

    /// Tell the writer that `page` is no longer shown (tab closed, another page opened).
    pub fn page_closed(&self, page: &str) {
        self.send(Cmd::PageClosed(page.to_string()), 0);
    }

    /// The latest failure of the automatic maintenance, if the last run failed.
    pub fn maintenance_error(&self) -> Option<String> {
        self.inner.shared.maint_error.lock().unwrap().clone()
    }

    /// Ask for everything queued so far to be written; the receiver gets a
    /// message once it is durable.
    pub fn flush_async(&self) -> Receiver<()> {
        let (reply, rx) = channel();
        self.send(Cmd::Flush(reply), 0);
        rx
    }

    /// Block until everything queued so far is durable. False on timeout or
    /// if the writer is gone.
    pub fn flush(&self, timeout: Duration) -> bool {
        self.flush_async().recv_timeout(timeout).is_ok()
    }

    /// Write everything queued, then stop the thread. Idempotent.
    pub fn shutdown(&self, timeout: Duration) -> bool {
        if self.inner.stopped.swap(true, Ordering::SeqCst) {
            return true;
        }
        let (reply, rx) = channel();
        if !self.inner.tell(Cmd::Stop(reply)) {
            return true;
        }
        let t0 = Instant::now();
        let ok = rx.recv_timeout(timeout).is_ok();
        if ok {
            crate::diag::debug("writer: stopped", &[("ms", crate::diag::since(t0))]);
        } else {
            crate::diag::error("writer: did not finish in time; there may be unsaved changes", &[("wait_ms", crate::diag::ms(timeout))]);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if ok && let Some(j) = self.inner.join.lock().unwrap().take() {
            let _ = j.join();
        }
        ok
    }

    /// Test hook: kill the writer without writing what is still queued.
    #[cfg(test)]
    pub fn abort(&self) {
        self.inner.stopped.store(true, Ordering::SeqCst);
        let _ = self.inner.tx.send(Cmd::Abort);
        if let Some(j) = self.inner.join.lock().unwrap().take() {
            let _ = j.join();
        }
    }

    pub fn state(&self) -> SaveState {
        let sh = &self.inner.shared;
        if sh.errors.load(Ordering::SeqCst) > 0 {
            let msg = sh.last_error.lock().unwrap().clone().unwrap_or_default();
            return SaveState::Error(msg);
        }
        if sh.inflight.load(Ordering::SeqCst) {
            return SaveState::Saving;
        }
        let pending = sh.sent.load(Ordering::SeqCst).saturating_sub(sh.done.load(Ordering::SeqCst));
        if pending > 0 { SaveState::Unsaved(pending) } else { SaveState::Saved }
    }

    #[cfg(test)]
    pub fn misses(&self) -> u64 {
        self.inner.shared.misses.load(Ordering::SeqCst)
    }

    #[cfg(test)]
    pub fn latency_stats(&self) -> Option<LatencyStats> {
        latency_stats(&self.inner.shared)
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        let (reply, rx) = channel();
        if self.tell(Cmd::Stop(reply)) {
            let _ = rx.recv_timeout(Duration::from_secs(30));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(j) = self.join.lock().unwrap().take() {
            let _ = j.join();
        }
    }
}

impl Inner {
    /// Hand it over; `false` if the writer is gone.
    fn tell(&self, cmd: Cmd) -> bool {
        let sent = self.tx.send(cmd).is_ok();
        #[cfg(target_arch = "wasm32")]
        let sent = sent && turn(&self.turns);
        sent
    }
}

fn latency_stats(sh: &Shared) -> Option<LatencyStats> {
    let mut v = sh.latencies_us.lock().unwrap().clone();
    if v.is_empty() {
        return None;
    }
    v.sort_unstable();
    let at = |q: f64| v[(((v.len() - 1) as f64) * q).round() as usize] as f64 / 1000.0;
    Some(LatencyStats { n: v.len(), min_ms: at(0.0), median_ms: at(0.5), p99_ms: at(0.99), max_ms: at(1.0) })
}

// ---------------------------------------------------------------- the thread

fn wall_ms() -> i64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn page_of(kind: &Kind) -> Option<&str> {
    match kind {
        Kind::Block { page, .. } | Kind::Title { page, .. } | Kind::RepairIds { page, .. } => Some(page),
        _ => None,
    }
}

/// Carries the changes out: on a computer on a thread of its own ([`run`]); in a browser, where there is one thread
/// for everything, as they come ([`Turns`]).
struct Work {
    q: VecDeque<Item>,
    runner: Runner,
    store: Store,
    sh: Arc<Shared>,
    opts: WriterOptions,
}

/// What came to ask ends the writer.
struct Stopped;

impl Work {
    fn new(store: Store, sh: Arc<Shared>, opts: WriterOptions) -> Self {
        Self { q: VecDeque::new(), runner: Runner::new(opts.maintenance.clone(), wall_ms()), store, sh, opts }
    }

    /// Until there is something to do even if nothing comes.
    fn wait(&mut self) -> Option<Duration> {
        let live = self.sh.live.load(Ordering::Relaxed);
        let front = self.q.front().map(|h| h.deadline(&self.opts, live).saturating_duration_since(Instant::now()));
        match (front, self.runner.next_wake(wall_ms())) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, None) => a,
            (None, b) => b,
        }
    }

    /// Nobody is left to ask for anything.
    fn end(&mut self) {
        drain(&mut self.q, &mut self.store, &self.sh, &self.opts);
        self.runner.on_stop(&mut self.store, wall_ms());
    }

    fn turn(&mut self, cmds: Vec<Cmd>) -> Result<(), Stopped> {
        let Self { q, runner, store, sh, opts } = self;
        for cmd in cmds {
            match cmd {
                Cmd::Ops { page, ops } => {
                    let now = wall_ms();
                    runner.before_first_edit(store, &page, now);
                    runner.tracker.note_edit(&page, now);
                    for op in ops {
                        enqueue_op(q, sh, page.clone(), op);
                    }
                }
                Cmd::Title { page, title } => {
                    let now = wall_ms();
                    runner.before_first_edit(store, &page, now);
                    runner.tracker.note_edit(&page, now);
                    let merged = q.iter_mut().rev().find_map(|it| match &mut it.kind {
                        Kind::Title { page: p, title: t } if *p == page => Some((t, &mut it.last)),
                        _ => None,
                    });
                    if let Some((t, last)) = merged {
                        *t = title;
                        *last = Instant::now();
                        sh.done.fetch_add(1, Ordering::SeqCst);
                    } else {
                        q.push_back(Item::new(Kind::Title { page, title }));
                    }
                }
                Cmd::CreatePage { parent, title, reply } => {
                    push_structural(q, Kind::CreatePage { parent, title, reply });
                }
                Cmd::Trash { page, reply } => push_structural(q, Kind::Trash { page, reply }),
                Cmd::RepairIds { page, reply } => push_structural(q, Kind::RepairIds { page, reply }),
                Cmd::Job { name, run, now: true } => {
                    let _ = name;
                    run(store);
                }
                Cmd::Job { name, run, now: false } => push_structural(q, Kind::Job { name, run }),
                Cmd::PageClosed(page) => {
                    if runner.tracker.is_dirty(&page) {
                        drain(q, store, sh, opts);
                        runner.page_closed(store, &page, wall_ms());
                    }
                }
                Cmd::Flush(reply) => {
                    drain(q, store, sh, opts);
                    let _ = reply.send(());
                }
                Cmd::Stop(reply) => {
                    drain(q, store, sh, opts);
                    runner.on_stop(store, wall_ms());
                    if let Some(s) = latency_stats(sh) {
                        crate::diag::info(
                            "writer: stopped, save summary",
                            &[("saved", s.n.into()), ("min_ms", s.min_ms.into()), ("median_ms", s.median_ms.into()), ("p99_ms", s.p99_ms.into()), ("max_ms", s.max_ms.into())],
                        );
                    }
                    let _ = reply.send(());
                    return Err(Stopped);
                }
            #[cfg(test)]
            Cmd::Abort => return Err(Stopped),
            }
        }
        let live = sh.live.load(Ordering::Relaxed);
        while q.front().is_some_and(|h| h.deadline(opts, live) <= Instant::now()) {
            let it = q.pop_front().unwrap();
            execute(store, it, sh, opts);
        }
        let synced = store.take_synced();
        if !synced.is_empty() {
            for p in &synced {
                runner.tracker.note_edit(p, wall_ms());
            }
            sh.synced.lock().unwrap().extend(synced);
        }
        // Snapshots, pruning, trash purge: only for pages with nothing queued, between saves.
        let pending = |p: &str| q.iter().any(|it| page_of(&it.kind) == Some(p));
        runner.poll(store, wall_ms(), q.is_empty(), &pending);
        let err = runner.last_error().map(str::to_string);
        let mut slot = sh.maint_error.lock().unwrap();
        if *slot != err {
            *slot = err;
        }
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn run(rx: Receiver<Cmd>, mut work: Work) {
    loop {
        let mut cmds: Vec<Cmd> = Vec::new();
        match work.wait() {
            Some(t) if t.is_zero() => {}
            Some(t) => match rx.recv_timeout(t) {
                Ok(c) => cmds.push(c),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return work.end(),
            },
            None => match rx.recv() {
                Ok(c) => cmds.push(c),
                Err(_) => return,
            },
        }
        cmds.extend(rx.try_iter());
        if work.turn(cmds).is_err() {
            return;
        }
    }
}

/// The writer of a browser: what is asked for is done before [`WriterHandle::send`] returns, so its answer is there at
/// once, and typing waits for a timer.
#[cfg(target_arch = "wasm32")]
struct Turns {
    rx: Receiver<Cmd>,
    work: Work,
    /// When the next timer is due.
    alarm: Option<Instant>,
}

/// `false`: the writer is no more. Asked for from inside a job, what comes is done when that job ends.
#[cfg(target_arch = "wasm32")]
fn turn(turns: &Arc<Mutex<Option<Turns>>>) -> bool {
    let Ok(mut slot) = turns.try_lock() else { return true };
    let Some(t) = slot.as_mut() else { return false };
    loop {
        let cmds: Vec<Cmd> = t.rx.try_iter().collect();
        let idle = cmds.is_empty();
        if t.work.turn(cmds).is_err() {
            *slot = None;
            return true;
        }
        if idle {
            break;
        }
    }
    let now = Instant::now();
    if let Some(wait) = t.work.wait().map(|w| w.max(Duration::from_millis(20)))
        && t.alarm.is_none_or(|a| a <= now || a > now + wait)
    {
        t.alarm = Some(now + wait);
        let again = Arc::downgrade(turns);
        crate::web::after(wait, move || {
            if let Some(turns) = again.upgrade() {
                if let Ok(mut s) = turns.try_lock()
                    && let Some(t) = s.as_mut()
                {
                    t.alarm = None;
                }
                turn(&turns);
            }
        });
    }
    true
}

fn force_all(q: &mut VecDeque<Item>) {
    for it in q.iter_mut() {
        it.force = true;
    }
}

fn push_structural(q: &mut VecDeque<Item>, kind: Kind) {
    force_all(q);
    q.push_back(Item::new(kind));
}

fn enqueue_op(q: &mut VecDeque<Item>, sh: &Shared, page: String, op: BlockOp) {
    if let BlockOp::Text { id, text, base } = &op {
        // The newest queued change that touches this block decides what to do.
        for it in q.iter_mut().rev() {
            let Kind::Block { page: p, op: queued } = &mut it.kind else { continue };
            if *p != page || queued.block_id() != id {
                continue;
            }
            if !crate::edit::join_text(queued, base.as_deref(), text) {
                break;
            }
            if matches!(queued, BlockOp::Text { .. }) {
                it.last = Instant::now();
            }
            sh.done.fetch_add(1, Ordering::SeqCst);
            return;
        }
        q.push_back(Item::new(Kind::Block { page, op }));
        return;
    }
    // Anything else ends the typing run.
    force_all(q);
    if let BlockOp::Delete { id } = &op {
        // Text queued for a block about to vanish is moot.
        let before = q.len();
        q.retain(|it| {
            !matches!(&it.kind, Kind::Block { page: p, op: BlockOp::Text { id: i, .. } } if *p == page && i == id)
        });
        sh.done.fetch_add((before - q.len()) as u64, Ordering::SeqCst);
    }
    q.push_back(Item::new(Kind::Block { page, op }));
}

fn drain(q: &mut VecDeque<Item>, store: &mut Store, sh: &Shared, opts: &WriterOptions) {
    force_all(q);
    while let Some(it) = q.pop_front() {
        execute(store, it, sh, opts);
    }
}

/// What one executed item produced.
enum Done {
    Applied,
    /// A block change whose block is gone.
    Missed,
    Page(PageMeta),
    Trashed(Vec<String>),
    Repaired(usize),
    /// A job ran (it replied by itself).
    Job,
}

/// What an item is, for the log: the kind of change, the page id and a size. Never text.
fn describe(kind: &Kind) -> (&'static str, Option<String>, usize) {
    match kind {
        Kind::Block { page, op } => match op {
            BlockOp::Text { text, .. } => ("block text", Some(page.clone()), text.chars().count()),
            BlockOp::Fields { .. } => ("block fields", Some(page.clone()), 0),
            BlockOp::Insert { block, .. } => ("insert block", Some(page.clone()), block.text.chars().count()),
            BlockOp::Delete { .. } => ("delete block", Some(page.clone()), 0),
            BlockOp::Move { .. } => ("move block", Some(page.clone()), 0),
        },
        Kind::Title { page, title } => ("page title", Some(page.clone()), title.chars().count()),
        Kind::CreatePage { title, .. } => ("create page", None, title.chars().count()),
        Kind::Trash { page, .. } => ("trash", Some(page.clone()), 0),
        Kind::RepairIds { page, .. } => ("repair ids", Some(page.clone()), 0),
        Kind::Job { name, .. } => (name, None, 0),
    }
}

fn exec_once(store: &mut Store, kind: &Kind) -> Result<Done> {
    Ok(match kind {
        Kind::Block { page, op } => {
            if apply(store, page, op)? { Done::Applied } else { Done::Missed }
        }
        Kind::Title { page, title } => {
            if store.rename_page(page, title)? { Done::Applied } else { Done::Missed }
        }
        Kind::CreatePage { parent, title, .. } => Done::Page(store.create_page(parent.as_deref(), title)?),
        Kind::Trash { page, .. } => Done::Trashed(store.trash_page(page)?),
        Kind::RepairIds { page, .. } => Done::Repaired(store.repair_block_ids(page)?),
        Kind::Job { .. } => Done::Job,
    })
}

fn execute(store: &mut Store, it: Item, sh: &Shared, opts: &WriterOptions) {
    sh.inflight.store(true, Ordering::SeqCst);
    if matches!(it.kind, Kind::Job { .. }) {
        let Kind::Job { name, run } = it.kind else { unreachable!() };
        let t0 = Instant::now();
        // The job wraps its own panics and sends its own reply; this is a last resort.
        let ok = catch_unwind(AssertUnwindSafe(|| run(store))).is_ok();
        if !ok {
            crate::diag::error("writer: a queued job panicked", &[("job", name.into())]);
        } else if t0.elapsed() > Duration::from_millis(200) {
            crate::diag::info("writer: slow job", &[("job", name.into()), ("ms", crate::diag::since(t0))]);
        }
        crate::trace!("writer: job {name} took {:.2} ms ({})", t0.elapsed().as_secs_f64() * 1000.0, if ok { "ok" } else { "PANIC" });
        sh.done.fetch_add(1, Ordering::SeqCst);
        sh.inflight.store(false, Ordering::SeqCst);
        return;
    }
    let mut attempt = 0;
    let (result, took): (Result<Done, String>, Duration) = loop {
        attempt += 1;
        let t0 = Instant::now();
        let r = catch_unwind(AssertUnwindSafe(|| exec_once(store, &it.kind)));
        let took = t0.elapsed();
        let r = match r {
            Ok(r) => r.map_err(|e| format!("{e:#}")),
            Err(p) => Err(format!(
                "internal error: {}",
                p.downcast_ref::<String>()
                    .cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_else(|| "panic".into())
            )),
        };
        if r.is_ok() || attempt > opts.retries {
            break (r, took);
        }
        if let Err(msg) = &r {
            let (what, page, _) = describe(&it.kind);
            crate::diag::warn("writer: save failed, retrying", &[("op", what.into()), ("page", page.as_deref().map(folio_log::text).into()), ("attempt", attempt.into()), ("error", crate::diag::text(msg))]);
        }
        // In a browser nothing would change meanwhile.
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::sleep(opts.retry_delay);
    };
    match &result {
        Ok(done) => {
            if matches!(done, Done::Missed) {
                sh.misses.fetch_add(1, Ordering::SeqCst);
                if let Kind::Block { page, op: BlockOp::Text { id, base: Some(_), .. } } = &it.kind {
                    sh.lost.lock().unwrap().push((page.clone(), id.clone()));
                }
                let (what, page, _) = describe(&it.kind);
                crate::diag::warn("writer: a change pointed to a row that no longer exists", &[("op", what.into()), ("page", page.as_deref().map(folio_log::text).into())]);
            }
            sh.latencies_us.lock().unwrap().push(took.as_micros().min(u32::MAX as u128) as u32);
            let waited = it.first.elapsed();
            if took > Duration::from_millis(200) || waited > Duration::from_secs(5) {
                let (what, page, size) = describe(&it.kind);
                crate::diag::info(
                    "writer: slow save",
                    &[("op", what.into()), ("page", page.as_deref().map(folio_log::text).into()), ("chars", size.into()), ("ms", crate::diag::ms(took)), ("total_wait_ms", crate::diag::ms(waited)), ("attempts", attempt.into())],
                );
            } else if attempt > 1 {
                let (what, page, _) = describe(&it.kind);
                crate::diag::info("writer: saved after retrying", &[("op", what.into()), ("page", page.as_deref().map(folio_log::text).into()), ("attempts", attempt.into())]);
            }
        }
        Err(msg) => {
            let (what, page, size) = describe(&it.kind);
            crate::diag::error(
                "writer: change dropped after running out of attempts",
                &[("op", what.into()), ("page", page.as_deref().map(folio_log::text).into()), ("chars", size.into()), ("attempts", attempt.into()), ("accumulated_errors", sh.errors.load(Ordering::SeqCst).into()), ("error", crate::diag::text(msg))],
            );
            // A panic already left its own report (the hook); anything else is reported here.
            if !msg.starts_with("internal error") {
                crate::crash::record_error(folio_i18n::tr_static!("editor-save-failed"), msg);
            }
            sh.errors.fetch_add(1, Ordering::SeqCst);
            *sh.last_error.lock().unwrap() = Some(msg.clone());
        }
    }
    crate::trace!("writer: committed in {:.2} ms ({})", took.as_secs_f64() * 1000.0, if result.is_ok() { "ok" } else { "ERR" });
    // Page-level operations hand their result to whoever asked.
    match (it.kind, result) {
        (Kind::CreatePage { reply, .. }, Ok(Done::Page(m))) => {
            let _ = reply.send(Ok(m));
        }
        (Kind::CreatePage { reply, .. }, Err(e)) => {
            let _ = reply.send(Err(e));
        }
        (Kind::Trash { reply, .. }, Ok(Done::Trashed(ids))) => {
            let _ = reply.send(Ok(ids));
        }
        (Kind::Trash { reply, .. }, Err(e)) => {
            let _ = reply.send(Err(e));
        }
        (Kind::RepairIds { reply, .. }, Ok(Done::Repaired(n))) => {
            let _ = reply.send(Ok(n));
        }
        (Kind::RepairIds { reply, .. }, Err(e)) => {
            let _ = reply.send(Err(e));
        }
        _ => {}
    }
    sh.done.fetch_add(1, Ordering::SeqCst);
    sh.inflight.store(false, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_new_writer_is_not_the_same_writer() {
        let (_dir, path, _) = setup();
        let a = WriterHandle::spawn(&path, fast()).unwrap();
        assert!(a.same(&a.clone()));
        a.shutdown(Duration::from_secs(5));
        let b = WriterHandle::spawn(&path, fast()).unwrap();
        assert!(!a.same(&b), "after locking and unlocking, holders of the old handle must notice");
        b.shutdown(Duration::from_secs(5));
    }

    use super::*;
    use folio_core::Block;
    use serde_json::Map;
    use tempfile::TempDir;

    fn blk(id: &str, text: &str) -> Block {
        Block { id: id.into(), kind: "paragraph".into(), text: text.into(), depth: 0, checked: None, extra: Map::new() }
    }

    fn fast() -> WriterOptions {
        WriterOptions {
            debounce: Duration::from_millis(40),
            max_delay: Duration::from_millis(400),
            retry_delay: Duration::from_millis(1),
            ..Default::default()
        }
    }

    fn setup() -> (TempDir, std::path::PathBuf, String) {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("notebook.db");
        let mut s = Store::create(&path, StoreOptions::default()).unwrap();
        let p = s.create_page(None, "t").unwrap();
        drop(s);
        (dir, path, p.id)
    }

    fn open(path: &Path) -> Store {
        Store::open(path, StoreOptions::default()).unwrap()
    }

    fn texts(s: &Store, page: &str) -> Vec<String> {
        s.load_blocks(page).unwrap().into_iter().map(|b| b.text).collect()
    }

    #[test]
    fn typing_is_coalesced_and_flush_makes_it_visible() {
        let (_d, path, page) = setup();
        let b0 = format!("{page}_b0");
        let w = WriterHandle::spawn(&path, fast()).unwrap();
        for i in 0..50 {
            w.send_ops(&page, vec![BlockOp::Text { id: b0.clone(), text: "x".repeat(i + 1), base: None }]);
        }
        assert!(matches!(w.state(), SaveState::Unsaved(_) | SaveState::Saving | SaveState::Saved));
        assert!(w.flush(Duration::from_secs(5)));
        assert_eq!(w.state(), SaveState::Saved);
        let s = open(&path);
        assert_eq!(texts(&s, &page), vec!["x".repeat(50)]);
        let text_ops = s.page_history(&page, 100).unwrap().iter().filter(|o| o.kind == "block.text").count();
        assert!(text_ops <= 3, "50 keystrokes should coalesce, got {text_ops} commits");
        assert_eq!(w.misses(), 0);
        assert!(w.latency_stats().is_some());
    }

    #[test]
    fn max_delay_bounds_the_wait_while_typing_continues() {
        let (_d, path, page) = setup();
        let b0 = format!("{page}_b0");
        let w = WriterHandle::spawn(
            &path,
            WriterOptions { debounce: Duration::from_secs(60), max_delay: Duration::from_millis(500), ..fast() },
        )
        .unwrap();
        let t0 = Instant::now();
        let mut i = 0;
        let mut mid = texts(&open(&path), &page);
        // The debounce would never fire here: what is written is because of the other. (A busy machine takes its time to write.)
        while !mid[0].starts_with('v') && t0.elapsed() < Duration::from_secs(20) {
            i += 1;
            w.send_ops(&page, vec![BlockOp::Text { id: b0.clone(), text: format!("v{i}"), base: None }]);
            std::thread::sleep(Duration::from_millis(100));
            mid = texts(&open(&path), &page);
        }
        assert!(mid[0].starts_with('v'), "max delay should have forced a write, got {mid:?}");
        assert!(w.flush(Duration::from_secs(5)));
        assert_eq!(texts(&open(&path), &page), vec![format!("v{i}")]);
    }

    #[test]
    fn a_synced_notebook_saves_while_typing() {
        let (_d, path, page) = setup();
        let b0 = format!("{page}_b0");
        let slow = Duration::from_secs(30);
        let w = WriterHandle::spawn(&path, WriterOptions { debounce: slow, max_delay: slow, live: (Duration::from_millis(300), Duration::from_millis(400)), ..fast() }).unwrap();
        w.set_live(true);
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(1500) && texts(&open(&path), &page)[0] != "typed" {
            w.send_ops(&page, vec![BlockOp::Text { id: b0.clone(), text: "typed".into(), base: None }]);
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(texts(&open(&path), &page)[0], "typed");
    }

    #[test]
    fn structural_change_orders_after_text_and_forces_it() {
        let (_d, path, page) = setup();
        let b0 = format!("{page}_b0");
        let w = WriterHandle::spawn(
            &path,
            WriterOptions { debounce: Duration::from_secs(30), max_delay: Duration::from_secs(60), ..fast() },
        )
        .unwrap();
        w.send_ops(&page, vec![BlockOp::Text { id: b0.clone(), text: "left".into(), base: None }]);
        w.send_ops(
            &page,
            vec![BlockOp::Insert { prev: Some(b0.clone()), next: None, block: blk("n1", "right") }],
        );
        // text is due because the insert followed it: no flush needed
        for _ in 0..200 {
            if w.state() == SaveState::Saved {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(w.state(), SaveState::Saved);
        assert_eq!(texts(&open(&path), &page), vec!["left", "right"]);
    }

    #[test]
    fn text_after_insert_merges_into_the_insert() {
        let (_d, path, page) = setup();
        let b0 = format!("{page}_b0");
        let w = WriterHandle::spawn(
            &path,
            WriterOptions { debounce: Duration::from_millis(100), ..fast() },
        )
        .unwrap();
        w.send_ops(&page, vec![BlockOp::Insert { prev: Some(b0), next: None, block: blk("n1", "") }]);
        w.send_ops(&page, vec![BlockOp::Text { id: "n1".into(), text: "typed".into(), base: None }]);
        assert!(w.flush(Duration::from_secs(5)));
        assert_eq!(texts(&open(&path), &page), vec!["", "typed"]);
        assert_eq!(w.misses(), 0);
    }

    #[test]
    fn acknowledged_saves_survive_a_crash_and_the_store_stays_consistent() {
        let (_d, path, page) = setup();
        let b0 = format!("{page}_b0");
        let w = WriterHandle::spawn(
            &path,
            WriterOptions { debounce: Duration::from_secs(30), max_delay: Duration::from_secs(60), ..fast() },
        )
        .unwrap();
        // acknowledged: structure + text, then flush returns
        w.send_ops(
            &page,
            vec![
                BlockOp::Insert { prev: Some(b0.clone()), next: None, block: blk("a", "first") },
                BlockOp::Insert { prev: Some("a".into()), next: None, block: blk("b", "second") },
            ],
        );
        w.send_ops(&page, vec![BlockOp::Text { id: b0.clone(), text: "zero".into(), base: None }]);
        assert!(w.flush(Duration::from_secs(5)));
        // not acknowledged: typing still waiting out a 30 s debounce
        w.send_ops(&page, vec![BlockOp::Text { id: "a".into(), text: "LOST".into(), base: None }]);
        w.abort(); // the process "dies" here
        let s = open(&path);
        assert_eq!(texts(&s, &page), vec!["zero", "first", "second"]);
        assert!(s.check_consistency().unwrap().is_empty());
        // ... and the unacknowledged edit is simply not there (never half-applied)
    }

    #[test]
    fn a_panic_elsewhere_still_writes_the_typing_that_was_waiting() {
        let (_d, path, page) = setup();
        let b0 = format!("{page}_b0");
        let w = WriterHandle::spawn(
            &path,
            WriterOptions { debounce: Duration::from_secs(30), max_delay: Duration::from_secs(60), ..fast() },
        )
        .unwrap();
        // Typing still waiting out a 30 s debounce when the UI thread panics: the hook flushes every writer.
        w.send_ops(&page, vec![BlockOp::Text { id: b0.clone(), text: "kept".into(), base: None }]);
        assert!(emergency_flush(Duration::from_secs(5)));
        w.abort(); // the process dies after the hook
        assert_eq!(texts(&open(&path), &page), vec!["kept"]);
    }

    #[test]
    fn abort_after_structural_send_is_all_or_nothing_per_change() {
        for _ in 0..20 {
            let (_d, path, page) = setup();
            let b0 = format!("{page}_b0");
            let w = WriterHandle::spawn(&path, fast()).unwrap();
            for i in 0..30 {
                let prev = if i == 0 { b0.clone() } else { format!("n{}", i - 1) };
                w.send_ops(
                    &page,
                    vec![BlockOp::Insert { prev: Some(prev), next: None, block: blk(&format!("n{i}"), "x") }],
                );
            }
            w.abort();
            let s = open(&path);
            assert!(s.check_consistency().unwrap().is_empty());
            // a prefix of the inserts, in order, nothing else
            let ids: Vec<String> = s.load_blocks(&page).unwrap().into_iter().map(|b| b.id).collect();
            assert_eq!(ids[0], b0);
            for (k, id) in ids[1..].iter().enumerate() {
                assert_eq!(id, &format!("n{k}"));
            }
        }
    }

    #[test]
    fn dropping_the_last_handle_writes_everything() {
        let (_d, path, page) = setup();
        let b0 = format!("{page}_b0");
        {
            let w = WriterHandle::spawn(
                &path,
                WriterOptions { debounce: Duration::from_secs(30), max_delay: Duration::from_secs(60), ..fast() },
            )
            .unwrap();
            w.send_ops(&page, vec![BlockOp::Text { id: b0, text: "kept".into(), base: None }]);
            w.rename(&page, "New title");
        }
        let s = open(&path);
        assert_eq!(texts(&s, &page), vec!["kept"]);
        assert_eq!(s.page_tree().unwrap()[0].meta.title, "New title");
    }

    #[test]
    fn a_failing_change_is_reported_and_later_changes_still_run() {
        let (_d, path, page) = setup();
        let b0 = format!("{page}_b0");
        let w = WriterHandle::spawn(&path, fast()).unwrap();
        // inserting into a page that does not exist violates the foreign key
        w.send_ops("no-such-page", vec![BlockOp::Insert { prev: None, next: None, block: blk("z", "z") }]);
        w.send_ops(&page, vec![BlockOp::Text { id: b0, text: "still works".into(), base: None }]);
        assert!(w.flush(Duration::from_secs(5)));
        assert!(matches!(w.state(), SaveState::Error(_)));
        assert_eq!(texts(&open(&path), &page), vec!["still works"]);
    }

    #[test]
    fn page_operations_reply_and_keep_order() {
        let (_d, path, page) = setup();
        let w = WriterHandle::spawn(&path, fast()).unwrap();
        let rx = w.create_page(Some(&page), "child");
        let meta = rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        assert_eq!(meta.parent_id.as_deref(), Some(page.as_str()));
        // typing into the new page right away is fine: the page exists by now
        w.send_ops(&meta.id, vec![BlockOp::Text { id: format!("{}_b0", meta.id), text: "hi".into(), base: None }]);
        let trashed = w.trash_page(&page).recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        assert_eq!(trashed.len(), 2);
        assert!(w.flush(Duration::from_secs(5)));
        let s = open(&path);
        assert!(s.page_tree().unwrap().is_empty());
        assert_eq!(texts(&s, &meta.id), vec!["hi"]);
        assert!(w.trash_page("missing").recv_timeout(Duration::from_secs(5)).unwrap().is_err());
    }

    fn big_page(path: &Path, n: usize) -> String {
        let mut s = open(path);
        let p = s.create_page(None, "big").unwrap().id;
        let keys = folio_store::order::spread(n);
        s.run_in_tx(|tx| {
            tx.execute("DELETE FROM blocks WHERE page_id = ?1", [&p])?;
            for i in 0..n {
                tx.execute(
                    &format!(
                        "INSERT INTO blocks(id, page_id, ord, kind, text, depth) VALUES ('b{i}','{p}','{}','paragraph','paragraph number {i} with some words in it',0)",
                        keys[i]
                    ),
                    [],
                )?;
            }
            Ok(())
        })
        .unwrap();
        p
    }

    /// Types for `secs` into a 10,000-block page (a keystroke every 15 ms) and returns
    /// (worst `send_ops` call in ms, commit latency stats, snapshots taken).
    fn type_on_big_page(maintenance: MaintenanceConfig, secs: f64) -> (f64, LatencyStats, usize) {
        let (_d, path, _p0) = setup();
        let page = big_page(&path, 10_000);
        let w = WriterHandle::spawn(&path, WriterOptions { maintenance, ..Default::default() }).unwrap();
        let mut worst = 0f64;
        let t0 = Instant::now();
        let mut i = 0;
        while t0.elapsed().as_secs_f64() < secs {
            i += 1;
            let t = Instant::now();
            w.send_ops(&page, vec![BlockOp::Text { id: "b7".into(), text: format!("typed {i}"), base: None }]);
            worst = worst.max(t.elapsed().as_secs_f64() * 1000.0);
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(w.flush(Duration::from_secs(10)));
        let stats = w.latency_stats().unwrap();
        let snaps = open(&path).list_snapshots(&page).unwrap().len();
        (worst, stats, snaps)
    }

    #[test]
    fn typing_on_a_10000_block_page_is_not_delayed_by_snapshots() {
        let off = MaintenanceConfig { enabled: false, ..Default::default() };
        let on = MaintenanceConfig {
            auto_interval: Duration::from_millis(300),
            quiet: Duration::from_millis(30),
            startup_delay: Duration::from_secs(3600),
            ..Default::default()
        };
        let (w0, s0, n0) = type_on_big_page(off, 3.0);
        let (w1, s1, n1) = type_on_big_page(on, 4.5);
        eprintln!(
            "10k-block page typing: maintenance off: send max {w0:.3} ms, commits {} median {:.2} p99 {:.2} max {:.2} ms, {n0} snapshots",
            s0.n, s0.median_ms, s0.p99_ms, s0.max_ms
        );
        eprintln!(
            "10k-block page typing: maintenance on : send max {w1:.3} ms, commits {} median {:.2} p99 {:.2} max {:.2} ms, {n1} snapshots",
            s1.n, s1.median_ms, s1.p99_ms, s1.max_ms
        );
        assert_eq!(n0, 0);
        assert!(n1 >= 2, "snapshots should have been taken while typing, got {n1}");
        assert!(w1 < 10.0, "the UI thread must never wait for a snapshot: {w1} ms");
        // a snapshot runs between two saves; the save after it may pay for the WAL growth, once
        // (a busy CI machine took 66 ms without any snapshot: there the limit follows its own pace)
        let limit = f64::max(60.0, s0.max_ms * 5.0);
        assert!(s1.max_ms < limit, "a save is delayed by at most one snapshot-sized hiccup: {} ms, limit {limit}", s1.max_ms);
    }

    #[test]
    fn snapshot_edit_restore_undo_through_the_writer() {
        let (_d, path, page) = setup();
        let b0 = format!("{page}_b0");
        let w = WriterHandle::spawn(&path, fast()).unwrap();
        w.send_ops(&page, vec![BlockOp::Text { id: b0.clone(), text: "one".into(), base: None }]);
        let pg = page.clone();
        let snap = w
            .run_job("snap", move |s| s.create_snapshot(&pg, folio_store::SnapshotReason::Manual, Some("v1")))
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        // the snapshot saw the queued text (jobs run after pending changes)
        assert_eq!(open(&path).load_snapshot(snap.id).unwrap().unwrap().blocks[0].text, "one");
        w.send_ops(&page, vec![BlockOp::Text { id: b0.clone(), text: "two".into(), base: None }]);
        let rep = w.run_job("restore", move |s| s.restore_snapshot(snap.id)).recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        assert_eq!(texts(&open(&path), &page), vec!["one"]);
        let before = rep.before.id;
        w.run_job("undo", move |s| s.restore_snapshot(before)).recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        assert_eq!(texts(&open(&path), &page), vec!["two"]);
        // a job that fails reports the error and later work still runs
        assert!(w.run_job("bad", |s| s.restore_snapshot(9999)).recv_timeout(Duration::from_secs(5)).unwrap().is_err());
        assert!(w.run_job("ok", |_| Ok(5)).recv_timeout(Duration::from_secs(5)).unwrap().is_ok());
        // the job's answer can arrive a moment before the writer marks itself saved (seen on a CI runner)
        let t0 = web_time::Instant::now();
        while w.state() != SaveState::Saved && t0.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(w.state(), SaveState::Saved);
    }

    #[test]
    fn trash_then_restore_from_trash_through_the_writer() {
        let (_d, path, page) = setup();
        let w = WriterHandle::spawn(&path, fast()).unwrap();
        let child = w.create_page(Some(&page), "child").recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        let ids = w.trash_page(&page).recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        assert_eq!(ids.len(), 2);
        let p = page.clone();
        let r = w.run_job("restore", move |s| s.restore_trashed_page(&p)).recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        assert!(!r.to_root);
        assert_eq!(r.ids.len(), 2);
        let tree = open(&path).page_tree().unwrap();
        assert_eq!(tree.len(), 2);
        assert!(tree.iter().any(|e| e.meta.id == child.id && e.depth == 1));
    }

    #[test]
    fn closing_a_page_snapshots_it_once_and_quit_snapshots_the_rest() {
        let (_d, path, page) = setup();
        let b0 = format!("{page}_b0");
        let w = WriterHandle::spawn(&path, fast()).unwrap();
        w.send_ops(&page, vec![BlockOp::Text { id: b0.clone(), text: "edited".into(), base: None }]);
        w.page_closed(&page);
        assert!(w.flush(Duration::from_secs(5)));
        let s = open(&path);
        // before-first-edit + on close
        let list = s.list_snapshots(&page).unwrap();
        assert_eq!(list.len(), 2, "{list:?}");
        w.page_closed(&page); // clean now: nothing more
        w.send_ops(&page, vec![BlockOp::Text { id: b0, text: "edited again".into(), base: None }]);
        assert!(w.shutdown(Duration::from_secs(5)));
        assert_eq!(open(&path).list_snapshots(&page).unwrap().len(), 3);
    }

    #[test]
    fn shutdown_is_idempotent_and_later_sends_report_an_error() {
        let (_d, path, page) = setup();
        let w = WriterHandle::spawn(&path, fast()).unwrap();
        assert!(w.shutdown(Duration::from_secs(5)));
        assert!(w.shutdown(Duration::from_secs(5)));
        w.send_ops(&page, vec![BlockOp::Delete { id: "x".into() }]);
        assert!(matches!(w.state(), SaveState::Error(_)));
    }
}
