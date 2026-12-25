//! The engine when things go wrong: a transport over the in-memory relay that fails, refuses and hangs when told,
//! and `WsTransport` against sockets that stall.

use std::collections::{HashMap, HashSet};
use std::io::{Read as _, Write as _};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use folio_cloud_proto::Uuid;
use folio_cloud_proto::account::{DeviceList, Identity, ListedDevice};
use folio_cloud_proto::api::{CreateNotebook, EnvelopePut, MemberKeys, PutRoster, RosterBundle};
use folio_cloud_proto::roster::{self, NotebookKey, Recipient, Roster};
use folio_cloud_proto::wire::{BatchPage, Reject, ServerMsg};
use folio_core::Block;
use folio_store::{Store, StoreOptions, Synchronous};
use folio_sync::mailbox::{self, BoxState};
use folio_sync::transport::Channels;
use folio_sync::{Device, Engine, EngineConfig, FileKeyStore, HttpError, MemoryHub, MemoryTransport, NotebookAccess, NotebookSync, Rejected, SyncState, Transport, Unreachable, WsTransport};

const T: Duration = Duration::from_secs(30);
/// How long letting go may take. (The aim is well under 200 ms; the margin is for a busy machine.)
const PROMPT: Duration = Duration::from_millis(400);

// ---------------------------------------------------------------- a transport that misbehaves

#[derive(Default)]
struct Faults {
    /// `roster()` of these notebooks fails: unreachable this many times.
    roster_unreachable: HashMap<Uuid, u32>,
    /// `roster()` of these notebooks answers 500, always.
    roster_500: HashSet<Uuid>,
    /// These calls never end.
    hang: HashSet<&'static str>,
    hanging: u32,
    refuse_blobs: bool,
    blobs: Vec<String>,
    /// The server deleted the batches up to this one.
    compacted: u64,
    connects: Vec<Instant>,
    /// Into the engine, as if the server said it.
    inject: Option<tokio::sync::mpsc::Sender<ServerMsg>>,
}

#[derive(Clone)]
struct Flaky {
    inner: MemoryTransport,
    f: Arc<Mutex<Faults>>,
}

impl Flaky {
    fn new(inner: MemoryTransport) -> Flaky {
        Flaky { inner, f: Default::default() }
    }

    fn set(&self, f: impl FnOnce(&mut Faults)) {
        f(&mut self.f.lock().unwrap())
    }

    async fn point(&self, what: &'static str) {
        let hang = {
            let mut f = self.f.lock().unwrap();
            let h = f.hang.contains(what);
            f.hanging += u32::from(h);
            h
        };
        if hang {
            std::future::pending::<()>().await;
        }
    }

    fn hanging(&self) -> u32 {
        self.f.lock().unwrap().hanging
    }

    async fn say(&self, m: ServerMsg) {
        let tx = self.f.lock().unwrap().inject.clone().unwrap();
        tx.send(m).await.unwrap();
    }
}

impl Transport for Flaky {
    async fn connect(&self) -> anyhow::Result<Channels> {
        self.set(|f| f.connects.push(Instant::now()));
        let mut ch = self.inner.connect().await?;
        let (tx, rx) = tokio::sync::mpsc::channel(1024);
        self.set(|f| f.inject = Some(tx.clone()));
        let f = self.f.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    m = ch.rx.recv() => match m {
                        Some(m) => {
                            if tx.send(m).await.is_err() {
                                break;
                            }
                        }
                        None => break,
                    },
                    _ = tx.closed() => break,
                }
            }
            // The engine sees the end when both senders are gone.
            let mut f = f.lock().unwrap();
            if f.inject.as_ref().is_some_and(|i| i.same_channel(&tx)) {
                f.inject = None;
            }
        });
        Ok(Channels { tx: ch.tx, rx })
    }

    async fn create_notebook(&self, req: CreateNotebook) -> anyhow::Result<()> {
        self.inner.create_notebook(req).await
    }

    async fn roster(&self, nb: Uuid) -> anyhow::Result<RosterBundle> {
        self.point("roster").await;
        {
            let mut f = self.f.lock().unwrap();
            if let Some(n) = f.roster_unreachable.get_mut(&nb).filter(|n| **n > 0) {
                *n -= 1;
                return Err(Unreachable("GET roster: reset".into()).into());
            }
            if f.roster_500.contains(&nb) {
                return Err(HttpError { status: 500, message: "broken".into() }.into());
            }
        }
        self.inner.roster(nb).await
    }

    async fn put_roster(&self, nb: Uuid, req: PutRoster) -> anyhow::Result<()> {
        self.inner.put_roster(nb, req).await
    }

    async fn member_keys(&self, nb: Uuid) -> anyhow::Result<MemberKeys> {
        self.inner.member_keys(nb).await
    }

    async fn batches_after(&self, nb: Uuid, after: u64) -> anyhow::Result<BatchPage> {
        self.point("batches_after").await;
        let mut p = self.inner.batches_after(nb, after).await?;
        let gone = self.f.lock().unwrap().compacted;
        p.batches.retain(|b| b.seq > gone);
        p.compacted_upto = gone;
        Ok(p)
    }

    async fn get_snapshot(&self, nb: Uuid, key: &str) -> anyhow::Result<Option<Vec<u8>>> {
        self.point("get_snapshot").await;
        self.inner.get_snapshot(nb, key).await
    }

    async fn put_snapshot(&self, nb: Uuid, key: &str, sealed: Vec<u8>) -> anyhow::Result<()> {
        self.inner.put_snapshot(nb, key, sealed).await
    }

    async fn delete_notebook(&self, nb: Uuid) -> anyhow::Result<()> {
        self.inner.delete_notebook(nb).await
    }

    async fn get_blob(&self, nb: Uuid, blob: &str) -> anyhow::Result<Option<Vec<u8>>> {
        self.inner.get_blob(nb, blob).await
    }

    async fn put_blob(&self, nb: Uuid, blob: &str, sealed: Vec<u8>) -> anyhow::Result<()> {
        self.point("put_blob").await;
        if self.f.lock().unwrap().refuse_blobs {
            return Err(Rejected(Reject::QuotaExceeded { quota: 1, used: 1 }).into());
        }
        self.inner.put_blob(nb, blob, sealed).await?;
        self.set(|f| f.blobs.push(blob.to_string()));
        Ok(())
    }

    async fn purge(&self, nb: Uuid, p: folio_cloud_proto::api::SignedPurge) -> anyhow::Result<()> {
        self.inner.purge(nb, p).await
    }

    async fn put_used(&self, nb: Uuid, used: folio_cloud_proto::api::UsedBlobs) -> anyhow::Result<folio_cloud_proto::api::UsedReply> {
        self.inner.put_used(nb, used).await
    }
}

// ---------------------------------------------------------------- one account, its devices, its notebooks

struct World {
    dir: tempfile::TempDir,
    hub: MemoryHub,
    account: Uuid,
    id: Identity,
    devices: Vec<ListedDevice>,
}

struct Dev {
    name: &'static str,
    device: Arc<Device>,
    t: Flaky,
    cfg: EngineConfig,
}

impl World {
    fn new() -> World {
        World { dir: tempfile::tempdir().unwrap(), hub: MemoryHub::new(), account: Uuid::new_v4(), id: Identity::generate(), devices: Vec::new() }
    }

    fn device(&mut self, name: &'static str) -> Dev {
        let device = Arc::new(Device::load_or_create(Box::new(FileKeyStore::in_data_dir(&self.dir.path().join(name)))).unwrap());
        self.devices.push(ListedDevice { id: device.id(), ed25519: device.public_key(), added_ms: 0, x25519: None });
        let list = DeviceList { account: self.account, version: self.devices.len() as u64, devices: self.devices.clone(), removed: vec![] };
        self.hub.set_device_list(self.account, list.sign(&self.id.ed25519));
        let mut cfg = EngineConfig::new(self.account, "");
        cfg.batch_delay = Duration::from_millis(20);
        cfg.tick = Duration::from_millis(10);
        cfg.maintenance_every = Duration::from_millis(50);
        cfg.backoff_min = Duration::from_millis(20);
        cfg.backoff_max = Duration::from_millis(100);
        cfg.retry_refused = Duration::from_millis(200);
        Dev { name, device, t: Flaky::new(self.hub.transport(self.account)), cfg }
    }

    fn access(&self) -> NotebookAccess {
        let x = folio_cloud_proto::crypto::X25519Pair::from_secret(self.id.x25519.secret()).unwrap();
        NotebookAccess { account: self.account, recipient: Arc::new(x), kind: Recipient::Identity, identity_ed25519: self.id.ed25519.public() }
    }

    fn opts(d: &Dev) -> StoreOptions {
        StoreOptions { synchronous: Synchronous::Off, device: Some(d.device.id().to_string()), ..Default::default() }
    }

    fn local(&self, d: &Dev, file: &str) -> Arc<Mutex<Store>> {
        Arc::new(Mutex::new(Store::create(self.dir.path().join(format!("{}-{file}.db", d.name)), World::opts(d)).unwrap()))
    }

    fn sync(&self, nb: Uuid, s: &Arc<Mutex<Store>>) -> NotebookSync {
        NotebookSync { notebook: nb, access: self.access(), store: s.clone() }
    }

    async fn publish(&self, d: &Dev, s: &Arc<Mutex<Store>>) -> Uuid {
        let nb = Uuid::new_v4();
        let nk = NotebookKey::generate();
        let r = Roster::new(nb, self.account, self.id.public(), None, &nk);
        let envelopes = roster::envelopes_for(&r, &nk, 1).unwrap().into_iter().map(|(account, sealed)| EnvelopePut { account, epoch: 1, sealed }).collect();
        let create = CreateNotebook { notebook: nb, roster: r.sign(self.account, &self.id.ed25519), envelopes, slots: Vec::new() };
        folio_sync::bootstrap::publish(&d.t, &d.device, &d.cfg, self.sync(nb, s), create).await.unwrap();
        nb
    }

    async fn join(&self, d: &Dev, nb: Uuid) -> Arc<Mutex<Store>> {
        let path = self.dir.path().join(format!("{}-{nb}.db", d.name));
        folio_sync::bootstrap::join(&d.t, &d.device, &d.cfg, nb, self.access(), {
            let (p, o) = (path.clone(), World::opts(d));
            move || Store::create(p, o)
        }, None).await.unwrap()
    }

    fn start(&self, d: &Dev) -> Engine {
        Engine::start(d.t.clone(), d.device.clone(), d.cfg.clone())
    }
}

async fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + T;
    while !f() {
        assert!(Instant::now() < end, "never: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn with<R>(s: &Arc<Mutex<Store>>, f: impl FnOnce(&mut Store) -> R) -> R {
    f(&mut s.lock().unwrap())
}

fn text(s: &Arc<Mutex<Store>>, page: &str) -> String {
    with(s, |s| s.load_blocks(page).unwrap_or_default().into_iter().map(|b| b.text).collect::<Vec<_>>().join("|"))
}

fn same(a: &Arc<Mutex<Store>>, b: &Arc<Mutex<Store>>) -> bool {
    with(a, |s| s.crdt_digest().unwrap()) == with(b, |s| s.crdt_digest().unwrap())
}

fn block(id: &str, kind: &str, text: &str, extra: serde_json::Value) -> Block {
    let serde_json::Value::Object(m) = extra else { panic!("an object") };
    Block { id: id.into(), kind: kind.into(), text: text.into(), depth: 0, checked: None, extra: m.into_iter().collect() }
}

fn up_to_date(e: &Engine) -> bool {
    e.status().borrow().state == SyncState::UpToDate
}

/// An attachment and a block that shows it.
fn add_image(s: &Arc<Mutex<Store>>, page: &str, id: &str, bytes: &[u8]) -> String {
    with(s, |s| {
        let a = s.add_attachment_bytes(bytes, Some("i.png"), Some("image/png")).unwrap();
        s.insert_block(page, None, None, &block(id, "image", &a.v1_relative_path(), serde_json::json!({}))).unwrap();
        a.hash
    })
}

/// With one open, the others still take what comes at once and send what is written in them, a moment later.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_notebooks_that_are_not_open_are_synced_too() {
    let mut w = World::new();
    let (a, b) = (w.device("a"), w.device("b"));
    let (mut nbs, ea, eb) = (Vec::new(), w.start(&a), w.start(&b));
    for f in ["open", "closed"] {
        let s = w.local(&a, f);
        let page = with(&s, |s| s.create_page(None, "P").unwrap().id);
        let nb = w.publish(&a, &s).await;
        let t = w.join(&b, nb).await;
        ea.attach(w.sync(nb, &s)).await.unwrap();
        eb.attach(w.sync(nb, &t)).await.unwrap();
        nbs.push((nb, page, s, t));
    }
    eb.set_open(Some(nbs[0].0));
    until("both are up to date", || up_to_date(&ea) && up_to_date(&eb)).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    for (i, (_, page, s, t)) in nbs.iter().enumerate() {
        with(s, |s| s.insert_block(page, None, None, &block("from-a", "paragraph", "a", serde_json::json!({}))).unwrap());
        let at = Instant::now();
        until("it came", || text(t, page).contains('a')).await;
        assert!(at.elapsed() < Duration::from_millis(1500), "notebook {i}: {:?}", at.elapsed());
        with(t, |s| s.insert_block(page, None, None, &block("from-b", "paragraph", "b", serde_json::json!({}))).unwrap());
        until("it went", || text(s, page).contains('b')).await;
        assert!(same(s, t));
    }
    // Asked to look now, it does not wait.
    let (_, page, s, t) = &nbs[1];
    tokio::time::sleep(Duration::from_millis(300)).await;
    with(t, |s| s.insert_block(page, None, None, &block("from-b2", "paragraph", "c", serde_json::json!({}))).unwrap());
    let at = Instant::now();
    eb.nudge();
    until("it went at once", || text(s, page).contains('c')).await;
    assert!(at.elapsed() < Duration::from_millis(1500), "{:?}", at.elapsed());
}

// ---------------------------------------------------------------- 0: the mailbox of a locked notebook

/// Two devices with the same notebook, attached and up to date. `b` is the one that locks it.
struct Pair {
    w: World,
    a: Dev,
    b: Dev,
    nb: Uuid,
    page: String,
    sa: Arc<Mutex<Store>>,
    sb: Arc<Mutex<Store>>,
    ea: Engine,
    eb: Engine,
    /// The folder of the notebook in `b`.
    dir: std::path::PathBuf,
}

impl Pair {
    async fn new() -> Pair {
        let mut w = World::new();
        let (a, b) = (w.device("a"), w.device("b"));
        let sa = w.local(&a, "n");
        let page = with(&sa, |s| s.create_page(None, "P").unwrap().id);
        let nb = w.publish(&a, &sa).await;
        let sb = w.join(&b, nb).await;
        let (ea, eb) = (w.start(&a), w.start(&b));
        ea.attach(w.sync(nb, &sa)).await.unwrap();
        eb.attach(w.sync(nb, &sb)).await.unwrap();
        until("both are up to date", || up_to_date(&ea) && up_to_date(&eb)).await;
        let dir = w.dir.path().join("b-notebook");
        std::fs::create_dir_all(&dir).unwrap();
        Pair { w, a, b, nb, page, sa, sb, ea, eb, dir }
    }

    /// Written in `b`, and locked before it could go.
    async fn write_and_lock(&self, texts: &[&str]) {
        self.eb.detach(self.nb).await.unwrap();
        for t in texts {
            self.write(&self.sb, t);
        }
        self.eb.box_up(self.w.sync(self.nb, &self.sb), &self.dir).await.unwrap();
        assert!(mailbox::exists(&self.dir));
    }

    fn write(&self, s: &Arc<Mutex<Store>>, t: &str) {
        with(s, |s| s.insert_block(&self.page, None, None, &block(t, "paragraph", t, serde_json::json!({}))).unwrap());
    }

    async fn round(&self) -> anyhow::Result<Option<BoxState>> {
        self.eb.box_round(&self.b.t, self.nb, &self.dir).await
    }

    /// Unlock it in a Folio that starts with no connection: only what the mailbox has.
    async fn unlock_offline(&mut self) {
        self.w.hub.set_online(false);
        self.eb.shutdown().await;
        self.eb = self.w.start(&self.b);
        self.eb.attach_boxed(self.eb.ticket(), self.w.sync(self.nb, &self.sb), Some(&self.dir)).await.unwrap();
        assert!(std::fs::read_dir(&self.dir).unwrap().next().is_none(), "nothing is left of it");
    }

    async fn end_the_same(&self) {
        self.w.hub.set_online(true);
        until("the same everywhere", || up_to_date(&self.ea) && up_to_date(&self.eb) && same(&self.sa, &self.sb)).await;
        assert_eq!(with(&self.sb, |s| s.sync_outbox_pending().unwrap().entries), 0);
        self.ea.shutdown().await;
        self.eb.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_notebook_goes_on_syncing() {
    let mut p = Pair::new().await;
    let picture = with(&p.sb, |s| s.add_attachment_bytes(b"picture", Some("i.png"), Some("image/png")).unwrap());
    p.eb.detach(p.nb).await.unwrap();
    with(&p.sb, |s| s.insert_block(&p.page, None, None, &block("img", "image", &picture.v1_relative_path(), serde_json::json!({}))).unwrap());
    p.write_and_lock(&["from b"]).await;
    // Nothing of it can be read in its folder.
    for f in std::fs::read_dir(p.dir.join(mailbox::DIR)).unwrap() {
        let b = std::fs::read(f.unwrap().path()).unwrap();
        assert!(!b.windows(6).any(|w| w == b"from b") && !b.windows(7).any(|w| w == b"picture"));
    }
    // What was pending goes out with the notebook locked: the text and the picture.
    assert_eq!(p.round().await.unwrap().unwrap().to_send, 0);
    until("A has it", || text(&p.sa, &p.page).contains("from b") && with(&p.sa, |s| s.attachment_info(&picture.hash).unwrap().is_some())).await;
    // What others write is kept.
    let head = p.w.hub.head(p.nb);
    p.write(&p.sa, "from a");
    until("A sent it", || p.w.hub.head(p.nb) > head && up_to_date(&p.ea)).await;
    let kept = p.round().await.unwrap().unwrap();
    assert_eq!(kept.kept as u64, p.w.hub.head(p.nb) - head + 1, "its own batch comes back too");
    assert_eq!(p.round().await.unwrap().unwrap(), kept, "and again nothing");
    assert!(!text(&p.sb, &p.page).contains("from a"));
    // Unlocked, it is there before there is a connection, and nothing is left to send.
    let head = p.w.hub.head(p.nb);
    p.unlock_offline().await;
    assert!(text(&p.sb, &p.page).contains("from a"));
    assert!(same(&p.sa, &p.sb));
    assert_eq!(with(&p.sb, |s| s.sync_outbox_pending().unwrap().entries), 0);
    p.end_the_same().await;
    assert_eq!(p.w.hub.head(p.nb), head, "nothing went twice");
    assert_eq!(p.b.t.f.lock().unwrap().blobs.len(), 1, "nor the picture");
}

/// A round cut off after the server stored a batch and before it was written down, and a mailbox lost whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mailbox_cut_off_or_lost_loses_nothing() {
    let mut p = Pair::new().await;
    p.b.cfg.max_change_bytes = 1; // each change its own batch
    p.eb.shutdown().await;
    p.eb = p.w.start(&p.b);
    p.write_and_lock(&["one", "two", "three"]).await;
    let head = p.w.hub.head(p.nb);
    p.w.hub.set_online(false);
    assert!(p.round().await.is_err(), "it cannot send them");
    // It must know it is alone first, or «connected» would be what it said before.
    until("cut off", || p.eb.status().borrow().state != SyncState::UpToDate).await;
    p.w.hub.set_online(true);
    until("connected", || p.eb.status().borrow().state == SyncState::UpToDate).await;
    assert_eq!(p.round().await.unwrap().unwrap().to_send, 0);
    let sent = p.w.hub.head(p.nb) - head;
    assert!(sent >= 3, "{sent}");
    // Only the first two are known to have gone.
    let done = p.dir.join(mailbox::DIR).join("done");
    let b = std::fs::read(&done).unwrap();
    std::fs::write(&done, &b[..b.len() / sent as usize * 2 + 3]).unwrap();
    p.unlock_offline().await;
    assert!(with(&p.sb, |s| s.sync_outbox_pending().unwrap().entries) > 0);
    p.w.hub.set_online(true);
    until("A has all", || ["one", "two", "three"].iter().all(|t| text(&p.sa, &p.page).contains(t))).await;
    until("up to date", || up_to_date(&p.eb)).await;
    // Lost whole.
    p.write_and_lock(&["four"]).await;
    std::fs::remove_dir_all(p.dir.join(mailbox::DIR)).unwrap();
    assert_eq!(p.round().await.unwrap(), None);
    p.eb.attach_boxed(p.eb.ticket(), p.w.sync(p.nb, &p.sb), Some(&p.dir)).await.unwrap();
    until("A has the fourth", || text(&p.sa, &p.page).contains("four")).await;
    p.end_the_same().await;
}

/// The writer joined the account after the notebook was locked. If the mailbox could not ask who it is, its batches
/// are not refused: they wait for the server.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mailbox_with_batches_of_a_new_device() {
    for told in [true, false] {
        let mut p = Pair::new().await;
        p.write_and_lock(&[]).await;
        let c = p.w.device("c");
        let sc = p.w.join(&c, p.nb).await;
        let ec = p.w.start(&c);
        ec.attach(p.w.sync(p.nb, &sc)).await.unwrap();
        p.write(&sc, "from c");
        until("A has it", || text(&p.sa, &p.page).contains("from c")).await;
        if !told {
            p.b.t.set(|f| {
                f.roster_unreachable.insert(p.nb, 1);
            });
        }
        assert_eq!(p.round().await.is_ok(), told);
        p.unlock_offline().await;
        assert_eq!(text(&p.sb, &p.page).contains("from c"), told);
        p.w.hub.set_online(true);
        until("it comes", || text(&p.sb, &p.page).contains("from c")).await;
        ec.stop().await;
        p.end_the_same().await;
    }
}

/// The server deleted what the mailbox had not got yet: it takes the whole notebook.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mailbox_older_than_the_history_takes_the_snapshot() {
    let mut p = Pair::new().await;
    p.write_and_lock(&["from b"]).await;
    p.write(&p.sa, "before");
    until("A sent it", || up_to_date(&p.ea) && p.w.hub.head(p.nb) > 0).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let upto = p.w.hub.head(p.nb);
    p.a.t.say(ServerMsg::NeedSnapshot { notebook: p.nb, doc_key: folio_cloud_proto::wire::WHOLE_NOTEBOOK.into(), upto }).await;
    let t = p.b.t.clone();
    let end = Instant::now() + T;
    while t.inner.get_snapshot(p.nb, folio_cloud_proto::wire::WHOLE_NOTEBOOK).await.unwrap().is_none_or(|s| folio_cloud_proto::seal::parse(&s).unwrap().header.counter < upto) {
        assert!(Instant::now() < end, "never: the snapshot");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    p.b.t.set(|f| f.compacted = upto);
    p.write(&p.sa, "after");
    until("A sent it too", || p.w.hub.head(p.nb) > upto).await;
    assert_eq!(p.round().await.unwrap().unwrap().to_send, 0);
    p.unlock_offline().await;
    let t = text(&p.sb, &p.page);
    assert!(t.contains("before") && t.contains("after") && t.contains("from b"), "{t}");
    p.end_the_same().await;
}

/// What the server refuses stays in the notebook; what waits for the network when it is unlocked does no harm; and a
/// mailbox of another device is not opened.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mailbox_refused_left_halfway_or_of_another() {
    let mut p = Pair::new().await;
    let picture = with(&p.sb, |s| s.add_attachment_bytes(b"picture", Some("i.png"), Some("image/png")).unwrap());
    p.eb.detach(p.nb).await.unwrap();
    with(&p.sb, |s| s.insert_block(&p.page, None, None, &block("img", "image", &picture.v1_relative_path(), serde_json::json!({}))).unwrap());
    p.write_and_lock(&["from b"]).await;
    p.b.t.set(|f| f.refuse_blobs = true);
    p.round().await.unwrap().unwrap();
    until("the text went", || text(&p.sa, &p.page).contains("from b")).await;
    p.b.t.set(|f| f.refuse_blobs = false);
    p.round().await.unwrap().unwrap();
    assert!(p.b.t.f.lock().unwrap().blobs.is_empty(), "it is not sent again and again");
    // Unlocked while a round waits for the server.
    p.b.t.set(|f| {
        f.hang.insert("batches_after");
    });
    let round = {
        let (t, dir, nb) = (p.b.t.clone(), p.dir.clone(), p.nb);
        let eb = Arc::new(std::mem::replace(&mut p.eb, p.w.start(&p.b)));
        tokio::spawn(async move { eb.box_round(&t, nb, &dir).await })
    };
    until("it waits", || p.b.t.hanging() > 0).await;
    p.eb.attach_boxed(p.eb.ticket(), p.w.sync(p.nb, &p.sb), Some(&p.dir)).await.unwrap();
    until("the picture goes now", || p.b.t.f.lock().unwrap().blobs.len() == 1).await;
    round.abort();
    let _ = round.await;
    p.b.t.set(|f| f.hang.clear());
    until("up to date", || up_to_date(&p.eb)).await;
    // Of another device: thrown away, and the change goes as ever.
    p.write_and_lock(&["later"]).await;
    let c = p.w.device("c");
    let ec = p.w.start(&c);
    assert_eq!(ec.box_round(&c.t, p.nb, &p.dir).await.unwrap(), None);
    ec.stop().await;
    let f = p.dir.join(mailbox::DIR).join("box.json");
    let m = std::fs::read_to_string(&f).unwrap().replace(&p.b.device.id().to_string(), &c.device.id().to_string());
    std::fs::write(&f, m).unwrap();
    p.unlock_offline().await;
    assert!(with(&p.sb, |s| s.sync_outbox_pending().unwrap().entries) > 0);
    p.end_the_same().await;
    assert!(text(&p.sa, &p.page).contains("later"));
}

// ---------------------------------------------------------------- 1: attachments

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_attachment_refused_before_a_restart_goes_up() {
    let mut w = World::new();
    let mut a = w.device("a");
    a.cfg.retry_refused = Duration::from_secs(3600);
    let s = w.local(&a, "n");
    let page = with(&s, |s| s.create_page(None, "P").unwrap().id);
    let nb = w.publish(&a, &s).await;
    a.t.set(|f| f.refuse_blobs = true);
    let e = w.start(&a);
    e.attach(w.sync(nb, &s)).await.unwrap();
    add_image(&s, &page, "i1", b"picture one");
    e.nudge();
    until("the text went and the refusal shows", || with(&s, |s| s.sync_outbox_pending().unwrap().entries) == 0 && matches!(e.status().borrow().state, SyncState::Error { .. })).await;
    e.stop().await;
    // Folio is closed and opened: nothing new to send.
    a.t.set(|f| f.refuse_blobs = false);
    let e = w.start(&a);
    e.attach(w.sync(nb, &s)).await.unwrap();
    until("the image goes up", || a.t.f.lock().unwrap().blobs.len() == 1).await;
    until("up to date", || up_to_date(&e)).await;
    e.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_notebook_published_with_images_sends_them() {
    let mut w = World::new();
    let (a, b) = (w.device("a"), w.device("b"));
    let s = w.local(&a, "n");
    let page = with(&s, |s| s.create_page(None, "P").unwrap().id);
    let hashes: Vec<String> = (0..5).map(|i| add_image(&s, &page, &format!("i{i}"), format!("picture {i}").as_bytes())).collect();
    let nb = w.publish(&a, &s).await;
    assert_eq!(with(&s, |s| s.sync_outbox_pending().unwrap().entries), 0);
    let e = w.start(&a);
    e.attach(w.sync(nb, &s)).await.unwrap();
    let sb = w.join(&b, nb).await;
    let eb = w.start(&b);
    eb.attach(w.sync(nb, &sb)).await.unwrap();
    until("B has every image", || with(&sb, |s| hashes.iter().all(|h| s.attachment_info(h).unwrap().is_some()))).await;
    until("up to date", || up_to_date(&e) && up_to_date(&eb)).await;
    assert_eq!(a.t.f.lock().unwrap().blobs.len(), 5, "each once");
    e.stop().await;
    eb.stop().await;
}

/// A meeting's recording stays on its device: the page, the transcript and the images do not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_recording_does_not_leave_its_device() {
    let mut w = World::new();
    let (a, b) = (w.device("a"), w.device("b"));
    let s = w.local(&a, "n");
    let page = with(&s, |s| s.create_page(None, "P").unwrap().id);
    let nb = w.publish(&a, &s).await;
    let sb = w.join(&b, nb).await;
    let (ea, eb) = (w.start(&a), w.start(&b));
    ea.attach(w.sync(nb, &s)).await.unwrap();
    eb.attach(w.sync(nb, &sb)).await.unwrap();
    let audio = with(&s, |s| {
        let r = s.add_attachment_bytes(b"RIFF synthetic", Some("m.wav"), Some("audio/wav")).unwrap();
        let m = block("m", "meeting_note", "Speaker 1: the transcript", serde_json::json!({ "url": r.v1_relative_path(), "meetingNoteTitle": "M" }));
        s.insert_block(&page, None, None, &m).unwrap();
        r.hash
    });
    let image = add_image(&s, &page, "i", b"picture");
    ea.nudge();
    until("B has the image and the transcript", || text(&sb, &page).contains("the transcript") && with(&sb, |s| s.attachment_info(&image).unwrap().is_some())).await;
    until("up to date", || up_to_date(&ea) && up_to_date(&eb)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(up_to_date(&ea) && up_to_date(&eb));
    assert_eq!(a.t.f.lock().unwrap().blobs.len(), 1, "only the image reached the server");
    // B's block still says there is a recording; the file is not there, and opening it says so.
    with(&sb, |s| {
        let m = s.load_blocks(&page).unwrap().into_iter().find(|b| b.id == "m").unwrap();
        assert!(m.extra["url"].as_str().unwrap().contains(&audio));
        assert!(s.attachment_info(&audio).unwrap().is_none());
        assert!(s.open_attachment_seekable(&audio).is_err());
    });
    assert!(with(&s, |s| s.read_attachment(&audio).is_ok()), "it is still where it was recorded");
    ea.stop().await;
    eb.stop().await;
}

// ---------------------------------------------------------------- 2: big changes

/// Words nobody can compress much.
fn prose(n: usize, seed: u64) -> String {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut s = String::with_capacity(n);
    while s.len() < n {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        s.push(if x % 7 == 0 { ' ' } else { char::from(if x & 8 == 0 { b'a' } else { b'A' } + ((x >> 32) % 26) as u8) });
    }
    s
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_very_big_page_and_what_comes_after_it_arrive() {
    let mut w = World::new();
    let (a, b) = (w.device("a"), w.device("b"));
    let s = w.local(&a, "n");
    let page = with(&s, |s| s.create_page(None, "P").unwrap().id);
    let nb = w.publish(&a, &s).await;
    let sb = w.join(&b, nb).await;
    let (ea, eb) = (w.start(&a), w.start(&b));
    ea.attach(w.sync(nb, &s)).await.unwrap();
    eb.attach(w.sync(nb, &sb)).await.unwrap();
    let head = w.hub.head(nb);
    with(&s, |s| {
        // One text of over 10 MB, and a page of many blocks in one go.
        s.update_block_text(&page, &format!("{page}_b0"), &prose(10_100_000, 3)).unwrap();
        let blocks = (0..3000).map(|i| block(&format!("k{i}"), "paragraph", &prose(1000, i + 10), serde_json::json!({}))).collect();
        let big = folio_store::NewPage { id: "bulk".into(), parent: None, title: "Bulk".into(), emoji: None, extra: Default::default(), blocks, attachment_refs: Vec::new() };
        s.insert_pages(&[big], &|| false).unwrap();
        s.create_page(None, "After").unwrap();
    });
    ea.nudge();
    // Cut the line half way.
    until("some parts went", || w.hub.head(nb) >= head + 4).await;
    w.hub.set_online(false);
    tokio::time::sleep(Duration::from_millis(100)).await;
    w.hub.set_online(true);
    let end = Instant::now() + Duration::from_secs(600);
    while !(with(&s, |s| s.sync_outbox_pending().unwrap().entries) == 0 && same(&s, &sb)) {
        assert!(Instant::now() < end, "B never got it all: {:?}", ea.status().borrow().clone());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(with(&sb, |s| s.check_crdt_consistency().unwrap()).is_empty());
    assert!(text(&s, &page) == text(&sb, &page) && text(&s, "bulk") == text(&sb, "bulk"));
    until("up to date", || up_to_date(&ea) && up_to_date(&eb)).await;
    ea.stop().await;
    eb.stop().await;
}

// ---------------------------------------------------------------- 4 and 5: one notebook's trouble, and the line's

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_batch_of_an_unknown_device_waits_for_the_roster() {
    let mut w = World::new();
    let (a, b) = (w.device("a"), w.device("b"));
    let s = w.local(&a, "n");
    let page = with(&s, |s| s.create_page(None, "P").unwrap().id);
    let nb = w.publish(&a, &s).await;
    let sb = w.join(&b, nb).await;
    let eb = w.start(&b);
    eb.attach(w.sync(nb, &sb)).await.unwrap();
    until("up to date", || up_to_date(&eb)).await;
    // A third device, which B has not heard of, writes; B cannot ask who it is.
    let c = w.device("c");
    let sc = w.join(&c, nb).await;
    b.t.set(|f| {
        f.roster_unreachable.insert(nb, 3);
    });
    let seen = b.t.f.lock().unwrap().connects.len();
    let ec = w.start(&c);
    ec.attach(w.sync(nb, &sc)).await.unwrap();
    let before = eb.status().borrow().notebooks[&nb].cursor;
    with(&sc, |s| s.update_block_text(&page, &format!("{page}_b0"), "from c").unwrap());
    ec.nudge();
    until("B's line drops", || b.t.f.lock().unwrap().connects.len() > seen).await;
    let st = eb.status().borrow().notebooks[&nb].cursor;
    assert!(st == before || text(&sb, &page) == "from c", "the cursor passed a batch that was not applied");
    until("the text arrives", || text(&sb, &page) == "from c").await;
    until("up to date", || up_to_date(&eb)).await;
    eb.stop().await;
    ec.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_broken_notebook_does_not_stop_the_other() {
    let mut w = World::new();
    let (a, b) = (w.device("a"), w.device("b"));
    let (s1, s2) = (w.local(&a, "1"), w.local(&a, "2"));
    let p1 = with(&s1, |s| s.create_page(None, "P").unwrap().id);
    let p2 = with(&s2, |s| s.create_page(None, "P").unwrap().id);
    let (n1, n2) = (w.publish(&a, &s1).await, w.publish(&a, &s2).await);
    let (b1, b2) = (w.join(&b, n1).await, w.join(&b, n2).await);
    let eb = w.start(&b);
    eb.attach(w.sync(n1, &b1)).await.unwrap();
    eb.attach(w.sync(n2, &b2)).await.unwrap();
    until("up to date", || up_to_date(&eb)).await;
    b.t.set(|f| {
        f.roster_500.insert(n1);
    });
    let c = w.device("c");
    let (c1, c2) = (w.join(&c, n1).await, w.join(&c, n2).await);
    let ec = w.start(&c);
    ec.attach(w.sync(n1, &c1)).await.unwrap();
    ec.attach(w.sync(n2, &c2)).await.unwrap();
    let connects = b.t.f.lock().unwrap().connects.len();
    let cursor = eb.status().borrow().notebooks[&n1].cursor;
    for i in 0..5 {
        with(&c1, |s| s.update_block_text(&p1, &format!("{p1}_b0"), &format!("one {i}")).unwrap());
        with(&c2, |s| s.update_block_text(&p2, &format!("{p2}_b0"), &format!("two {i}")).unwrap());
        ec.nudge();
        until("the healthy one goes on", || text(&b2, &p2) == format!("two {i}")).await;
    }
    until("the broken one says so", || eb.status().borrow().notebooks[&n1].error.is_some()).await;
    assert_eq!(eb.status().borrow().notebooks[&n1].cursor, cursor, "nothing of it was skipped");
    assert_eq!(b.t.f.lock().unwrap().connects.len(), connects, "the same connection all along");
    // The same when connecting: the broken one is left out.
    w.hub.set_online(false);
    until("offline", || matches!(eb.status().borrow().state, SyncState::Offline { .. })).await;
    w.hub.set_online(true);
    until("connected again", || b.t.f.lock().unwrap().connects.len() > connects && !matches!(eb.status().borrow().state, SyncState::Offline { .. })).await;
    with(&c2, |s| s.update_block_text(&p2, &format!("{p2}_b0"), "two again").unwrap());
    ec.nudge();
    until("the healthy one goes on", || text(&b2, &p2) == "two again").await;
    let connects = b.t.f.lock().unwrap().connects.len();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(b.t.f.lock().unwrap().connects.len(), connects);
    // Mended: everything that was waiting arrives.
    b.t.set(|f| f.roster_500.clear());
    until("the broken one catches up", || text(&b1, &p1) == "one 4").await;
    until("up to date", || up_to_date(&eb)).await;
    eb.stop().await;
    ec.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_wait_starts_over_after_a_connection() {
    let mut w = World::new();
    let mut a = w.device("a");
    a.cfg.backoff_min = Duration::from_millis(20);
    a.cfg.backoff_max = Duration::from_secs(60);
    w.hub.set_online(false);
    let e = w.start(&a);
    // Long enough for the next wait to be of more than a second.
    until("many attempts", || a.t.f.lock().unwrap().connects.len() >= 7).await;
    w.hub.set_online(true);
    until("connected", || e.status().borrow().state == SyncState::UpToDate).await;
    let n = a.t.f.lock().unwrap().connects.len();
    let cut = Instant::now();
    w.hub.set_online(false);
    w.hub.set_online(true);
    until("connected again", || a.t.f.lock().unwrap().connects.len() > n).await;
    assert!(cut.elapsed() < Duration::from_millis(500), "waited {:?}", cut.elapsed());
    e.stop().await;
}

// ---------------------------------------------------------------- 8: tickets

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_late_attach_does_not_touch_a_newer_one() {
    let mut w = World::new();
    let a = w.device("a");
    let s = w.local(&a, "n");
    let page = with(&s, |s| s.create_page(None, "P").unwrap().id);
    let nb = w.publish(&a, &s).await;
    let path = w.dir.path().join("a-n.db");
    drop(s);
    let open = || Arc::new(Mutex::new(Store::open(&path, World::opts(&a)).unwrap()));
    let e = w.start(&a);
    // Opened, closed and opened again; the first attach is slow.
    let (old, new) = (e.ticket(), e.ticket());
    let (s_old, s_new) = (open(), open());
    e.attach_as(new, w.sync(nb, &s_new)).await.unwrap();
    assert!(e.attach_as(old, w.sync(nb, &s_old)).await.is_err());
    assert_eq!(Arc::strong_count(&s_old), 1);
    e.detach_as(nb, old).await.unwrap();
    assert!(e.status().borrow().notebooks.contains_key(&nb), "the newer one stays");
    let head = w.hub.head(nb);
    with(&s_new, |s| s.update_block_text(&page, &format!("{page}_b0"), "still syncing").unwrap());
    e.nudge();
    until("it goes up", || w.hub.head(nb) > head).await;
    // The other order: a newer one takes the place of one still there.
    let s3 = open();
    e.attach(w.sync(nb, &s3)).await.unwrap();
    assert_eq!(Arc::strong_count(&s_new), 1, "the earlier store is let go of");
    e.detach_as(nb, new).await.unwrap();
    assert!(e.status().borrow().notebooks.contains_key(&nb));
    // Let go of before it came: it does not come back.
    let late = e.ticket();
    e.detach_as(nb, late).await.unwrap();
    assert!(e.attach_as(late, w.sync(nb, &s_old)).await.is_err());
    let late = e.ticket();
    e.detach(nb).await.unwrap();
    assert!(e.attach_as(late, w.sync(nb, &s_old)).await.is_err());
    assert!(e.status().borrow().notebooks.is_empty());
    assert_eq!((Arc::strong_count(&s3), Arc::strong_count(&s_old)), (1, 1));
    e.stop().await;
}

// ---------------------------------------------------------------- 9: letting go at once

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn letting_go_does_not_wait_for_the_network() {
    for what in ["get_snapshot", "put_blob", "roster"] {
        for stop in [false, true] {
            let mut w = World::new();
            let (a, b) = (w.device("a"), w.device("b"));
            let s = w.local(&a, "n");
            let page = with(&s, |s| s.create_page(None, "P").unwrap().id);
            let nb = w.publish(&a, &s).await;
            let sb = w.join(&b, nb).await;
            let e = w.start(&b);
            e.attach(w.sync(nb, &sb)).await.unwrap();
            until("up to date", || up_to_date(&e)).await;
            b.t.set(|f| {
                f.hang.insert(what);
            });
            match what {
                "get_snapshot" => b.t.say(ServerMsg::CursorTooOld { notebook: nb, snapshot_upto: 1 }).await,
                "roster" => b.t.say(ServerMsg::MemberChanged { notebook: nb }).await,
                _ => {
                    add_image(&sb, &page, "i", b"picture");
                    e.nudge();
                }
            }
            until("the call hangs", || b.t.hanging() > 0).await;
            let t0 = Instant::now();
            let e = if stop {
                e.shutdown().await;
                None
            } else {
                e.detach(nb).await.unwrap();
                Some(e)
            };
            assert!(t0.elapsed() < PROMPT, "{what}, stop {stop}: {:?}", t0.elapsed());
            assert_eq!(Arc::strong_count(&sb), 1, "{what}, stop {stop}: the engine holds the store");
            // And nothing was lost: with the network back, everything arrives.
            b.t.set(|f| f.hang.clear());
            let e = e.unwrap_or_else(|| w.start(&b));
            e.attach(w.sync(nb, &sb)).await.unwrap();
            until("up to date", || up_to_date(&e)).await;
            if what == "put_blob" {
                assert_eq!(b.t.f.lock().unwrap().blobs.len(), 1);
            }
            let c = w.device("c");
            let sc = w.join(&c, nb).await;
            assert!(same(&sb, &sc), "{what}, stop {stop}: {:?} / {:?}, outbox {:?}", text(&sb, &page), text(&sc, &page), with(&sb, |s| s.sync_outbox_pending().unwrap()));
            e.stop().await;
        }
    }
}

/// One notebook is let go of while a message of the other is half handled: that message is handled again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_interrupted_message_is_not_lost() {
    let mut w = World::new();
    let (a, b) = (w.device("a"), w.device("b"));
    let (s1, s2) = (w.local(&a, "1"), w.local(&a, "2"));
    let page = with(&s1, |s| s.create_page(None, "P").unwrap().id);
    let (n1, n2) = (w.publish(&a, &s1).await, w.publish(&a, &s2).await);
    let (b1, b2) = (w.join(&b, n1).await, w.join(&b, n2).await);
    let eb = w.start(&b);
    eb.attach(w.sync(n1, &b1)).await.unwrap();
    eb.attach(w.sync(n2, &b2)).await.unwrap();
    until("up to date", || up_to_date(&eb)).await;
    let c = w.device("c");
    let c1 = w.join(&c, n1).await;
    let ec = w.start(&c);
    ec.attach(w.sync(n1, &c1)).await.unwrap();
    b.t.set(|f| {
        f.hang.insert("roster");
    });
    with(&c1, |s| s.update_block_text(&page, &format!("{page}_b0"), "from c").unwrap());
    ec.nudge();
    until("B asks who it is", || b.t.hanging() > 0).await;
    let connects = b.t.f.lock().unwrap().connects.len();
    let t0 = Instant::now();
    eb.detach(n2).await.unwrap();
    assert!(t0.elapsed() < PROMPT, "{:?}", t0.elapsed());
    assert_eq!(Arc::strong_count(&b2), 1);
    // It asks again and hangs again; then the server answers someone else's detach.
    until("B asks again", || b.t.hanging() > 1).await;
    b.t.set(|f| f.hang.clear());
    eb.detach(n2).await.unwrap();
    until("the text arrives", || text(&b1, &page) == "from c").await;
    assert_eq!(b.t.f.lock().unwrap().connects.len(), connects, "on the same connection");
    eb.stop().await;
    ec.stop().await;
}

// ---------------------------------------------------------------- 6 and 7: sockets that stall

/// A server on 127.0.0.1 that hands each connection to `f` on its own thread.
fn server(f: impl Fn(std::net::TcpStream) + Send + Sync + 'static) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let f = Arc::new(f);
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let f = f.clone();
            std::thread::spawn(move || f(s));
        }
    });
    base
}

const HEAD: &str = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 60\r\n\r\n";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stalled_transfer_counts_as_no_connection() {
    let stall = Duration::from_millis(400);
    // Six pieces, slowly: longer than the limit in all, never that long without a byte.
    let slow = server(|mut s| {
        let _ = s.read(&mut [0; 4096]);
        let _ = s.write_all(HEAD.as_bytes());
        for _ in 0..6 {
            std::thread::sleep(Duration::from_millis(150));
            let _ = s.write_all(&[7; 10]);
        }
    });
    let t = WsTransport::with_limits(&slow, "s", stall, Duration::from_secs(90));
    assert_eq!(t.get_blob(Uuid::new_v4(), "b").await.unwrap(), Some(vec![7; 60]));

    let half = server(|mut s| {
        let _ = s.read(&mut [0; 4096]);
        let _ = s.write_all(HEAD.as_bytes());
        let _ = s.write_all(&[7; 10]);
        std::thread::sleep(Duration::from_secs(20));
    });
    let cut = server(|mut s| {
        let _ = s.read(&mut [0; 4096]);
        let _ = s.write_all(HEAD.as_bytes());
        let _ = s.write_all(&[7; 10]);
    });
    // Takes the request's head and nothing else.
    let deaf = server(|mut s| {
        let _ = s.read(&mut [0; 512]);
        std::thread::sleep(Duration::from_secs(20));
        drop(s);
    });
    for (base, up) in [(half, false), (cut, false), (deaf, true)] {
        let t = WsTransport::with_limits(&base, "s", stall, Duration::from_secs(90));
        let t0 = Instant::now();
        let e = if up { t.put_blob(Uuid::new_v4(), "b", vec![1; 64 << 20]).await.unwrap_err() } else { t.get_blob(Uuid::new_v4(), "b").await.unwrap_err() };
        assert!(e.is::<Unreachable>(), "{e:#}");
        assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_silent_websocket_is_dropped() {
    use futures_util::{SinkExt as _, StreamExt as _};
    use tokio_tungstenite::tungstenite::Message;
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let quiet = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let q = quiet.clone();
    tokio::spawn(async move {
        loop {
            let (s, _) = l.accept().await.unwrap();
            let q = q.clone();
            tokio::spawn(async move {
                let mut ws = tokio_tungstenite::accept_async(s).await.unwrap();
                loop {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    if !q.load(std::sync::atomic::Ordering::Relaxed) && ws.send(Message::Ping(Vec::new().into())).await.is_err() {
                        break;
                    }
                    let _ = tokio::time::timeout(Duration::from_millis(1), ws.next()).await;
                }
            });
        }
    });
    let silence = Duration::from_millis(500);
    let t = WsTransport::with_limits(&base, "s", Duration::from_secs(5), silence);
    let mut ch = t.connect().await.unwrap();
    // Pings are enough to keep it.
    assert!(tokio::time::timeout(silence * 3, ch.rx.recv()).await.is_err(), "dropped although the server pings");
    quiet.store(true, std::sync::atomic::Ordering::Relaxed);
    let end = tokio::time::timeout(silence * 4, ch.rx.recv()).await.expect("the silence was not noticed");
    assert!(end.is_none());
}
