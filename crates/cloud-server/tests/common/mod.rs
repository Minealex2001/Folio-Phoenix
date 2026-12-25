//! Shared by the integration tests: the real `folio-cloud` binary on 127.0.0.1 and clients made of
//! a real account (`folio_sync::account`: sign-in code, OPAQUE password, account key), a
//! `folio-store` notebook and the `folio-sync` engine. Every folder is a temporary one; secrets go
//! to a file in it (`FileSecrets`), never to the system keychain; passwords are made at run time.

#![allow(dead_code)]

pub mod model;

use std::io::{BufRead as _, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use folio_cloud_proto::Uuid;
use folio_cloud_proto::crypto::{hex, random};
use folio_cloud_proto::recovery::RecoveryKey;
use folio_cloud_proto::wire::Role;
use folio_core::Block;
use folio_store::{Store, StoreOptions, Synchronous};
use folio_sync::account::{self, Account, Place, Unlock};
use folio_sync::secrets::FileSecrets;
use folio_sync::{Device, Engine, EngineConfig, WsTransport};

pub struct Server {
    child: Child,
    pub base: String,
    pub dir: tempfile::TempDir,
    /// The administration panel's address, with `--admin-listen`.
    pub panel: Option<String>,
    /// With `--metrics-listen`.
    pub metrics: Option<String>,
}

impl Server {
    pub fn start(extra: &[&str]) -> Server {
        let dir = tempfile::tempdir().unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_folio-cloud"))
            .arg("--dev")
            .args(["--listen", "127.0.0.1:0", "--data-dir"])
            .arg(dir.path())
            // Many sign-ins from one address in a test; the limits have their own test.
            .args(["--codes-per-email", "1000", "--codes-per-ip", "100000"])
            .args(extra)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("folio-cloud starts");
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let (mut panel, mut metrics) = (None, None);
        let addr = loop {
            let l = lines.next().expect("folio-cloud printed its address").unwrap();
            if let Some(a) = l.strip_prefix("administration panel at ") {
                panel = Some(a.trim().to_string());
            }
            if let Some(a) = l.strip_prefix("metrics at ") {
                metrics = Some(a.trim().to_string());
            }
            if let Some(a) = l.strip_prefix("listening on ") {
                break a.trim().to_string();
            }
        };
        std::thread::spawn(move || for _ in lines {});
        Server { child, base: format!("http://{addr}"), dir, panel, metrics }
    }

    /// The server's database, opened next to the running server (tests that play a server
    /// tampering with what it stores).
    pub fn db(&self) -> folio_cloud::Db {
        folio_cloud::Db::open(&self.dir.path().join("folio-cloud.db")).unwrap()
    }

    pub fn status(&self) -> serde_json::Value {
        let body = ureq::get(&format!("{}/status", self.base)).call().unwrap().into_body().read_to_string().unwrap();
        serde_json::from_str(&body).unwrap()
    }
}

impl Server {
    /// Stop it, as if the network went.
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Start it again on the same port with the same data.
    pub fn restart(&mut self) {
        self.kill();
        let addr = self.base.trim_start_matches("http://").to_string();
        let mut child = Command::new(env!("CARGO_BIN_EXE_folio-cloud"))
            .args(["--dev", "--listen", &addr, "--data-dir"])
            .arg(self.dir.path())
            .args(["--codes-per-email", "1000", "--codes-per-ip", "100000"])
            .args(self.panel.iter().flat_map(|p| ["--admin-listen".to_string(), format!("127.0.0.1:{}", p.rsplit(':').next().unwrap())]))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("folio-cloud starts again");
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        assert!(lines.any(|l| l.unwrap().starts_with("listening on ")));
        std::thread::spawn(move || for _ in lines {});
        self.child = child;
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if std::thread::panicking() {
            std::thread::sleep(Duration::from_millis(2500)); // its log is written every now and then
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        if std::thread::panicking() {
            // The server says there why it refused something.
            for f in std::fs::read_dir(self.dir.path().join("logs")).into_iter().flatten().flatten() {
                eprintln!("{}", std::fs::read_to_string(f.path()).unwrap_or_default());
            }
        }
    }
}

pub fn fast_cfg(account: Uuid, session: &str) -> EngineConfig {
    let mut c = EngineConfig::new(account, session);
    c.batch_delay = Duration::from_millis(40);
    c.tick = Duration::from_millis(20);
    c.backoff_min = Duration::from_millis(50);
    c.backoff_max = Duration::from_millis(400);
    c.maintenance_every = Duration::from_millis(150);
    c.retry_refused = Duration::from_millis(300);
    c.index_every = Duration::from_millis(150);
    c.index_quiet = Duration::ZERO;
    c.versions_every = Duration::from_millis(150);
    c
}

/// A password made at run time (never a literal in the repository).
pub fn new_password(tag: &str) -> String {
    format!("{tag}-{}", hex(&random::<12>()[..]))
}

/// A sign-in code for `email`, read from the dev server.
pub async fn code(srv: &Server, email: &str) -> String {
    account::request_code(&srv.base, email).await.unwrap();
    folio_sync::dev::last_code(&srv.base, email).await.unwrap()
}

/// A device's folder and its secrets (a file in it).
pub fn place() -> (tempfile::TempDir, Place) {
    let dir = tempfile::tempdir().unwrap();
    let p = Place { data_dir: dir.path().to_path_buf(), secrets: Arc::new(FileSecrets::in_data_dir(dir.path())) };
    (dir, p)
}

pub struct Client {
    pub name: String,
    pub email: String,
    pub password: String,
    pub dir: tempfile::TempDir,
    pub acct: Account,
    pub device: Arc<Device>,
    pub account: Uuid,
    pub session: String,
    pub t: WsTransport,
    pub cfg: EngineConfig,
    pub store: Option<Arc<Mutex<Store>>>,
    pub engine: Option<Engine>,
}

impl Client {
    fn of(name: &str, password: String, dir: tempfile::TempDir, acct: Account) -> Client {
        Client {
            name: name.into(),
            email: acct.email.clone(),
            password,
            t: acct.transport(),
            cfg: {
                let mut c = fast_cfg(acct.account, &acct.session);
                c.own = acct.engine_config().own;
                c.device_name = name.into();
                c
            },
            device: acct.device.clone(),
            account: acct.account,
            session: acct.session.clone(),
            dir,
            acct,
            store: None,
            engine: None,
        }
    }

    /// A new account (code + a new password, no recovery key) on its first device.
    pub async fn signup(srv: &Server, email: &str, name: &str) -> Client {
        let (dir, place) = place();
        let password = new_password(name);
        let c = code(srv, email).await;
        let (acct, _) = account::create_account(&srv.base, email, &c, password.as_bytes(), false, &place, name).await.unwrap();
        Client::of(name, password, dir, acct)
    }

    /// Another device of `other`'s account (code + the same password).
    pub async fn another_device(srv: &Server, other: &Client, name: &str) -> Client {
        let (dir, place) = place();
        let c = code(srv, &other.email).await;
        let acct = account::sign_in(&srv.base, &other.email, &c, Unlock::Password(other.password.as_bytes()), &place, name).await.unwrap();
        Client::of(name, other.password.clone(), dir, acct)
    }

    pub fn place(&self) -> Place {
        Place { data_dir: self.dir.path().to_path_buf(), secrets: Arc::new(FileSecrets::in_data_dir(self.dir.path())) }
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

    /// Publish the local notebook (no own password). Returns its cloud id.
    pub async fn publish(&self) -> Uuid {
        let (id, now, _) = self.acct.publish(self.store(), None, false).await.unwrap();
        assert!(now);
        id
    }

    /// Publish the local notebook with its own password (and a recovery key for it).
    pub async fn publish_with_password(&self, password: &str) -> (Uuid, RecoveryKey) {
        let (id, _, rk) = self.acct.publish(self.store(), Some(password.as_bytes()), true).await.unwrap();
        (id, rk.unwrap())
    }

    pub async fn join(&mut self, nb: Uuid) {
        self.join_with(nb, None).await
    }

    pub async fn join_with(&mut self, nb: Uuid, unlock: Option<Unlock<'_>>) {
        let s = self.acct.join(nb, unlock, &self.store_path(), self.opts()).await.unwrap();
        self.store = Some(s);
    }

    /// Start the engine with the notebook (its keys from this account's envelopes).
    pub async fn start(&mut self, _nb: Uuid) {
        let e = Engine::start(self.t.clone(), self.device.clone(), self.cfg.clone());
        self.acct.attach(&e, self.store(), None).await.unwrap();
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

    /// Add `other`'s account to a notebook this client owns.
    pub async fn add_member(&self, nb: Uuid, other: &Client, role: Role) {
        self.acct.add_member(nb, self.store.as_ref(), &other.email, role).await.unwrap();
    }
}

/// The keys of `epoch` of `nb` as `c` gets them (its envelope), for tests that seal by hand.
pub async fn notebook_keys(c: &Client, nb: Uuid, epoch: u32) -> folio_cloud_proto::NotebookKeys {
    account_notebook_keys(&c.acct, nb, epoch).await
}

pub async fn account_notebook_keys(acct: &Account, nb: Uuid, epoch: u32) -> folio_cloud_proto::NotebookKeys {
    use folio_sync::Transport as _;
    let t = acct.transport();
    let access = acct.access(nb, None).await.unwrap();
    let mk = t.member_keys(nb).await.unwrap();
    let b = t.roster(nb).await.unwrap();
    let handovers: Vec<Vec<u8>> = b.handovers.iter().map(|h| h.to_vec()).collect();
    let (r, _) = folio_cloud_proto::roster::Roster::verify(&b.roster, nb, None, &handovers).unwrap();
    let env = mk.envelopes.iter().find(|e| e.epoch == epoch).expect("an envelope for that epoch");
    let check = r.epoch_info(epoch).unwrap().key_check;
    folio_cloud_proto::roster::open_envelope(&env.sealed, &access.recipient, nb, epoch, acct.account, access.kind, &check).unwrap().keys(nb, epoch)
}

/// Only a session for `device` on `email`'s existing account (the code, without the password): it can do
/// nothing before it proves itself.
pub async fn bare_session(srv: &Server, email: &str, device: &Device) -> String {
    let c = code(srv, email).await;
    let req = folio_cloud_proto::api::EmailVerify { email: email.into(), code: c, device: device.id(), label: "bare".into(), device_key: device.public_key() };
    let body = folio_cloud_proto::wire::encode(&req);
    let url = format!("{}/auth/email/verify", srv.base);
    let out = tokio::task::spawn_blocking(move || ureq::post(&url).header("Content-Type", "application/cbor").send(&body[..]).unwrap().into_body().read_to_vec().unwrap()).await.unwrap();
    let info: folio_cloud_proto::api::SessionInfo = folio_cloud_proto::wire::decode(&out).unwrap();
    info.session
}

/// Mark a session as proven in the server's database, for tests that need many cheap ones.
pub fn prove(srv: &Server, session: &str) {
    let who = srv.db().session(session).unwrap().expect("a session");
    assert_ne!(srv.db().prove_session(&who.token_hash).unwrap(), folio_cloud::db::Proved::Gone);
}

type Fails = Arc<dyn Fn(&str, &str) -> bool + Send + Sync>;

/// A proxy in front of the server (HTTP only) that loses the requests `fails` says (method, path): the
/// server never sees them.
pub async fn failing(srv: &Server, fails: Fails) -> String {
    refusing(srv, fails, 502).await
}

/// [`failing`], answering `status`.
pub async fn refusing(srv: &Server, fails: Fails, status: u16) -> String {
    use axum::http::{HeaderMap, Method, StatusCode, Uri};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let to = srv.base.clone();
    let app = axum::Router::new().fallback(move |method: Method, uri: Uri, headers: HeaderMap, body: axum::body::Bytes| {
        let (to, fails) = (to.clone(), fails.clone());
        async move {
            if fails(method.as_str(), uri.path()) {
                return (StatusCode::from_u16(status).unwrap(), Vec::new());
            }
            tokio::task::spawn_blocking(move || {
                let agent = ureq::Agent::config_builder().http_status_as_error(false).build().new_agent();
                let auth = headers.get("authorization").map(|v| v.to_str().unwrap().to_string()).unwrap_or_default();
                let url = format!("{to}{uri}");
                let r = match method.as_str() {
                    "GET" => agent.get(&url).header("authorization", &auth).call(),
                    "DELETE" => agent.delete(&url).header("authorization", &auth).call(),
                    "PUT" => agent.put(&url).header("authorization", &auth).send(&body[..]),
                    _ => agent.post(&url).header("authorization", &auth).send(&body[..]),
                }
                .unwrap();
                (StatusCode::from_u16(r.status().as_u16()).unwrap(), r.into_body().read_to_vec().unwrap())
            })
            .await
            .unwrap()
        }
    });
    tokio::spawn(async move { axum::serve(l, app).await });
    base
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

/// The next thing an engine says, past the look at the invitations it asks for on connecting.
pub async fn next_event(events: &mut tokio::sync::broadcast::Receiver<folio_sync::SyncEvent>) -> folio_sync::SyncEvent {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match events.recv().await.unwrap() {
                folio_sync::SyncEvent::InvitesChanged | folio_sync::SyncEvent::SettingsChanged { .. } => {}
                e => return e,
            }
        }
    })
    .await
    .unwrap()
}
