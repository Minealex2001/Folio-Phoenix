//! `folio-cloud`, the Folio Cloud server (docs/PLAN_FOLIO_CLOUD.md 7; phases C2–C3b).
//!
//! It stores and forwards what devices seal and never opens any of it: it checks the header of
//! each sealed object, the device's signature, and that the device's account may write in the
//! notebook (owner or editor), assigns a per-notebook `seq`, stores the batch, acknowledges it and
//! forwards it to the notebook's other connections. Snapshots (asked for with `need_snapshot`) let
//! it delete old batches after a retention time without reading them. Attachments are sealed blobs
//! addressed by an HMAC id.
//!
//! Accounts (C3a, docs/FOLIO_CLOUD_CRIPTO.md): a code sent by email signs a device in (it never
//! gives keys); the encryption password is an OPAQUE registration; the account's keys, member keys
//! and notebook keys are stored only wrapped or sealed to keys the server does not have. Rosters and
//! device lists are signed by the accounts; the server stores them and cannot forge them.
//!
//! - `db.rs`: SQLite (WAL), 7.3 without plans.
//! - `blob.rs`: [`blob::BlobStore`] with a local-disk implementation (S3 later).
//! - `http.rs`: notebooks, batches, snapshots, attachments; `account.rs`: codes, OPAQUE, account
//!   keys, devices, rosters and envelopes.
//! - `passkey.rs`: WebAuthn (sign in, add, list, remove); `desktop.rs` and `web/`: the page the app opens
//!   in the browser for it; `link.rs`: carrying the account key from a signed-in device to a new one.
//! - `oauth/`: signing in to the website with the account (OpenID Connect).
//! - `mail.rs`: sending the codes; `setup_key.rs`: the server's own secrets, outside the database.
//! - `ws.rs`: one WebSocket per device, subscribed to several notebooks.
//! - `admin/`: the administration panel, on an address of its own (docs/FOLIO_CLOUD_PANEL.md), and backups.
//! - `hub.rs`: who is subscribed to what, for forwarding.
//!
//! **Development mode** (`--dev`): codes are not mailed but kept for `GET /dev/last-code?email=`.
//! Without `--dev` that route does not exist and `--smtp-host` is required.

mod account;
pub mod android;
mod copies;
pub mod admin;
pub mod billing;
pub mod blob;
pub mod db;
mod desktop;
mod invited;
pub mod home;
mod http;
pub use http::{Access, ROUTES};
mod hub;
mod invites;
pub mod ink;
pub mod install;
pub mod license;
mod link;
mod oauth;
mod own;
pub mod mail;
pub mod metrics;
mod passkey;
mod rotate;
mod pages;
pub mod plans;
pub mod proxy;
pub mod setup_key;
mod settings;
mod site;
mod space;
mod teams;
mod versions;
mod ws;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::wire::{Limits, Reject, Role};

pub use db::Db;

/// What this server says it is: `FOLIO_VERSION` when it was built (`0.1.0-nightly.<date>+<commit>`), or the workspace's.
/// Whether another version is newer is asked with the workspace's.
pub fn version() -> &'static str {
    option_env!("FOLIO_VERSION").filter(|v| !v.trim().is_empty()).unwrap_or(env!("CARGO_PKG_VERSION"))
}

/// What the server is started with (see `folio-cloud --help`).
#[derive(Clone, Debug)]
pub struct Config {
    /// Where a company's server asks for its licence, and whose signature is good. Others only with `--dev`.
    pub license_server: String,
    pub license_keys: Vec<[u8; 32]>,
    pub listen: SocketAddr,
    pub data_dir: PathBuf,
    /// Development mode: codes are kept for `GET /dev/last-code` instead of mailed. Never on a
    /// public server.
    pub dev: bool,
    /// The server's own secrets (default `<data-dir>/server-setup.key`).
    pub setup_key: Option<PathBuf>,
    /// How long an email code lasts, and how many tries it allows.
    pub code_ttl: Duration,
    pub code_tries: i64,
    /// Codes sent per address and per client IP address, per hour.
    pub codes_per_email_hour: u32,
    pub codes_per_ip_hour: u32,
    pub smtp: Option<mail::SmtpConfig>,
    /// The address people reach the server at (`https://api.example.org`): the origin of the passkey
    /// page. With `--dev`, `http://localhost:<port>` if not given. `None`: no passkeys.
    pub public_url: Option<String>,
    /// A name only the published pages have (`pages.example.org`), when no settings say one ([`pages`]).
    pub pages_domain: Option<String>,
    /// The passkeys' relying party id (default: the host of `public_url`). Passkeys are tied to it for
    /// good: changing it orphans them all.
    pub rp_id: Option<String>,
    /// The certificates of the Android apps that may use its passkeys: Folio's, and those given.
    pub android_certs: Vec<android::Cert>,
    /// How long a passkey ceremony or a browser page waits.
    pub passkey_ttl: Duration,
    /// Passkey ceremonies and pages started per client IP address, per hour.
    pub passkeys_per_ip_hour: u32,
    /// How long a new device's request for help lasts.
    pub link_ttl: Duration,
    pub max_batch_bytes: u64,
    pub max_snapshot_bytes: u64,
    pub max_blob_bytes: u64,
    /// Batches per second per account (sustained), and the burst allowed above it.
    pub batches_per_sec: u32,
    pub batch_burst: u32,
    /// Storage per account (the notebooks it owns), for the accounts without a limit of their own.
    pub quota_bytes: u64,
    /// Ask for a whole-notebook snapshot after this many batches since the last one.
    pub snapshot_every: u64,
    /// Batches covered by a snapshot are deleted once older than this.
    pub retention: Duration,
    /// An attachment goes when nobody has used it for this long.
    pub unused: Duration,
    /// How often compaction runs.
    pub compact_every: Duration,
    /// Where the administration panel listens (`None`: no panel), and the address it is opened at (by default
    /// `http://localhost:<port>`).
    pub admin_listen: Option<SocketAddr>,
    /// The administrator to be: until there is one, each start leaves a code in the output for the first passkey.
    pub admin_email: Option<String>,
    /// `None`: no `/metrics`.
    pub metrics_listen: Option<SocketAddr>,
    pub admin_url: Option<String>,
    /// The proxies in front, whose word on who is calling is taken.
    pub trusted_proxies: proxy::Trusted,
    /// Where the server's backups go, one every night at this hour (UTC). `None`: none are made.
    pub backup_dir: Option<PathBuf>,
    pub backup_hour: u32,
    /// A server of one's own: its settings rule over these options ([`home`]).
    pub home: bool,
    /// With `home`: Folio's own server, with its plans and open to anyone, set up and administered the same way.
    pub folio: bool,
    /// Where its certificate is asked for (`None`: Let's Encrypt).
    pub acme_directory: Option<String>,
    /// Folio in the browser, served at this server's own address (`tools/web/build.sh`).
    pub web_dir: Option<PathBuf>,
    /// Cloudflare's program for its tunnels (`None`: it is looked for), and where Cloudflare is asked.
    pub cloudflared: Option<PathBuf>,
    pub cloudflare: home::CloudflareAt,
}

impl Config {
    pub fn new(data_dir: PathBuf) -> Config {
        Config {
            listen: "127.0.0.1:23650".parse().expect("valid address"),
            data_dir,
            dev: false,
            setup_key: None,
            code_ttl: Duration::from_secs(600),
            code_tries: 5,
            codes_per_email_hour: 5,
            codes_per_ip_hour: 30,
            smtp: None,
            public_url: None,
            pages_domain: None,
            rp_id: None,
            android_certs: android::folios(),
            passkey_ttl: Duration::from_secs(300),
            passkeys_per_ip_hour: 120,
            link_ttl: Duration::from_secs(300),
            max_batch_bytes: 4 * 1024 * 1024,
            max_snapshot_bytes: 512 * 1024 * 1024,
            max_blob_bytes: 64 * 1024 * 1024,
            batches_per_sec: 50,
            batch_burst: 200,
            quota_bytes: 1_000_000_000,
            snapshot_every: 2000,
            retention: Duration::from_secs(30 * 24 * 3600),
            unused: Duration::from_secs(30 * 24 * 3600),
            compact_every: Duration::from_secs(600),
            metrics_listen: None,
            admin_listen: Some("127.0.0.1:23651".parse().expect("valid address")),
            admin_url: None,
            admin_email: None,
            trusted_proxies: Default::default(),
            backup_dir: None,
            backup_hour: 3,
            home: false,
            folio: false,
            acme_directory: None,
            web_dir: None,
            cloudflared: None,
            cloudflare: Default::default(),
            license_server: "https://api.folio.com.es".into(),
            license_keys: license::known_keys(),
        }
    }

    /// What a device is told; `quota`: its account's.
    pub fn limits(&self, quota: u64) -> Limits {
        Limits {
            max_batch_bytes: self.max_batch_bytes,
            max_snapshot_bytes: self.max_snapshot_bytes,
            max_blob_bytes: self.max_blob_bytes,
            batches_per_sec: self.batches_per_sec,
            quota_bytes: quota,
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
    pub(crate) metrics: metrics::Metrics,
    rate: Mutex<HashMap<Uuid, (f64, Instant)>>,
    snapshot_asked: Mutex<HashMap<Uuid, u64>>,
    /// When a notebook of a full account was last asked for a snapshot to make room.
    room_asked: Mutex<HashMap<Uuid, Instant>>,
    pub(crate) setup: setup_key::SetupKey,
    mailer: RwLock<Arc<dyn mail::Mailer>>,
    /// OPAQUE logins between start and finish: id → (owner, session hash, server state, expiry).
    pub(crate) logins: Mutex<HashMap<Uuid, account::PendingLogin>>,
    /// When codes were sent, per address and per IP address (for the hourly limits).
    pub(crate) code_sends: Mutex<HashMap<String, Vec<Instant>>>,
    /// `None`: no public address was given, so no passkeys.
    pub(crate) passkeys: Option<passkey::Passkeys>,
    pub(crate) flows: desktop::Flows,
    pub(crate) web: oauth::Web,
    pub(crate) links: link::Links,
    pub(crate) copies: Option<admin::health::Copies>,
    /// Held while invitations are mailed.
    pub(crate) inviting: Mutex<()>,
    /// The panel's address, once it is up (for the mails to the administrators).
    pub(crate) admin_url: Mutex<Option<String>>,
    /// `None`: a server started with options, whose panel is opened with a passkey.
    pub(crate) home: Option<Arc<home::Home>>,
    /// The pretend Stripe of `--dev`.
    pub(crate) fake: Option<Arc<billing::fake::Fake>>,
    /// Who answers for Quill Cloud, and who rests ([`ink`]).
    pub(crate) ink: Mutex<ink::balance::Live>,
    /// Held while a payment is begun.
    pub(crate) paying: Mutex<()>,
    /// What the panel of Folio's own server changes (a server of one's own has them in `home`).
    rules: RwLock<home::settings::Settings>,
    /// A company's server without a good licence ([`license`]).
    pub(crate) stopped: std::sync::atomic::AtomicBool,
}

/// The mail of the panel comes before the one of the options. With neither the server works, and its panel says it.
fn mailer_of(cfg: &Config, s: &home::settings::Settings) -> Result<Arc<dyn mail::Mailer>> {
    Ok(match (&cfg.smtp, s.mail.on) {
        (_, true) => Arc::new(mail::SmtpMailer::new(&home::smtp(&s.mail))?),
        (Some(o), _) => Arc::new(mail::SmtpMailer::new(o)?),
        _ if cfg.dev => Arc::new(mail::DevMailer::default()),
        _ => Arc::new(mail::NoMailer),
    })
}

impl App {
    pub fn new(mut cfg: Config) -> Result<Arc<App>> {
        let own = cfg.home.then(|| home::start::configure(&mut cfg)).transpose()?;
        std::fs::create_dir_all(&cfg.data_dir).with_context(|| format!("creating {}", cfg.data_dir.display()))?;
        let mut db = Db::open(&cfg.data_dir.join("folio-cloud.db"))?;
        let rules = db.rules(&cfg)?;
        db.policy = own.as_ref().unwrap_or(&rules).into();
        if own.is_some() && !cfg.folio {
            db.teams_for_all()?;
        }
        let blobs = Arc::new(blob::DiskBlobStore::new(cfg.data_dir.join("blobs"))?);
        // Files left by a deletion that did not finish.
        for nb in db.deleted_notebooks()? {
            delete_files(&*blobs, nb)?;
        }
        let setup = setup_key::SetupKey::load_or_create(&cfg.setup_key.clone().unwrap_or_else(|| cfg.data_dir.join("server-setup.key")))?;
        let codes: Arc<home::PanelMailer> = Default::default();
        let mailer: Arc<dyn mail::Mailer> = if own.is_some() && cfg.smtp.is_none() { codes.clone() } else { mailer_of(&cfg, &rules)? };
        let passkeys = cfg.public_url.as_deref().map(|u| passkey::Passkeys::new(u, cfg.rp_id.as_deref(), &cfg.android_certs)).transpose()?;
        if passkeys.is_none() && own.is_none() {
            folio_log::warn("cloud: no --public-url: passkeys are off", &[]);
        }
        let copies = cfg.backup_dir.clone().map(|d| admin::backup::Backups::new(d).context("--backup-dir")).transpose()?.map(admin::health::Copies::new);
        let home = own
            .map(|s| -> Result<_> {
                let certs = home::tls::Certs::new(&setup, cfg.data_dir.join("tls"))?;
                for name in [&s.domain, &s.pages].into_iter().filter(|n| !n.is_empty()) {
                    if let Err(e) = certs.load(name) {
                        folio_log::error("home: the certificate kept cannot be used", &[("error", folio_log::err(&e))]);
                    }
                }
                let tag = home::key_tag(&setup);
                db.set_setting("home_key", &tag)?;
                Ok(Arc::new(home::Home::new(s, certs, codes, tag, home::cloudflare::Kept::read(&db)?)))
            })
            .transpose()?;
        let fake = cfg.dev.then(|| Arc::new(billing::fake::Fake::new(cfg.data_dir.join("dev-stripe.json"), passkeys.as_ref().map(|p| p.origin.clone()).unwrap_or_default())));
        Ok(Arc::new(App {
            stopped: Default::default(),
            fake,
            ink: Default::default(),
            paying: Mutex::new(()),
            home,
            cfg,
            copies,
            inviting: Mutex::new(()),
            admin_url: Mutex::new(None),
            passkeys,
            flows: desktop::Flows::default(),
            web: Default::default(),
            links: link::Links::default(),
            db: Mutex::new(db),
            blobs,
            hub: hub::Hub::default(),
            connections: AtomicU64::new(0),
            metrics: Default::default(),
            rate: Mutex::new(HashMap::new()),
            snapshot_asked: Mutex::new(HashMap::new()),
            room_asked: Mutex::new(HashMap::new()),
            setup,
            mailer: RwLock::new(mailer),
            rules: RwLock::new(rules),
            logins: Mutex::new(HashMap::new()),
            code_sends: Mutex::new(HashMap::new()),
        }))
    }

    /// What whoever runs this server chose in its panel, whichever the edition.
    pub(crate) fn settings(&self) -> home::settings::Settings {
        match &self.home {
            Some(h) => h.settings(),
            None => self.rules.read().unwrap_or_else(|e| e.into_inner()).clone(),
        }
    }

    /// A server of one's own: no plans, a few people.
    pub(crate) fn is_own(&self) -> bool {
        self.home.is_some() && !self.cfg.folio
    }

    pub(crate) fn mailer(&self) -> Arc<dyn mail::Mailer> {
        self.mailer.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Is there a way to send mail?
    pub(crate) fn has_mail(&self) -> bool {
        self.cfg.smtp.is_some() || self.cfg.dev || self.settings().mail.on
    }

    /// Keep the settings of Folio's own server, which rule from now on.
    pub(crate) fn set_rules(&self, db: &mut Db, s: home::settings::Settings) -> Result<()> {
        let mailer = mailer_of(&self.cfg, &s)?;
        db.set_rules(&s)?;
        *self.mailer.write().unwrap_or_else(|e| e.into_inner()) = mailer;
        *self.rules.write().unwrap_or_else(|e| e.into_inner()) = s;
        Ok(())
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

/// How often a full account's notebook is asked for a snapshot to make room (it may be large, and refused).
const ROOM_EVERY: Duration = Duration::from_secs(3600);

impl App {
    /// The account is at its limit: is it worth asking for a snapshot of `notebook`, to take the place of
    /// its batches (`batch_bytes` of them)?
    pub(crate) fn want_room(&self, notebook: Uuid, batch_bytes: u64) -> bool {
        let mut m = self.room_asked.lock().unwrap_or_else(|e| e.into_inner());
        if batch_bytes < SMALL_BATCH || m.get(&notebook).is_some_and(|t| t.elapsed() < ROOM_EVERY) {
            return false;
        }
        m.insert(notebook, Instant::now());
        true
    }
}

/// Header and rights checks shared by pushes, snapshots and attachments: the parsed header if
/// `bytes` may be stored by `who` in `notebook`.
pub(crate) fn check_sealed(
    db: &Db,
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
    if !who.ready {
        return Err(Reject::NotMember);
    }
    let nb = db.notebook(notebook).map_err(internal)?.ok_or(Reject::UnknownNotebook)?;
    match db.role(notebook, who.account).map_err(internal)? {
        None => return Err(Reject::NotMember),
        // (what a reader says goes in batches of its own kind)
        Some(r) if !r.may_write() && kind != folio_cloud_proto::Kind::Talk => return Err(Reject::ReadOnly),
        Some(_) => {}
    }
    if h.epoch != nb.epoch {
        return Err(Reject::WrongEpoch { expected: nb.epoch });
    }
    p.verify(&who.device_key).map_err(|_| Reject::BadSignature)?;
    Ok((p.header.clone(), nb))
}

/// What a reader says fits in this ([`folio_cloud_proto::Kind::Talk`]).
pub(crate) const MAX_TALK: u64 = 256 * 1024;

/// A batch this small may go a little past the quota: [`batch_margin`].
const SMALL_BATCH: u64 = 64 * 1024;

/// How far past the quota small batches may go, in all: someone at the limit can still delete (deleting is
/// itself a batch), and it never adds up to real space. The snapshot asked for then takes the place of the
/// batches ([`fits_in_place`]).
fn batch_margin(quota: u64) -> u64 {
    (quota / 64).min(4 * 1024 * 1024)
}

/// Is there room for `more` bytes in the space of the notebook's owner? Batches that a snapshot already
/// covers give way first, before their retention is over. `batch`: a small one may use the margin; then it
/// is `Ok(true)`, the account is full.
pub(crate) fn check_space(db: &mut Db, cfg: &Config, notebook: Uuid, more: u64, batch: bool) -> Result<bool, Reject> {
    if more == 0 {
        return Ok(false);
    }
    let owner = db.owner_of(notebook).map_err(internal)?.ok_or(Reject::UnknownNotebook)?;
    let quota = db.quota_of(owner, cfg.quota_bytes).map_err(internal)?;
    let mut used = db.used_bytes(owner).map_err(internal)?;
    if used.saturating_add(more) > quota {
        for (nb, upto) in db.compactable_of(folio_cloud_proto::wire::WHOLE_NOTEBOOK, owner).map_err(internal)? {
            db.compact(nb, upto, i64::MAX).map_err(internal)?;
        }
        used = db.used_bytes(owner).map_err(internal)?;
    }
    let after = used.saturating_add(more);
    if after <= quota {
        return Ok(false);
    }
    if batch && more <= SMALL_BATCH && after <= quota.saturating_add(batch_margin(quota)) {
        return Ok(true);
    }
    Err(Reject::QuotaExceeded { quota, used })
}

/// Does a whole-notebook snapshot covering up to `upto`, `more` bytes larger than the one it replaces, fit once
/// the batches it covers are deleted? Yes if that is within the quota, or less than what is used now: it
/// never ends above both.
pub(crate) fn fits_in_place(db: &Db, cfg: &Config, notebook: Uuid, more: u64, upto: u64) -> Result<bool> {
    let Some(owner) = db.owner_of(notebook)? else { return Ok(false) };
    let used = db.used_bytes(owner)?;
    let after = used.saturating_add(more).saturating_sub(db.batch_bytes(notebook, upto)?);
    Ok(after < used || after <= db.quota_of(owner, cfg.quota_bytes)?)
}

/// Delete the files of a deleted notebook.
pub(crate) fn delete_files(blobs: &dyn blob::BlobStore, notebook: Uuid) -> Result<()> {
    blobs.delete_all(&format!("snap/{notebook}"))?;
    blobs.delete_all(&format!("blob/{notebook}"))?;
    blobs.delete_all(&format!("hist/{notebook}"))
}

/// Delete files nothing names any more. One that cannot be deleted is only space.
pub(crate) fn delete_keys<'a>(blobs: &dyn blob::BlobStore, keys: impl Iterator<Item = &'a str>) {
    for k in keys {
        if let Err(e) = blobs.delete(k) {
            folio_log::error("cloud: deleting a file failed", &[("error", folio_log::err(&e))]);
        }
    }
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
    db.purge_codes()?;
    db.purge_web_sessions()?;
    app.code_sends.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, v| v.iter().any(|t| t.elapsed() < Duration::from_secs(3600)));
    app.logins.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, p| !p.expired());
    if let Some(p) = &app.passkeys {
        p.forget_expired();
    }
    app.flows.forget_expired();
    app.web.forget_expired();
    for (nb, upto) in db.compactable(folio_cloud_proto::wire::WHOLE_NOTEBOOK)? {
        let (n, mark) = db.compact(nb, upto, cutoff)?;
        if n > 0 {
            folio_log::info("cloud: batches compacted", &[("notebook", folio_log::text(nb.to_string())), ("batches", n.into()), ("upto", (mark as i64).into())]);
        }
        total += n;
    }
    Ok(total)
}

/// Delete the attachments nobody has used for [`Config::unused`].
fn delete_unused(app: &App) -> Result<()> {
    // Held until the files are gone: one sent again meanwhile would lose its file.
    let mut db = app.db.lock().unwrap_or_else(|e| e.into_inner());
    let gone = db.forget_unused_blobs(db::now_ms() - app.cfg.unused.as_millis() as i64)?;
    for (nb, id, _) in &gone {
        // A file that cannot be deleted is only space: nothing names it any more.
        if let Err(e) = app.blobs.delete(&format!("blob/{nb}/{id}")) {
            folio_log::error("cloud: deleting an unused attachment failed", &[("notebook", folio_log::text(nb.to_string())), ("error", folio_log::err(&e))]);
        }
    }
    if !gone.is_empty() {
        folio_log::info("cloud: unused attachments deleted", &[("count", gone.len().into()), ("bytes", gone.iter().map(|g| g.2).sum::<u64>().into())]);
    }
    Ok(())
}

/// What runs every [`Config::compact_every`], on a blocking thread. One step that fails does not hold the others.
fn every_so_often(app: &App) {
    let step = |what: &'static str, r: Result<()>| {
        if let Err(e) = r {
            folio_log::error("cloud: a periodic task failed", &[("task", what.into()), ("error", folio_log::err(&e))]);
        }
    };
    step("compaction", compact_once(app).map(drop));
    step("attachments", delete_unused(app));
    step("versions", versions::expire(app));
    step("unfinished backups", copies::forget_unfinished(app));
    step("unfinished pages", pages::forget_unfinished(app));
    step("panel", app.db.lock().unwrap_or_else(|e| e.into_inner()).purge_admin());
    step("teams", app.db.lock().unwrap_or_else(|e| e.into_inner()).purge_team_log());
    step("ink", app.db.lock().unwrap_or_else(|e| e.into_inner()).tidy_ink());
    step("accounts", admin::people::purge(app));
    admin::people::send_invites_now(app);
    step("backup", admin::health::backup_due(app).and_then(|due| if due { admin::health::make_backup(app, "server").map(drop) } else { Ok(()) }));
    step("own server", home::every_so_often(app));
    step("notices", admin::health::alert(app));
}

/// Windows asks a service to stop with a call ([`install`]).
pub static STOP: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// Ctrl+C, or what Docker, systemd and Windows send to stop a service.
async fn asked_to_stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = term.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        () = STOP.notified() => {}
    }
}

/// An address as the server keeps it, or `None` if it is not one.
pub fn email(s: &str) -> Option<String> {
    account::normalize_email(s).filter(|e| e.parse::<lettre::Address>().is_ok())
}

/// Is the server at `addr` answering? For Docker's health check and the like (`folio-cloud health`).
pub fn health(addr: SocketAddr) -> Result<()> {
    use std::io::{Read as _, Write as _};
    let wait = Duration::from_secs(4);
    let mut s = std::net::TcpStream::connect_timeout(&addr, wait).with_context(|| format!("no server at {addr}"))?;
    s.set_read_timeout(Some(wait))?;
    s.write_all(format!("GET /status HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n").as_bytes())?;
    let mut answer = String::new();
    s.take(64 * 1024).read_to_string(&mut answer)?;
    anyhow::ensure!(answer.starts_with("HTTP/1.1 200") && answer.contains("\"folio-cloud\""), "what answers at {addr} is not well");
    Ok(())
}

/// Why [`serve`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Asked,
    /// A server of one's own with other settings: it is to be served again, on another runtime, so that nothing
    /// of the last one stays.
    Again,
}

/// Bind and serve until asked to stop. Prints `listening on <address>` on stdout once ready. `cfg` keeps the
/// ports it got.
pub async fn serve(kept: &mut Config) -> Result<End> {
    let mut cfg = kept.clone();
    let listener = tokio::net::TcpListener::bind(cfg.listen).await.with_context(|| format!("binding {}", cfg.listen))?;
    let addr = listener.local_addr()?;
    (kept.listen, cfg.listen) = (addr, addr);
    if cfg.dev && cfg.public_url.is_none() {
        // Browsers allow WebAuthn over plain http only on localhost, and not on an IP address.
        cfg.public_url = Some(format!("http://localhost:{}", addr.port()));
    }
    let panel = match cfg.admin_listen {
        None => None,
        Some(at) => {
            let l = tokio::net::TcpListener::bind(at).await.with_context(|| format!("binding {at} for the administration panel (--admin-listen)"))?;
            kept.admin_listen = Some(l.local_addr()?);
            let url = cfg.admin_url.clone().unwrap_or_else(|| format!("http://localhost:{}", l.local_addr().map_or(at.port(), |a| a.port())));
            Some((l, url))
        }
    };
    let panel_port = kept.admin_listen.map(|a| a.port());
    let app = App::new(cfg)?;
    let trusted = Arc::new(app.cfg.trusted_proxies.clone());
    if let Some((l, url)) = panel {
        let r = admin::router(Arc::new(admin::Admin::new(app.clone(), &url)?)).layer(axum::middleware::from_fn_with_state(trusted.clone(), proxy::caller));
        folio_log::info("admin: listening", &[("address", folio_log::text(l.local_addr()?.to_string())), ("url", folio_log::text(&url))]);
        println!("administration panel at {url}");
        if app.home.is_none() && app.cfg.admin_email.is_some() {
            let given = app.cfg.admin_email.clone();
            let code = app.db(move |db| if db.has_admin()? { Ok(None) } else { db.code_to_say(given.as_deref()) }).await?;
            if let Some(c) = code {
                home::say_code(&c);
            }
        }
        tokio::spawn(async move { axum::serve(l, r.into_make_service_with_connect_info::<SocketAddr>()).await });
    }
    if let Some(at) = app.cfg.metrics_listen {
        let l = tokio::net::TcpListener::bind(at).await.with_context(|| format!("binding {at} for the metrics (--metrics-listen)"))?;
        println!("metrics at http://{}/metrics", l.local_addr()?);
        let r = metrics::router(app.clone());
        tokio::spawn(async move { axum::serve(l, r).await });
    }
    if app.cfg.dev {
        folio_log::warn("cloud: development mode: sign-in codes are readable at /dev/last-code; never use this on a public server", &[]);
        eprintln!("folio-cloud: --dev: sign-in codes are not mailed but readable at GET /dev/last-code. Never use this on a public server.");
    }
    folio_log::info("cloud: listening", &[("address", folio_log::text(addr.to_string())), ("dev", app.cfg.dev.into())]);
    println!("listening on {addr}");
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
    {
        let app = app.clone();
        tokio::spawn(async move {
            let mut t = tokio::time::interval(app.cfg.compact_every);
            loop {
                // The first at once: a backup may be late, or an account's time over.
                t.tick().await;
                let a = app.clone();
                if let Err(e) = tokio::task::spawn_blocking(move || every_so_often(&a)).await {
                    folio_log::error("cloud: the periodic tasks failed", &[("error", folio_log::err(&e))]);
                }
            }
        });
    }
    if !app.is_own() {
        tokio::spawn(billing::watch(app.clone()));
    }
    let own = app.home.clone();
    if app.is_own() {
        let a = app.clone();
        app.db(move |db| license::own::settle(&a, db)).await?;
        tokio::spawn(license::own::watch(app.clone()));
    }
    if own.is_some() {
        tokio::spawn(home::renew(app.clone()));
        tokio::spawn(home::cloudflare::watch(app.clone()));
    }
    let tunnel = home::cloudflare::tunnel(&app);
    let mut router = http::router(app.clone()).layer(axum::middleware::from_fn(site::website));
    if let Some(dir) = &kept.web_dir {
        router = router.layer(axum::middleware::from_fn_with_state(Arc::new(site::Site::read(dir)?), site::page));
    }
    // Around everything: what comes to the pages' own name takes another route.
    let router = axum::Router::new().fallback_service(router).layer(axum::middleware::from_fn_with_state(app, pages::own_name));
    let router = router.layer(axum::middleware::from_fn_with_state(trusted, proxy::caller));
    if let Some(h) = own {
        let certs = (h.settings().way != home::settings::Way::Proxy).then(|| h.certs.clone());
        // The caller as the rest expects it.
        let router = router.layer(axum::middleware::map_request(|mut r: axum::extract::Request| async move {
            if let Some(axum::extract::ConnectInfo(home::tls::Peer(p))) = r.extensions().get().copied() {
                r.extensions_mut().insert(axum::extract::ConnectInfo(p));
            }
            r
        }));
        let s = axum::serve(home::tls::Ready::new(listener, certs, panel_port.filter(|_| kept.web_dir.is_none()))?, router.into_make_service_with_connect_info::<home::tls::Peer>()).with_graceful_shutdown(asked_to_stop());
        let end = tokio::select! {
            r = std::future::IntoFuture::into_future(s) => { folio_log::info("cloud: stopped", &[]); r.map(|()| End::Asked) }
            () = h.again.notified() => { folio_log::info("home: starting again with other settings", &[]); Ok(End::Again) }
        };
        if let Some(t) = tunnel {
            t.stop().await;
        }
        return Ok(end?);
    }
    axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(asked_to_stop())
        .await?;
    folio_log::info("cloud: stopped", &[]);
    Ok(End::Asked)
}
