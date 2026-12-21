//! Shared by the integration tests: the real `folio-cloud` binary on 127.0.0.1 and clients made of
//! a `folio-store` notebook plus the `folio-sync` engine. Every folder is a temporary one.

#![allow(dead_code)]

use std::io::{BufRead as _, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use folio_cloud_proto::wire::Role;
use folio_cloud_proto::{NotebookKeys, Uuid};
use folio_core::Block;
use folio_store::{Store, StoreOptions, Synchronous};
use folio_sync::{Device, Engine, EngineConfig, FileKeyStore, NotebookSync, WsTransport, bootstrap};

pub struct Server {
    child: Child,
    pub base: String,
    pub dir: tempfile::TempDir,
}

impl Server {
    pub fn start(extra: &[&str]) -> Server {
        let dir = tempfile::tempdir().unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_folio-cloud"))
            .arg("--dev")
            .args(["--listen", "127.0.0.1:0", "--data-dir"])
            .arg(dir.path())
            .args(extra)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("folio-cloud starts");
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let addr = loop {
            let l = lines.next().expect("folio-cloud printed its address").unwrap();
            if let Some(a) = l.strip_prefix("listening on ") {
                break a.trim().to_string();
            }
        };
        std::thread::spawn(move || for _ in lines {});
        Server { child, base: format!("http://{addr}"), dir }
    }

    pub fn status(&self) -> serde_json::Value {
        let body = ureq::get(&format!("{}/status", self.base)).call().unwrap().into_body().read_to_string().unwrap();
        serde_json::from_str(&body).unwrap()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn fast_cfg(account: Uuid, session: &str) -> EngineConfig {
    let mut c = EngineConfig::new(account, session);
    c.batch_delay = Duration::from_millis(40);
    c.tick = Duration::from_millis(20);
    c.backoff_min = Duration::from_millis(50);
    c.backoff_max = Duration::from_millis(400);
    c.maintenance_every = Duration::from_millis(150);
    c
}

pub struct Client {
    pub name: String,
    pub email: String,
    pub dir: tempfile::TempDir,
    pub device: Arc<Device>,
    pub account: Uuid,
    pub session: String,
    pub t: WsTransport,
    pub cfg: EngineConfig,
    pub store: Option<Arc<Mutex<Store>>>,
    pub engine: Option<Engine>,
}

impl Client {
    pub async fn login(srv: &Server, email: &str, name: &str) -> Client {
        let dir = tempfile::tempdir().unwrap();
        let device = Arc::new(Device::load_or_create(Box::new(FileKeyStore::in_data_dir(dir.path()))).unwrap());
        let (account, session) = WsTransport::dev_login(&srv.base, email, &device, name).await.unwrap();
        Client {
            name: name.into(),
            email: email.into(),
            t: WsTransport::new(&srv.base, &session),
            cfg: fast_cfg(account, &session),
            dir,
            device,
            account,
            session,
            store: None,
            engine: None,
        }
    }

    pub fn store_path(&self) -> PathBuf {
        self.dir.path().join("notebook.db")
    }

    pub fn opts(&self) -> StoreOptions {
        StoreOptions { synchronous: Synchronous::Off, device: Some(self.device.id().to_string()), ..Default::default() }
    }

    /// A new local notebook (implicit owner `local`).
    pub fn create_local(&mut self) -> Arc<Mutex<Store>> {
        let s = Arc::new(Mutex::new(Store::create(self.store_path(), self.opts()).unwrap()));
        self.store = Some(s.clone());
        s
    }

    pub async fn publish(&self, nb: Uuid, keys: NotebookKeys) {
        bootstrap::publish(&self.t, &self.device, &self.cfg, NotebookSync { notebook: nb, keys, store: self.store() }).await.unwrap();
    }

    pub async fn join(&mut self, nb: Uuid, keys: NotebookKeys) {
        let s = bootstrap::join(&self.t, &self.device, &self.cfg, nb, keys, &self.store_path(), self.opts()).await.unwrap();
        self.store = Some(s);
    }

    pub async fn start(&mut self, nb: Uuid, keys: NotebookKeys) {
        let e = Engine::start(self.t.clone(), self.device.clone(), self.cfg.clone());
        e.attach(NotebookSync { notebook: nb, keys, store: self.store() }).await.unwrap();
        self.engine = Some(e);
    }

    pub fn store(&self) -> Arc<Mutex<Store>> {
        self.store.clone().expect("store")
    }

    /// Change the notebook, then tell the engine.
    pub fn edit<R>(&self, f: impl FnOnce(&mut Store) -> R) -> R {
        let r = {
            let s = self.store();
            let mut g = s.lock().unwrap();
            f(&mut g)
        };
        if let Some(e) = &self.engine {
            e.nudge();
        }
        r
    }

    pub fn read<R>(&self, f: impl FnOnce(&Store) -> R) -> R {
        let s = self.store();
        let g = s.lock().unwrap();
        f(&g)
    }

    pub fn engine(&self) -> &Engine {
        self.engine.as_ref().expect("engine")
    }

    pub async fn add_member(&self, nb: Uuid, other: &Client, role: Role) {
        self.t.dev_add_member(nb, &other.email, role).await.unwrap();
    }
}

pub fn keys_for(nb: Uuid) -> (NotebookKeys, [u8; 32]) {
    let secret = NotebookKeys::random_secret();
    (NotebookKeys::derive(&secret, nb, 1), secret)
}

pub fn block(id: &str, kind: &str, text: &str) -> Block {
    Block { id: id.into(), kind: kind.into(), text: text.into(), depth: 0, checked: None, extra: Default::default() }
}

/// A JSON block's text with sorted keys and without the keys each device keeps for itself (the
/// device that wrote a block keeps its own text; others render it from the CRDT, C1c).
fn canonical(text: &str) -> String {
    fn sort(v: serde_json::Value) -> serde_json::Value {
        match v {
            serde_json::Value::Object(m) => {
                let mut kv: Vec<_> = m.into_iter().filter(|(k, _)| !["viewportX", "viewportY", "viewportScale", "activeViewId"].contains(&k.as_str())).collect();
                kv.sort_by(|a, b| a.0.cmp(&b.0));
                serde_json::Value::Object(kv.into_iter().map(|(k, v)| (k, sort(v))).collect())
            }
            serde_json::Value::Array(a) => serde_json::Value::Array(a.into_iter().map(sort).collect()),
            x => x,
        }
    }
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(v @ serde_json::Value::Object(_)) => sort(v).to_string(),
        _ => text.to_string(),
    }
}

/// What two devices must agree on: every page's title and blocks, the CRDT digest and the conflicts.
pub fn view(s: &Store) -> (Vec<(String, String, Vec<Block>)>, Vec<(String, Option<String>, Option<String>)>) {
    let pages = s
        .page_tree()
        .unwrap()
        .into_iter()
        .map(|e| {
            let mut blocks = s.load_blocks(&e.meta.id).unwrap();
            for b in &mut blocks {
                b.text = canonical(&b.text);
            }
            (e.meta.id.clone(), e.meta.title.clone(), blocks)
        })
        .collect();
    let mut c: Vec<_> = s.crdt_conflicts().unwrap().into_iter().map(|c| (c.page_id, c.block_id, c.item)).collect();
    c.sort();
    (pages, c)
}

/// Wait until every client sent everything, is caught up and holds the same notebook.
pub async fn converge(clients: &[&Client], nb: Uuid, timeout: Duration) {
    let start = Instant::now();
    loop {
        let mut quiet = true;
        let mut digests = Vec::new();
        for c in clients {
            let st = c.engine().status().borrow().clone();
            let n = st.notebooks.get(&nb).cloned();
            let pending = c.read(|s| s.sync_outbox_pending().unwrap().entries);
            if pending > 0 || n.as_ref().is_none_or(|n| !n.caught_up || n.pending_changes > 0) {
                quiet = false;
            }
            digests.push(c.read(|s| s.crdt_digest().unwrap()));
        }
        if quiet && digests.windows(2).all(|w| w[0] == w[1]) {
            // And the views the app reads.
            let v0 = clients[0].read(view);
            if clients.iter().all(|c| c.read(view) == v0) {
                return;
            }
        }
        if start.elapsed() > timeout {
            let states: Vec<String> = clients.iter().map(|c| format!("{}: outbox {:?} {:?}", c.name, c.read(|s| s.sync_outbox_pending().unwrap()), c.engine().status().borrow().clone())).collect();
            let d0 = clients[0].read(|s| s.crdt_digest().unwrap());
            let mut diff = Vec::new();
            for c in &clients[1..] {
                let d = c.read(|s| s.crdt_digest().unwrap());
                for k in d0.keys().chain(d.keys()) {
                    if d0.get(k) != d.get(k) {
                        diff.push(format!("{}: doc {k}: {:?} vs {:?}", c.name, d0.get(k).is_some(), d.get(k).is_some()));
                    }
                }
                let (v0, v) = (clients[0].read(view), c.read(view));
                if v0 != v {
                    diff.push(format!("{}: views differ: pages {} vs {}, conflicts {:?} vs {:?}", c.name, v0.0.len(), v.0.len(), v0.1, v.1));
                    for (x, y) in v0.0.iter().zip(v.0.iter()) {
                        if x != y {
                            diff.push(format!("  page {} / {}: blocks {} vs {}", x.0, y.0, x.2.len(), y.2.len()));
                            for (bx, by) in x.2.iter().zip(y.2.iter()) {
                                if bx != by {
                                    diff.push(format!("    {bx:?}\n    {by:?}"));
                                }
                            }
                        }
                    }
                }
            }
            panic!("no convergence after {timeout:?}: {states:#?}\n{}", diff.join("\n"));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

pub async fn wait_until(timeout: Duration, what: &str, mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        if start.elapsed() > timeout {
            panic!("timed out waiting for {what}");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
