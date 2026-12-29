//! `Store`: one SQLite file per notebook, one writer connection.

use crate::roles::Action;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use web_time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use folio_core::{Block, PageMeta, PageTreeEntry, block_to_canonical_json};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::{Map, Value};

use crate::order::{self, Jitter, MAX_KEY_LEN, Run, SHORT_KEY_LEN};
use crate::schema;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Synchronous {
    Off,
    /// WAL: fsync only at checkpoints. A power cut may lose the last commits
    /// but never corrupts the file.
    Normal,
    /// WAL: fsync the log on every commit (durable).
    Full,
}

impl Synchronous {
    fn sql(self) -> &'static str {
        match self {
            Synchronous::Off => "OFF",
            Synchronous::Normal => "NORMAL",
            Synchronous::Full => "FULL",
        }
    }
}

#[derive(Clone, Debug)]
pub struct StoreOptions {
    pub synchronous: Synchronous,
    /// Label of the program writing (`folio-app`, `folio-reader`…), written into every `ops` row
    /// (`ops.actor`, kept for compatibility).
    pub actor: String,
    /// SQLite page cache, KiB.
    pub cache_kib: i64,
    /// The member this handle acts as (`members.member_id`); its role decides what it may change
    /// (`roles.rs`). `"local"` is the implicit owner of a notebook that is not shared.
    pub member: String,
    /// This device's id. `None`: the one kept in the notebook file (kv `local.device_id`), made once
    /// per file. A restored backup gets a new one.
    pub device: Option<String>,
}

impl Default for StoreOptions {
    fn default() -> Self {
        Self { synchronous: Synchronous::Normal, actor: "local".into(), cache_kib: 32 * 1024, member: LOCAL_MEMBER.into(), device: None }
    }
}

/// The member of a notebook that is not shared: its owner.
pub const LOCAL_MEMBER: &str = "local";

/// kv key of this file's device id (device-local, never synced, dropped by a restore).
pub(crate) const KV_DEVICE_ID: &str = "local.device_id";

/// kv key of the member this file's handles act as once the notebook is in Folio Cloud (the account
/// id, written by [`Store::sync_apply_roster`]; device-local, never synced). A handle opened with
/// the default member ([`LOCAL_MEMBER`]) acts as it, so the app's many opens need not know.
pub const KV_SYNC_MEMBER: &str = "local.sync.member";

/// Who changes the notebook: a member, on a device.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Actor {
    pub member: String,
    pub device: String,
}

/// What every `ops` row records about who wrote it.
#[derive(Clone, Debug)]
pub(crate) struct OpActor {
    /// `ops.actor`: the program label.
    pub app: String,
    pub member: String,
    pub device: String,
}

/// Called before an existing notebook is migrated to a newer format (`from` < `to`), with the
/// notebook's file and key: the app makes a backup there. An error aborts the open, unmigrated.
pub type MigrationBackupHook = fn(db: &Path, dek: Option<&crate::crypto::Dek>, from: i64, to: i64) -> Result<()>;

static MIGRATION_BACKUP: std::sync::OnceLock<MigrationBackupHook> = std::sync::OnceLock::new();
static MIGRATE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Install the backup-before-migration hook (once, at startup). Without one (tests, tools) nothing is copied.
pub fn set_migration_backup_hook(hook: MigrationBackupHook) {
    let _ = MIGRATION_BACKUP.set(hook);
}

pub struct Store {
    pub(crate) conn: Connection,
    pub(crate) path: PathBuf,
    pub(crate) actor: OpActor,
    /// Role of `actor.member` (`None`: not a member or removed); refreshed when members change.
    pub(crate) role: Option<crate::roles::Role>,
    /// Number of local key rebalances performed by this handle (a rebalance
    /// re-keys a small window of blocks around the hot spot, never a whole page).
    pub rebalances: u64,
    /// Total number of block rows re-keyed by those rebalances.
    pub rows_rekeyed: u64,
    /// The block this handle placed last: (page, key, run it continued). Used to
    /// recognise "insert after / before the block I just inserted" runs.
    hint: Option<Hint>,
    jitter: Option<Jitter>,
    /// Data key of an encrypted notebook (zeroized on drop); `None` for a plain one.
    pub(crate) dek: Option<crate::crypto::Dek>,
    pub(crate) opts: StoreOptions,
    /// The CRDT documents' side of this handle (`crdt/mod.rs`).
    pub(crate) crdt: crate::crdt::CrdtState,
    /// Pages changed through a synced block of another ([`Store::take_synced`]).
    pub(crate) synced: std::collections::BTreeSet<String>,
}

type Hint = (String, String, Run);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inserted {
    /// A window of the page's keys around the insert position had to be re-keyed
    /// (the new key would have exceeded `MAX_KEY_LEN`).
    pub rebalanced: bool,
}

/// Result of [`Store::insert_block`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsertedBlock {
    /// The id the block got (the given one, or a generated one if it was empty).
    pub id: String,
    pub rebalanced: bool,
    /// Rows re-keyed by the rebalance (0 if none).
    pub rows_rekeyed: usize,
}

/// Columns of a block to change (`None` = leave as is). `checked: Some(None)`
/// clears the flag.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BlockPatch {
    pub text: Option<String>,
    pub kind: Option<String>,
    pub depth: Option<u32>,
    pub checked: Option<Option<bool>>,
    pub extra: Option<Map<String, Value>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpRecord {
    pub id: i64,
    pub ts_ms: i64,
    pub actor: String,
    pub page_id: Option<String>,
    pub block_id: Option<String>,
    pub kind: String,
    pub payload: Option<String>,
    /// Member, device and clock (`hlc.rs` encoding) of the row; `None` in rows written before
    /// format 11.
    pub member: Option<String>,
    pub device: Option<String>,
    pub hlc: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub pages: i64,
    pub blocks: i64,
    pub ops: i64,
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// `DateTime.toUtc().toIso8601String()` as Dart prints it (ms precision).
pub(crate) fn iso8601_now() -> String {
    iso8601_from_ms(now_ms())
}

/// [`iso8601_now`] for a given time (ms since the epoch).
pub(crate) fn iso8601_from_ms(t: i64) -> String {
    let secs = t.div_euclid(1000);
    let ms = t.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Append one row to `ops`, with the member, the device and a fresh HLC (persisted in the same
/// transaction as the change).
pub(crate) fn log_op(
    conn: &Connection,
    actor: &OpActor,
    page: Option<&str>,
    block: Option<&str>,
    kind: &str,
    payload: Option<&str>,
) -> Result<()> {
    let hlc = crate::hlc::tick(conn)?;
    conn.prepare_cached(
        "INSERT INTO ops(ts, actor, page_id, block_id, kind, payload, member, device, hlc) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
    )?
    .execute(params![now_ms(), actor.app, page, block, kind, payload, actor.member, actor.device, hlc.encode()])?;
    Ok(())
}

pub(crate) fn extra_to_sql(m: &Map<String, Value>) -> Option<String> {
    (!m.is_empty()).then(|| serde_json::to_string(m).expect("map serializes"))
}

pub(crate) fn extra_from_sql(s: Option<String>) -> Result<Map<String, Value>> {
    match s {
        None => Ok(Map::new()),
        Some(s) => match serde_json::from_str::<Value>(&s)? {
            Value::Object(m) => Ok(m),
            _ => bail!("extra column is not a JSON object"),
        },
    }
}

pub(crate) fn row_to_block(r: &rusqlite::Row) -> Result<Block> {
    let checked: Option<i64> = r.get(4)?;
    Ok(Block {
        id: r.get(0)?,
        kind: r.get(1)?,
        text: r.get(2)?,
        depth: r.get::<_, i64>(3)?.max(0) as u32,
        checked: checked.map(|c| c != 0),
        extra: extra_from_sql(r.get(5)?)?,
    })
}

/// The SQLite result code behind an error, when there is one (`-` otherwise); busy/locked = another process.
pub(crate) fn sqlite_code(e: &anyhow::Error) -> folio_log::Value {
    for c in e.chain() {
        if let Some(rusqlite::Error::SqliteFailure(f, _)) = c.downcast_ref::<rusqlite::Error>() {
            return folio_log::text(format!("{:?}/{}", f.code, f.extended_code));
        }
    }
    folio_log::Value::Word("-")
}

/// Marker left next to a restored notebook (`backup.rs`): its device id must not be the original's.
pub(crate) fn new_device_marker(db: &Path) -> PathBuf {
    let mut s = db.as_os_str().to_owned();
    s.push(".new-device");
    PathBuf::from(s)
}

/// This file's device id: the kept one, or a new random one (also when the file was just restored
/// from a backup, see [`new_device_marker`]).
fn device_id(conn: &Connection, db: &Path) -> Result<String> {
    let marker = new_device_marker(db);
    let restored = crate::fs::exists(&marker);
    let kept: Option<Vec<u8>> = if restored {
        None
    } else {
        conn.query_row("SELECT value FROM kv WHERE key = ?1", [KV_DEVICE_ID], |r| r.get(0)).optional()?
    };
    if let Some(id) = kept.and_then(|b| String::from_utf8(b).ok()).filter(|s| !s.is_empty()) {
        return Ok(id);
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    conn.execute("INSERT OR REPLACE INTO kv(key, value) VALUES (?1, ?2)", params![KV_DEVICE_ID, id.as_bytes()])?;
    if restored {
        // A restored copy is a new notebook, not the cloud one it came from: its link (cloud id,
        // cursor, counters, acknowledged outbox, uploaded attachments) goes. The member it acts as
        // stays: the `members` table no longer has `local` (the first roster renamed it), so without
        // it the copy could not be edited.
        let n = conn.execute("DELETE FROM kv WHERE key LIKE 'local.sync.%' AND key <> ?1", [KV_SYNC_MEMBER])?;
        conn.execute("DELETE FROM quill_shared", [])?;
        crate::history_share::forget(conn)?;
        if n > 0 {
            folio_log::info("store: restored copy unlinked from the cloud", &[("keys", n.into())]);
        }
        let _ = crate::fs::remove_file(&marker);
    }
    folio_log::info("store: new device id for this notebook file", &[("restored", restored.into())]);
    Ok(id)
}

fn op_from_row(r: &rusqlite::Row) -> rusqlite::Result<OpRecord> {
    Ok(OpRecord {
        id: r.get(0)?,
        ts_ms: r.get(1)?,
        actor: r.get(2)?,
        page_id: r.get(3)?,
        block_id: r.get(4)?,
        kind: r.get(5)?,
        payload: r.get(6)?,
        member: r.get(7)?,
        device: r.get(8)?,
        hlc: r.get(9)?,
    })
}

pub(crate) const BLOCK_COLS: &str = "id, kind, text, depth, checked, extra";

/// Whether this device's person administrates the team that owns the notebook.
const KV_LEADS: &str = "local.leads";

impl Store {
    // ------------------------------------------------------------ open/create

    /// Create a new PLAIN notebook (use [`Store::create_encrypted`] for one with a password).
    pub fn create(path: impl AsRef<Path>, opts: StoreOptions) -> Result<Self> {
        let path = path.as_ref();
        if crate::fs::exists(path) {
            bail!("{} already exists", path.display());
        }
        crate::encrypted::guard_plain(path)?;
        Self::open_inner(path, opts, true, None)
    }

    /// Open a PLAIN notebook. An encrypted one fails with
    /// [`crate::CryptoError::PasswordRequired`] (see [`Store::open_with_password`]).
    pub fn open(path: impl AsRef<Path>, opts: StoreOptions) -> Result<Self> {
        let path = path.as_ref();
        crate::encrypted::guard_plain(path)?;
        if !crate::fs::is_file(path) {
            bail!("{} does not exist", path.display());
        }
        Self::open_inner(path, opts, false, None)
    }

    pub fn open_or_create(path: impl AsRef<Path>, opts: StoreOptions) -> Result<Self> {
        let path = path.as_ref();
        crate::encrypted::guard_plain(path)?;
        Self::open_inner(path, opts, true, None)
    }

    pub(crate) fn open_inner(
        path: &Path,
        opts: StoreOptions,
        create: bool,
        key: Option<&crate::crypto::Dek>,
    ) -> Result<Self> {
        let t0 = web_time::Instant::now();
        let encrypted = key.is_some();
        let actor = opts.actor.clone();
        match Self::open_inner_impl(path, opts, create, key) {
            Ok(s) => {
                // Readers are opened all the time (each background read, the index, the learner): only debug and
                // without counting, unless opening was slow. The app's and the writer's connections are info.
                let reader = actor.contains("reader");
                let slow = t0.elapsed() >= std::time::Duration::from_millis(500);
                let level = if reader && !slow { folio_log::Level::Debug } else { folio_log::Level::Info };
                if folio_log::enabled(level) {
                    let (pages, blocks) = if reader { (None, None) } else { s.counts().map(|c| (Some(c.pages), Some(c.blocks))).unwrap_or((None, None)) };
                    folio_log::log(
                        level,
                        "store: notebook opened",
                        &[
                            ("path", path.into()),
                            ("encrypted", encrypted.into()),
                            ("new", create.into()),
                            ("actor", folio_log::text(&actor)),
                            ("role", folio_log::Value::Word(s.role.map_or("none", |r| r.as_str()))),
                            ("format", schema::stored_version(&s.conn).ok().into()),
                            ("pages", pages.into()),
                            ("blocks", blocks.into()),
                            ("ms", folio_log::since(t0)),
                        ],
                    );
                }
                Ok(s)
            }
            Err(e) => {
                folio_log::error(
                    "store: could not open notebook",
                    &[
                        ("path", path.into()),
                        ("encrypted", encrypted.into()),
                        ("new", create.into()),
                        ("actor", folio_log::text(&actor)),
                        ("sqlite", sqlite_code(&e)),
                        ("error", folio_log::err(&e)),
                        ("ms", folio_log::since(t0)),
                    ],
                );
                Err(e)
            }
        }
    }

    fn open_inner_impl(
        path: &Path,
        opts: StoreOptions,
        create: bool,
        key: Option<&crate::crypto::Dek>,
    ) -> Result<Self> {
        let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        if create {
            flags |= OpenFlags::SQLITE_OPEN_CREATE;
        }
        let mut conn = Connection::open_with_flags(path, flags)
            .with_context(|| format!("opening {}", path.display()))?;
        if let Some(dek) = key {
            crate::encrypted::apply_key(&conn, dek)?;
        }
        // In a browser everything happens in one thread, where waiting for another part of it would be for ever, and the
        // file is only ever saved between changes (`web.rs`): there is nothing for WAL to do.
        let (wait, journal) = if cfg!(target_arch = "wasm32") { (0, "MEMORY") } else { (5, "WAL") };
        conn.busy_timeout(std::time::Duration::from_secs(wait))?;
        let mode: String = conn.pragma_update_and_check(None, "journal_mode", journal, |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case(journal) {
            bail!("could not enable {journal} (got {mode})");
        }
        conn.pragma_update(None, "synchronous", opts.synchronous.sql())?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        conn.pragma_update(None, "cache_size", -opts.cache_kib)?;
        conn.pragma_update(None, "wal_autocheckpoint", 1000)?;
        {
            // One migration at a time, so two connections opening an old notebook back it up once.
            let _one = MIGRATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let from = schema::stored_version(&conn)?;
            let to = schema::latest_version();
            if from > 0 && from < to {
                if let Some(hook) = MIGRATION_BACKUP.get() {
                    // No copy, no migration: the notebook stays as it was and the open fails.
                    folio_log::info("store: backup before migration", &[("path", path.into()), ("from", from.into()), ("to", to.into())]);
                    hook(path, key, from, to).map_err(|e| {
                        folio_log::error("store: pre-migration backup failed; not migrating", &[("from", from.into()), ("to", to.into()), ("error", folio_log::err(&e))]);
                        e
                    }).context("backup before changing the notebook format")?;
                }
            }
            schema::migrate(&mut conn)?;
        }
        crate::links::ensure_links_schema(&conn)?;
        let device = match &opts.device {
            Some(d) => d.clone(),
            None => {
                let _one = MIGRATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                device_id(&conn, path)?
            }
        };
        let mut opts = opts;
        if opts.member == LOCAL_MEMBER {
            let kept: Option<Vec<u8>> = conn.query_row("SELECT value FROM kv WHERE key = ?1", [KV_SYNC_MEMBER], |r| r.get(0)).optional()?;
            if let Some(m) = kept.and_then(|b| String::from_utf8(b).ok()).filter(|m| !m.is_empty()) {
                opts.member = m;
            }
        }
        let role = crate::members::role_of(&conn, &opts.member)?;
        let crdt = crate::crdt::CrdtState::new(&opts.member, &device);
        Ok(Self {
            crdt,
            synced: Default::default(),
            conn,
            path: path.to_path_buf(),
            actor: OpActor { app: opts.actor.clone(), member: opts.member.clone(), device },
            role,
            rebalances: 0,
            rows_rekeyed: 0,
            hint: None,
            jitter: None,
            dek: key.cloned(),
            opts,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn set_synchronous(&self, s: Synchronous) -> Result<()> {
        self.conn.pragma_update(None, "synchronous", s.sql())?;
        Ok(())
    }

    /// Change the program label written into `ops.actor` (not the member: see [`StoreOptions::member`]).
    pub fn set_actor(&mut self, actor: impl Into<String>) {
        self.actor.app = actor.into();
    }

    /// The member and device this handle writes as.
    pub fn actor(&self) -> Actor {
        Actor { member: self.actor.member.clone(), device: self.actor.device.clone() }
    }

    /// The role of this handle's member (`None`: not a member of the notebook, or removed).
    pub fn role(&self) -> Option<crate::roles::Role> {
        self.role
    }

    /// May this handle's member do `action`?
    pub fn may(&self, action: crate::roles::Action) -> bool {
        use crate::roles::{Action, Role};
        crate::roles::allows_opt(self.role, action)
            // Who administrates the team the notebook is of is an editor in it, and decides as an owner does.
            || match action {
                Action::ManageNotebookSettings => self.role == Some(Role::Editor) && self.leads(),
                Action::OwnCalendars => self.role == Some(Role::Editor) && (self.leads() || self.cal_joint_allowed().unwrap_or(false)),
                _ => false,
            }
    }

    fn leads(&self) -> bool {
        self.kv_get(KV_LEADS).is_ok_and(|v| v.is_some_and(|v| v == b"1"))
    }

    /// Whether this person decides on the notebook without owning it: what the server's signed lists say.
    pub fn set_leads(&mut self, on: bool) -> Result<()> {
        self.require(crate::roles::Action::LocalDevice)?;
        if self.leads() != on {
            self.kv_set(KV_LEADS, if on { b"1" } else { b"0" })?;
        }
        Ok(())
    }

    /// The permission check every writing method starts with (`roles.rs`). Nothing is written on refusal.
    pub(crate) fn require(&self, action: crate::roles::Action) -> Result<()> {
        if self.may(action) {
            return Ok(());
        }
        folio_log::warn(
            "store: permission denied",
            &[("action", folio_log::Value::Word(action.as_str())), ("role", folio_log::Value::Word(self.role.map_or("none", |r| r.as_str())))],
        );
        Err(crate::roles::PermissionDenied { member: self.actor.member.clone(), action, role: self.role }.into())
    }

    /// Re-read this member's role (after the members table changed).
    pub fn refresh_role(&mut self) -> Result<()> {
        self.require(crate::roles::Action::LocalDevice)?;
        self.role = crate::members::role_of(&self.conn, &self.actor.member)?;
        Ok(())
    }

    /// A new clock value of this device (persisted).
    pub fn hlc_now(&mut self) -> Result<crate::hlc::HlcStamp> {
        self.require(crate::roles::Action::LocalDevice)?;
        let hlc = crate::hlc::tick(&self.conn)?;
        Ok(crate::hlc::HlcStamp { hlc, device: self.actor.device.clone() })
    }

    /// Merge a clock value seen from another device: later local values come after it.
    pub fn hlc_observe(&mut self, remote: &crate::hlc::HlcStamp) -> Result<crate::hlc::HlcStamp> {
        self.require(crate::roles::Action::LocalDevice)?;
        let hlc = crate::hlc::observe(&self.conn, remote.hlc)?;
        Ok(crate::hlc::HlcStamp { hlc, device: self.actor.device.clone() })
    }

    /// Fold the WAL into the main file and truncate it.
    pub fn checkpoint(&self) -> Result<()> {
        self.conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    /// Bytes of (main file, -wal, -shm).
    pub fn file_sizes(&self) -> (u64, u64, u64) {
        file_sizes(&self.path)
    }

    pub fn sqlite_version(&self) -> Result<String> {
        Ok(self.conn.query_row("SELECT sqlite_version()", [], |r| r.get(0))?)
    }

    pub fn has_fts5(&self) -> Result<bool> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM pragma_compile_options WHERE compile_options = 'ENABLE_FTS5'",
            [],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    pub fn schema_version(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT MAX(version) FROM schema_version", [], |r| r.get(0))?)
    }

    pub fn counts(&self) -> Result<Counts> {
        let c = |t: &str| -> rusqlite::Result<i64> {
            self.conn.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))
        };
        Ok(Counts { pages: c("pages")?, blocks: c("blocks")?, ops: c("ops")? })
    }

    /// On-disk bytes used by the named tables/indexes (via `dbstat`), if available.
    pub fn object_bytes(&self, names: &[&str]) -> Option<i64> {
        let mut total = 0;
        for n in names {
            let v: Option<i64> = self
                .conn
                .query_row("SELECT SUM(pgsize) FROM dbstat WHERE name = ?1", [n], |r| r.get(0))
                .ok()?;
            total += v.unwrap_or(0);
        }
        Some(total)
    }

    /// Whether the file reads well from end to end (`quick_check`: everything but the order of the indexes).
    pub fn is_sound(&self) -> Result<bool> {
        let r: String = self.conn.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        Ok(r == "ok")
    }

    /// Cross-checks: SQLite integrity, FTS indexes against their content
    /// tables, orphan blocks, duplicate order keys. Returns problems found.
    pub fn check_consistency(&self) -> Result<Vec<String>> {
        let mut bad = Vec::new();
        let ic: String = self.conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        if ic != "ok" {
            bad.push(format!("integrity_check: {ic}"));
        }
        for t in crate::search::INDEXES {
            let r = self
                .conn
                .execute(&format!("INSERT INTO {t}({t}, rank) VALUES('integrity-check', 1)"), []);
            if let Err(e) = r {
                bad.push(format!("{t} integrity-check: {e}"));
            }
        }
        let orphans: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM blocks b LEFT JOIN pages p ON p.id = b.page_id WHERE p.id IS NULL",
            [],
            |r| r.get(0),
        )?;
        if orphans > 0 {
            bad.push(format!("{orphans} orphan blocks"));
        }
        let fk: i64 =
            self.conn.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0))?;
        if fk > 0 {
            bad.push(format!("{fk} foreign key violations"));
        }
        Ok(bad)
    }

    /// Run `f` inside one IMMEDIATE transaction; commit on Ok, roll back on Err.
    /// (Used by tests to inject failures halfway through a change.)
    #[doc(hidden)]
    pub fn run_in_tx<T>(&mut self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        self.require(Action::Edit)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let v = f(&tx)?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(v)
    }

    // ------------------------------------------------------------------ pages

    /// Non-trashed pages, depth-first in sibling order; same semantics as
    /// `folio_core::Vault::page_tree` (parent = `parent_id` if it is a live
    /// page, else root; cycle members appended by id).
    pub fn page_tree(&self) -> Result<Vec<PageTreeEntry>> {
        struct Row {
            meta: Option<PageMeta>, // None = trashed
            parent: Option<String>,
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, parent_id, title, emoji, trashed_at, extra FROM pages ORDER BY sort_key, id",
        )?;
        let mut rows: Vec<Row> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        let mut q = stmt.query([])?;
        while let Some(r) = q.next()? {
            let id: String = r.get(0)?;
            let parent: Option<String> = r.get(1)?;
            let trashed: Option<String> = r.get(4)?;
            let meta = if trashed.is_none() {
                Some(PageMeta {
                    id: id.clone(),
                    title: r.get(2)?,
                    emoji: r.get(3)?,
                    parent_id: parent.clone(),
                    trashed_at: None,
                    extra: extra_from_sql(r.get(5)?)?,
                })
            } else {
                None
            };
            index.insert(id, rows.len());
            rows.push(Row { meta, parent });
        }
        let ids: Vec<&str> = {
            let mut v = vec![""; rows.len()];
            for (id, &i) in &index {
                v[i] = id.as_str();
            }
            v
        };
        let live = |i: usize| rows[i].meta.is_some();
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); rows.len()];
        let mut roots: Vec<usize> = Vec::new();
        for i in 0..rows.len() {
            if !live(i) {
                continue;
            }
            let parent = rows[i].parent.as_deref().filter(|p| !p.is_empty() && *p != ids[i]);
            match parent.and_then(|p| index.get(p).copied()).filter(|&pi| live(pi)) {
                Some(pi) => children[pi].push(i),
                None => roots.push(i),
            }
        }
        let mut out: Vec<(usize, u32)> = Vec::with_capacity(rows.len());
        let mut visited = vec![false; rows.len()];
        let walk = |roots: &[usize], out: &mut Vec<(usize, u32)>, visited: &mut Vec<bool>| {
            let mut stack: Vec<(usize, u32)> = roots.iter().rev().map(|&c| (c, 0)).collect();
            while let Some((i, d)) = stack.pop() {
                if std::mem::replace(&mut visited[i], true) {
                    continue;
                }
                out.push((i, d));
                for &k in children[i].iter().rev() {
                    stack.push((k, d + 1));
                }
            }
        };
        walk(&roots, &mut out, &mut visited);
        let mut rest: Vec<usize> = (0..rows.len()).filter(|&i| live(i) && !visited[i]).collect();
        rest.sort_unstable_by(|&a, &b| ids[a].cmp(ids[b]));
        for i in rest {
            if !visited[i] {
                walk(&[i], &mut out, &mut visited);
            }
        }
        Ok(out
            .into_iter()
            .map(|(i, depth)| PageTreeEntry { meta: rows[i].meta.clone().expect("live"), depth })
            .collect())
    }

    /// Create a page like folio-core's `create_page`: UUID id, one empty
    /// paragraph `<id>_b0`, appended last. In a notebook with sections, `None` means the first
    /// section (`sections.rs`).
    pub fn create_page(&mut self, parent: Option<&str>, title: &str) -> Result<PageMeta> {
        self.require(Action::Edit)?;
        let first = if parent.is_none() { self.first_section()? } else { None };
        self.create_page_raw(parent.or(first.as_deref()), title)
    }

    /// `create_page` without the sections rule (a section itself is made at the top).
    pub(crate) fn create_page_raw(&mut self, parent: Option<&str>, title: &str) -> Result<PageMeta> {
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(p) = parent {
            let n: i64 = tx.query_row("SELECT COUNT(*) FROM pages WHERE id = ?1", [p], |r| r.get(0))?;
            if n == 0 {
                bail!("parent page does not exist");
            }
        }
        let id = uuid::Uuid::new_v4().to_string();
        let last: Option<String> = tx.query_row("SELECT MAX(sort_key) FROM pages", [], |r| r.get(0))?;
        let key = order::key_between(last.as_deref(), None)?;
        tx.prepare_cached(
            "INSERT INTO pages(id, parent_id, sort_key, title, emoji, trashed_at, extra)
             VALUES (?1, ?2, ?3, ?4, NULL, NULL, '{}')",
        )?
        .execute(params![id, parent, key, title])?;
        tx.prepare_cached(
            "INSERT INTO blocks(id, page_id, ord, kind, text, depth, checked, extra)
             VALUES (?1, ?2, ?3, 'paragraph', '', 0, NULL, NULL)",
        )?
        .execute(params![format!("{id}_b0"), id, order::spread(1).remove(0)])?;
        log_op(&tx, &actor, Some(&id), None, "page.create", Some(&serde_json::json!({"title": title, "parent": parent}).to_string()))?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(PageMeta {
            id,
            title: title.to_string(),
            emoji: None,
            parent_id: parent.map(String::from),
            trashed_at: None,
            extra: Map::new(),
        })
    }

    /// Trash a page and its live subtree (same `trashedAt` for all). Returns
    /// the ids trashed, the requested page first.
    pub fn trash_page(&mut self, page_id: &str) -> Result<Vec<String>> {
        self.require(Action::Edit)?;
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let state: Option<Option<String>> = tx
            .query_row("SELECT trashed_at FROM pages WHERE id = ?1", [page_id], |r| r.get(0))
            .optional()?;
        match state {
            None => bail!("page does not exist"),
            Some(Some(_)) => bail!("page is already in the trash"),
            Some(None) => {}
        }
        let mut ids: Vec<String> = {
            let mut st = tx.prepare(
                "WITH RECURSIVE sub(id) AS (
                   SELECT ?1
                   UNION
                   SELECT p.id FROM pages p JOIN sub ON p.parent_id = sub.id WHERE p.trashed_at IS NULL)
                 SELECT id FROM sub",
            )?;
            st.query_map([page_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        if let Some(pos) = ids.iter().position(|i| i == page_id) {
            ids.swap(0, pos);
        }
        let stamp = Value::String(iso8601_now()).to_string();
        for id in &ids {
            tx.prepare_cached("UPDATE pages SET trashed_at = ?1 WHERE id = ?2")?.execute(params![stamp, id])?;
            log_op(&tx, &actor, Some(id), None, "page.trash", Some(&stamp))?;
        }
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(ids)
    }

    // ----------------------------------------------------------------- blocks

    /// A page's blocks in order.
    pub fn load_blocks(&self, page_id: &str) -> Result<Vec<Block>> {
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {BLOCK_COLS} FROM blocks WHERE page_id = ?1 ORDER BY ord"
        ))?;
        let mut q = st.query([page_id])?;
        let mut out = Vec::new();
        while let Some(r) = q.next()? {
            out.push(row_to_block(r)?);
        }
        Ok(out)
    }

    /// Order keys of a page, in order (diagnostics / tests).
    pub fn block_keys(&self, page_id: &str) -> Result<Vec<String>> {
        let mut st = self.conn.prepare_cached("SELECT ord FROM blocks WHERE page_id = ?1 ORDER BY ord")?;
        let v = st.query_map([page_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// The page with the most blocks: (page id, block count).
    pub fn largest_page(&self) -> Result<Option<(String, i64)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT page_id, COUNT(*) c FROM blocks GROUP BY page_id ORDER BY c DESC, page_id LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// Replace one block's text. One-row transaction: row + FTS (trigger) + op.
    /// Returns false if the block does not exist. Block ids are unique in the
    /// notebook, so exactly one row is addressed.
    pub fn update_block_text(&mut self, page_id: &str, block_id: &str, text: &str) -> Result<bool> {
        self.require(Action::Edit)?;
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(seq) = block_seq(&tx, page_id, block_id)? else { return Ok(false) };
        let synced = update_text(&tx, &actor, seq, page_id, block_id, text)?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        self.synced.extend(synced);
        Ok(true)
    }

    /// Like [`Store::update_block_text`], addressing the row by `seq` (see
    /// [`Store::block_row`]). Returns false if there is no such row.
    pub fn update_block_text_row(&mut self, row: i64, text: &str) -> Result<bool> {
        self.require(Action::Edit)?;
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some((page, id)) = row_ident(&tx, row)? else { return Ok(false) };
        let synced = update_text(&tx, &actor, row, &page, &id, text)?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        self.synced.extend(synced);
        Ok(true)
    }

    /// Change only the columns set in `patch` of one block (`text`, `kind`,
    /// `depth`, `checked`, `extra`). One-row transaction. The FTS trigger only
    /// fires when `text` is part of the patch. Returns false if the block does
    /// not exist (or the patch is empty).
    pub fn update_block_fields(&mut self, page_id: &str, block_id: &str, patch: &BlockPatch) -> Result<bool> {
        self.require(Action::Edit)?;
        if patch_is_empty(patch) {
            return Ok(false);
        }
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(seq) = block_seq(&tx, page_id, block_id)? else { return Ok(false) };
        let synced = update_fields(&tx, &actor, seq, page_id, block_id, patch)?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        self.synced.extend(synced);
        Ok(true)
    }

    /// Like [`Store::update_block_fields`], addressing the row by `seq`.
    pub fn update_block_fields_row(&mut self, row: i64, patch: &BlockPatch) -> Result<bool> {
        self.require(Action::Edit)?;
        if patch_is_empty(patch) {
            return Ok(false);
        }
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some((page, id)) = row_ident(&tx, row)? else { return Ok(false) };
        let synced = update_fields(&tx, &actor, row, &page, &id, patch)?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        self.synced.extend(synced);
        Ok(true)
    }

    /// The row handle (`seq`, stable for the block's lifetime) of a block.
    pub fn block_row(&self, page_id: &str, block_id: &str) -> Result<Option<i64>> {
        block_seq(&self.conn, page_id, block_id)
    }

    /// Where a block id lives in this notebook: (page id, row handle).
    pub fn find_block(&self, block_id: &str) -> Result<Option<(String, i64)>> {
        Ok(self
            .conn
            .prepare_cached("SELECT page_id, seq FROM blocks WHERE id = ?1")?
            .query_row([block_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?)
    }

    /// The id the block had in the v1 file, if the store had to replace it
    /// (empty or repeated v1 id). `None`: the id is the v1 id.
    pub fn block_v1_id(&self, page_id: &str, block_id: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT v1_id FROM blocks WHERE page_id = ?1 AND id = ?2")?
            .query_row(params![page_id, block_id], |r| r.get(0))
            .optional()?
            .flatten())
    }

    /// Number of blocks whose id differs from their v1 id (replaced at import
    /// or by the id migration).
    pub fn replaced_block_ids(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM blocks WHERE v1_id IS NOT NULL", [], |r| r.get(0))?)
    }

    /// Change a page's title (the FTS trigger keeps the title index in sync).
    pub fn rename_page(&mut self, page_id: &str, title: &str) -> Result<bool> {
        self.require(Action::Edit)?;
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let was: Option<String> = tx.prepare_cached("SELECT title FROM pages WHERE id = ?1")?.query_row([page_id], |r| r.get(0)).optional()?;
        let n = tx
            .prepare_cached("UPDATE pages SET title = ?1 WHERE id = ?2")?
            .execute(params![title, page_id])?;
        if n == 0 {
            return Ok(false);
        }
        log_op(&tx, &actor, Some(page_id), None, "page.rename", Some(&serde_json::json!({ "title": title }).to_string()))?;
        let pages = crate::related::name_row(&tx, &actor, page_id, was.as_deref().unwrap_or(""), title)?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        self.synced.extend(pages);
        Ok(true)
    }

    /// Move a live page under `new_parent` (`None`: the root), right after the sibling `after`
    /// (`None`: first among its new siblings). Refuses a parent that is the page itself or one of its
    /// descendants (a cycle), a trashed or missing parent, and an `after` that is not a live child of
    /// `new_parent`. The new sort key lies between `after` and the next sibling; if the siblings'
    /// keys leave no room (equal or foreign keys), they are spread again in their current order.
    pub fn move_page(&mut self, page_id: &str, new_parent: Option<&str>, after: Option<&str>) -> Result<()> {
        self.require(Action::Edit)?;
        let actor = self.actor.clone();
        let new_parent = new_parent.filter(|p| !p.is_empty());
        if after == Some(page_id) {
            bail!("cannot place a page after itself");
        }
        self.check_section_move(page_id, new_parent)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let live = |id: &str| -> Result<bool> {
            let t: Option<Option<String>> = tx.query_row("SELECT trashed_at FROM pages WHERE id = ?1", [id], |r| r.get(0)).optional()?;
            Ok(matches!(t, Some(None)))
        };
        if !live(page_id)? {
            bail!("page does not exist or is in the trash");
        }
        if let Some(p) = new_parent {
            if !live(p)? {
                bail!("new parent does not exist or is in the trash");
            }
            // Walk up from the new parent: meeting the page means a cycle.
            let mut cur = Some(p.to_string());
            let mut seen = std::collections::HashSet::new();
            while let Some(c) = cur {
                if c == page_id {
                    bail!("cannot move a page inside itself");
                }
                if !seen.insert(c.clone()) {
                    break;
                }
                cur = tx
                    .query_row("SELECT parent_id FROM pages WHERE id = ?1", [&c], |r| r.get::<_, Option<String>>(0))
                    .optional()?
                    .flatten()
                    .filter(|x| !x.is_empty() && *x != c);
            }
        }
        // Live siblings under the new parent, in order, without the page itself.
        let siblings: Vec<(String, String)> = {
            let mut st = tx.prepare(
                "SELECT id, sort_key FROM pages
                  WHERE trashed_at IS NULL AND id <> ?1
                    AND ((?2 IS NULL AND (parent_id IS NULL OR parent_id = '' OR parent_id = id
                          OR NOT EXISTS (SELECT 1 FROM pages q WHERE q.id = pages.parent_id AND q.trashed_at IS NULL)))
                         OR parent_id = ?2)
                  ORDER BY sort_key, id",
            )?;
            st.query_map(params![page_id, new_parent], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let pos = match after {
            None => 0,
            Some(a) => match siblings.iter().position(|(id, _)| id == a) {
                Some(i) => i + 1,
                None => bail!("`after` is not a page under the new parent"),
            },
        };
        let lo = pos.checked_sub(1).map(|i| siblings[i].1.as_str());
        let hi = siblings.get(pos).map(|s| s.1.as_str());
        let ok_keys = lo.is_none_or(order::is_valid_key) && hi.is_none_or(order::is_valid_key) && (lo.is_none() || hi.is_none() || lo < hi);
        let key = if ok_keys { order::key_between(lo, hi).ok() } else { None };
        match key {
            Some(k) => {
                tx.execute("UPDATE pages SET parent_id = ?1, sort_key = ?2 WHERE id = ?3", params![new_parent, k, page_id])?;
            }
            None => {
                let mut ids: Vec<&str> = siblings.iter().map(|s| s.0.as_str()).collect();
                ids.insert(pos, page_id);
                let keys = order::spread(ids.len());
                for (id, k) in ids.iter().zip(keys) {
                    tx.execute("UPDATE pages SET sort_key = ?1 WHERE id = ?2", params![k, id])?;
                }
                tx.execute("UPDATE pages SET parent_id = ?1 WHERE id = ?2", params![new_parent, page_id])?;
            }
        }
        log_op(&tx, &actor, Some(page_id), None, "page.move", Some(&serde_json::json!({ "parent": new_parent, "after": after }).to_string()))?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(())
    }

    /// Set (or, with `None` or an empty string, remove) a page's icon (the `emoji` column). Returns
    /// false if the page does not exist.
    pub fn set_page_icon(&mut self, page_id: &str, icon: Option<&str>) -> Result<bool> {
        self.require(Action::Edit)?;
        let actor = self.actor.clone();
        let icon = icon.map(str::trim).filter(|i| !i.is_empty());
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let n = tx.execute("UPDATE pages SET emoji = ?1 WHERE id = ?2", params![icon, page_id])?;
        if n == 0 {
            return Ok(false);
        }
        log_op(&tx, &actor, Some(page_id), None, "page.icon", Some(&serde_json::json!({ "icon": icon }).to_string()))?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(true)
    }

    /// The pictures in use as icons of pages and callouts (`attachments/…`), each once.
    pub fn picture_icons(&self) -> Result<Vec<String>> {
        self.require(Action::Read)?;
        let v = self
            .conn
            .prepare(
                "SELECT emoji AS icon FROM pages WHERE emoji LIKE 'attachments/%'
                 UNION SELECT json_extract(extra, '$.icon') FROM blocks WHERE kind = 'callout' AND json_extract(extra, '$.icon') LIKE 'attachments/%'
                 ORDER BY icon LIMIT 40",
            )?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Give every block of the page with an empty id a fresh unique id. Since
    /// schema version 2 block ids are unique and non-empty by construction
    /// (UNIQUE index + trigger; import replaces bad v1 ids), so this finds
    /// nothing to do on a healthy notebook and returns 0. Kept for callers that
    /// used it to clean up pages imported by older builds. The original id is
    /// kept in `v1_id`.
    pub fn repair_block_ids(&mut self, page_id: &str) -> Result<usize> {
        self.require(Action::LocalDevice)?;
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let rows: Vec<i64> = {
            let mut st = tx.prepare_cached("SELECT seq FROM blocks WHERE page_id = ?1 AND id = ''")?;
            st.query_map([page_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        for seq in &rows {
            let new_id = fresh_block_id(page_id);
            tx.prepare_cached("UPDATE blocks SET v1_id = COALESCE(v1_id, id), id = ?1 WHERE seq = ?2")?
                .execute(params![new_id, seq])?;
        }
        if !rows.is_empty() {
            log_op(&tx, &actor, Some(page_id), None, "page.repair_ids", Some(&serde_json::json!({ "blocks": rows.len() }).to_string()))?;
            crate::crdt::commit(tx, &mut self.crdt)?;
        }
        Ok(rows.len())
    }

    /// Small key/value area (`kv` table).
    pub fn kv_get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get::<_, Vec<u8>>(0))
            .optional()?)
    }

    /// Write a kv entry. The check depends on the key (`roles::kv_action`): `local.` and `ui.` keys are
    /// device state and `settings.notebook` is each person's own (always allowed), the rest needs `Edit`.
    pub fn kv_set(&mut self, key: &str, value: &[u8]) -> Result<()> {
        self.require(crate::roles::kv_action(key))?;
        if key != crate::crdt::rec::KV_PREFS && key != crate::crdt::rec::KV_SEEDED {
            self.conn.execute("INSERT OR REPLACE INTO kv(key, value) VALUES (?1, ?2)", params![key, value])?;
            return Ok(());
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("INSERT OR REPLACE INTO kv(key, value) VALUES (?1, ?2)", params![key, value])?;
        crate::crdt::commit(tx, &mut self.crdt)
    }

    /// Remove a kv entry, with the check of [`Store::kv_set`]. Was it there?
    pub fn kv_delete(&mut self, key: &str) -> Result<bool> {
        self.require(crate::roles::kv_action(key))?;
        Ok(self.conn.execute("DELETE FROM kv WHERE key = ?1", [key])? > 0)
    }

    /// Insert `block` between `prev` and `next` (block ids). `prev = None`: directly
    /// before `next`; `next = None`: directly after `prev`; both `None`: at the end.
    /// Errors if `block.id` is already used anywhere in the notebook (an empty id
    /// is replaced by a generated one; [`Store::insert_block`] returns it).
    pub fn insert_block_between(
        &mut self,
        page_id: &str,
        prev: Option<&str>,
        next: Option<&str>,
        block: &Block,
    ) -> Result<Inserted> {
        self.require(Action::Edit)?;
        let r = self.insert_block(page_id, prev, next, block)?;
        Ok(Inserted { rebalanced: r.rebalanced })
    }

    /// [`Store::insert_block`] with the final id and rebalance statistics.
    pub fn insert_block(
        &mut self,
        page_id: &str,
        prev: Option<&str>,
        next: Option<&str>,
        block: &Block,
    ) -> Result<InsertedBlock> {
        self.require(Action::Edit)?;
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id = if block.id.is_empty() {
            format!("{page_id}_b{}", uuid::Uuid::new_v4().simple())
        } else {
            block.id.clone()
        };
        if tx.prepare_cached("SELECT 1 FROM blocks WHERE id = ?1")?.exists([&id])? {
            bail!("block id {id:?} already exists in this notebook");
        }
        let (key, rekeyed, run) = place_key(&tx, &actor, page_id, prev, next, None, &self.hint, &mut self.jitter)?;
        tx.prepare_cached(
            "INSERT INTO blocks(id, page_id, ord, kind, text, depth, checked, extra)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        )?
        .execute(params![
            id,
            page_id,
            key,
            block.kind,
            block.text,
            block.depth as i64,
            block.checked.map(i64::from),
            extra_to_sql(&block.extra)
        ])?;
        crate::links::process_dirty(&tx)?;
        log_op(&tx, &actor, Some(page_id), Some(&id), "block.insert", Some(&block_to_canonical_json(block)))?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        self.hint = Some((page_id.to_string(), key, run));
        if let Some(n) = rekeyed {
            self.rebalances += 1;
            self.rows_rekeyed += n as u64;
        }
        Ok(InsertedBlock { id, rebalanced: rekeyed.is_some(), rows_rekeyed: rekeyed.unwrap_or(0) })
    }

    pub fn delete_block(&mut self, page_id: &str, block_id: &str) -> Result<bool> {
        self.require(Action::Edit)?;
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(seq) = block_seq(&tx, page_id, block_id)? else { return Ok(false) };
        delete_row(&tx, &actor, seq, page_id, block_id)?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(true)
    }

    /// Like [`Store::delete_block`], addressing the row by `seq`.
    pub fn delete_block_row(&mut self, row: i64) -> Result<bool> {
        self.require(Action::Edit)?;
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some((page, id)) = row_ident(&tx, row)? else { return Ok(false) };
        delete_row(&tx, &actor, row, &page, &id)?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(true)
    }

    /// Move a block between `prev` and `next` (same conventions as `insert_block_between`).
    pub fn move_block(
        &mut self,
        page_id: &str,
        block_id: &str,
        prev: Option<&str>,
        next: Option<&str>,
    ) -> Result<Inserted> {
        self.require(Action::Edit)?;
        let actor = self.actor.clone();
        if prev == Some(block_id) || next == Some(block_id) {
            bail!("cannot move a block relative to itself");
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (seq, _) = block_ord(&tx, page_id, block_id)?;
        let (key, rekeyed, run) = place_key(&tx, &actor, page_id, prev, next, Some(seq), &self.hint, &mut self.jitter)?;
        tx.prepare_cached("UPDATE blocks SET ord = ?1 WHERE seq = ?2")?.execute(params![key, seq])?;
        log_op(&tx, &actor, Some(page_id), Some(block_id), "block.move", Some(&serde_json::json!({"after": prev, "before": next}).to_string()))?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        self.hint = Some((page_id.to_string(), key, run));
        if let Some(n) = rekeyed {
            self.rebalances += 1;
            self.rows_rekeyed += n as u64;
        }
        Ok(Inserted { rebalanced: rekeyed.is_some() })
    }

    /// Make the key generator deterministic-random ("jitter", reduces key
    /// collisions between two devices inserting at the same position). `None`
    /// (the default) turns it off. Same seed + same operations = same keys.
    pub fn set_key_jitter(&mut self, seed: Option<u64>) {
        self.jitter = seed.map(Jitter::new);
    }

    // ---------------------------------------------------------------- history

    /// Every operation after `after_id` (0: all), oldest first.
    pub fn ops_since(&self, after_id: i64) -> Result<Vec<OpRecord>> {
        let mut st = self.conn.prepare_cached(
            "SELECT id, ts, actor, page_id, block_id, kind, payload, member, device, hlc FROM ops WHERE id > ?1 ORDER BY id",
        )?;
        let v = st.query_map([after_id], op_from_row)?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Operations touching a page, newest first.
    pub fn page_history(&self, page_id: &str, limit: usize) -> Result<Vec<OpRecord>> {
        let mut st = self.conn.prepare_cached(
            "SELECT id, ts, actor, page_id, block_id, kind, payload, member, device, hlc FROM ops
             WHERE page_id = ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let v = st
            .query_map(params![page_id, limit as i64], op_from_row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }
}

pub fn file_sizes(db: &Path) -> (u64, u64, u64) {
    let len = |suffix: &str| {
        let mut p = db.as_os_str().to_owned();
        p.push(suffix);
        crate::fs::metadata(PathBuf::from(p)).map(|m| m.len()).unwrap_or(0)
    };
    (len(""), len("-wal"), len("-shm"))
}

fn block_ord(tx: &Connection, page: &str, id: &str) -> Result<(i64, String)> {
    tx.prepare_cached("SELECT seq, ord FROM blocks WHERE page_id = ?1 AND id = ?2")?
        .query_row(params![page, id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
        .ok_or_else(|| anyhow!("block not found"))
}

pub(crate) fn block_seq(conn: &Connection, page: &str, id: &str) -> Result<Option<i64>> {
    Ok(conn
        .prepare_cached("SELECT seq FROM blocks WHERE page_id = ?1 AND id = ?2")?
        .query_row(params![page, id], |r| r.get(0))
        .optional()?)
}

fn row_ident(conn: &Connection, seq: i64) -> Result<Option<(String, String)>> {
    Ok(conn
        .prepare_cached("SELECT page_id, id FROM blocks WHERE seq = ?1")?
        .query_row([seq], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?)
}

/// A new block id that cannot collide with a v1 id in practice.
pub(crate) fn fresh_block_id(page_id: &str) -> String {
    format!("{page_id}_r{}", uuid::Uuid::new_v4().simple())
}

/// The pages it reached through a synced block ([`crate::synced`]).
pub(crate) fn update_text(tx: &Connection, actor: &OpActor, seq: i64, page: &str, id: &str, text: &str) -> Result<Vec<String>> {
    let before = crate::related::before(tx, seq)?;
    tx.prepare_cached("UPDATE blocks SET text = ?1 WHERE seq = ?2")?.execute(params![text, seq])?;
    crate::links::process_dirty(tx)?;
    log_op(tx, actor, Some(page), Some(id), "block.text", Some(&serde_json::json!({ "text": text }).to_string()))?;
    let mut pages = match crate::synced::group_of(tx, seq)? {
        Some(g) => crate::synced::spread(tx, actor, seq, &g, &BlockPatch { text: Some(String::new()), ..Default::default() })?,
        None => Vec::new(),
    };
    if let Some(b) = before {
        pages.extend(crate::related::mirror(tx, actor, seq, &b)?);
    }
    Ok(pages)
}

pub(crate) fn patch_is_empty(p: &BlockPatch) -> bool {
    p.text.is_none() && p.kind.is_none() && p.depth.is_none() && p.checked.is_none() && p.extra.is_none()
}

pub(crate) fn update_fields(tx: &Connection, actor: &OpActor, seq: i64, page: &str, id: &str, patch: &BlockPatch) -> Result<Vec<String>> {
    use rusqlite::types::Value as Sql;
    let group = crate::synced::group_of(tx, seq)?;
    let before = if patch.text.is_some() { crate::related::before(tx, seq)? } else { None };
    let mut sets: Vec<&str> = Vec::new();
    let mut vals: Vec<Sql> = Vec::new();
    if let Some(t) = &patch.text {
        sets.push("text = ?");
        vals.push(Sql::Text(t.clone()));
    }
    if let Some(k) = &patch.kind {
        sets.push("kind = ?");
        vals.push(Sql::Text(k.clone()));
    }
    if let Some(d) = patch.depth {
        sets.push("depth = ?");
        vals.push(Sql::Integer(d as i64));
    }
    if let Some(c) = patch.checked {
        sets.push("checked = ?");
        vals.push(c.map_or(Sql::Null, |b| Sql::Integer(i64::from(b))));
    }
    if let Some(e) = &patch.extra {
        sets.push("extra = ?");
        vals.push(extra_to_sql(e).map_or(Sql::Null, Sql::Text));
    }
    vals.push(Sql::Integer(seq));
    let sql = format!("UPDATE blocks SET {} WHERE seq = ?", sets.join(", "));
    tx.prepare_cached(&sql)?.execute(rusqlite::params_from_iter(vals))?;
    crate::links::process_dirty(tx)?;
    let payload = serde_json::json!({
        "text": patch.text, "kind": patch.kind, "depth": patch.depth,
        "checked": patch.checked, "extra": patch.extra,
    })
    .to_string();
    log_op(tx, actor, Some(page), Some(id), "block.update", Some(&payload))?;
    // (a block that joins a group, or leaves it, changes nobody)
    let mut pages = match group {
        Some(g) if patch.extra.is_none() || crate::synced::group_of(tx, seq)?.as_ref() == Some(&g) => crate::synced::spread(tx, actor, seq, &g, patch)?,
        _ => Vec::new(),
    };
    if let Some(b) = before {
        pages.extend(crate::related::mirror(tx, actor, seq, &b)?);
    }
    Ok(pages)
}

fn delete_row(tx: &Connection, actor: &OpActor, seq: i64, page: &str, id: &str) -> Result<()> {
    let old: Block = {
        let mut st = tx.prepare_cached(&format!("SELECT {BLOCK_COLS} FROM blocks WHERE seq = ?1"))?;
        let mut q = st.query([seq])?;
        match q.next()? {
            Some(r) => row_to_block(r)?,
            None => bail!("block not found"),
        }
    };
    tx.prepare_cached("DELETE FROM blocks WHERE seq = ?1")?.execute([seq])?;
    // the payload keeps the deleted block, so history can restore it
    log_op(tx, actor, Some(page), Some(id), "block.delete", Some(&block_to_canonical_json(&old)))
}

/// Order keys of the two blocks that bound the new position.
fn neighbors(
    tx: &Connection,
    page: &str,
    prev: Option<&str>,
    next: Option<&str>,
    exclude_seq: Option<i64>,
) -> Result<(Option<String>, Option<String>)> {
    let ex = exclude_seq.unwrap_or(-1);
    let one = |sql: &str, p: &[&dyn rusqlite::ToSql]| -> Result<Option<String>> {
        Ok(tx.prepare_cached(sql)?.query_row(p, |r| r.get(0)).optional()?)
    };
    Ok(match (prev, next) {
        (Some(p), Some(n)) => {
            // `next` may no longer be adjacent to `prev`: bound by the true successor
            let lo = block_ord(tx, page, p)?.1;
            let hi = block_ord(tx, page, n)?.1;
            let succ = one(
                "SELECT ord FROM blocks WHERE page_id = ?1 AND ord > ?2 AND seq != ?3 ORDER BY ord LIMIT 1",
                &[&page, &lo, &ex],
            )?;
            let hi = match succ {
                Some(s) if s < hi => s,
                _ => hi,
            };
            (Some(lo), Some(hi))
        }
        (Some(p), None) => {
            let lo = block_ord(tx, page, p)?.1;
            let hi = one(
                "SELECT ord FROM blocks WHERE page_id = ?1 AND ord > ?2 AND seq != ?3 ORDER BY ord LIMIT 1",
                &[&page, &lo, &ex],
            )?;
            (Some(lo), hi)
        }
        (None, Some(n)) => {
            let hi = block_ord(tx, page, n)?.1;
            let lo = one(
                "SELECT ord FROM blocks WHERE page_id = ?1 AND ord < ?2 AND seq != ?3 ORDER BY ord DESC LIMIT 1",
                &[&page, &hi, &ex],
            )?;
            (lo, Some(hi))
        }
        (None, None) => {
            let lo = one(
                "SELECT ord FROM blocks WHERE page_id = ?1 AND seq != ?2 ORDER BY ord DESC LIMIT 1",
                &[&page, &ex],
            )?;
            (lo, None)
        }
    })
}

/// Which run the new key continues, judged from the block this handle placed
/// last: (detected, to use). A run is only acted on (counter keys) once it has
/// been seen twice in a row in the same direction, so one-off inserts and
/// zig-zag patterns keep using plain midpoints.
fn run_for(hint: &Option<Hint>, page: &str, lo: Option<&str>, hi: Option<&str>) -> (Run, Run) {
    match hint {
        Some((p, k, prev_run)) if p == page => {
            let seen = if lo == Some(k.as_str()) {
                Run::Ascending
            } else if hi == Some(k.as_str()) {
                Run::Descending
            } else {
                Run::None
            };
            (seen, if seen == *prev_run { seen } else { Run::None })
        }
        _ => (Run::None, Run::None),
    }
}

/// The key for a block going between `prev` and `next`. If it would be longer
/// than `MAX_KEY_LEN`, a window of blocks around the position is re-keyed first
/// (returns how many) and the key is computed again. Also returns the run the
/// insert continued (for the hint).
#[allow(clippy::too_many_arguments)]
fn place_key(
    tx: &Connection,
    actor: &OpActor,
    page: &str,
    prev: Option<&str>,
    next: Option<&str>,
    exclude: Option<i64>,
    hint: &Option<Hint>,
    jitter: &mut Option<Jitter>,
) -> Result<(String, Option<usize>, Run)> {
    let (lo, hi) = neighbors(tx, page, prev, next, exclude)?;
    let (seen, run) = run_for(hint, page, lo.as_deref(), hi.as_deref());
    let key = order::key_between_with(lo.as_deref(), hi.as_deref(), run, jitter.as_mut())?;
    if key.len() <= MAX_KEY_LEN {
        return Ok((key, None, seen));
    }
    let n = rebalance_window(tx, actor, page, lo.as_deref(), hi.as_deref(), exclude)?;
    let (lo, hi) = neighbors(tx, page, prev, next, exclude)?;
    let (_, run) = run_for(hint, page, lo.as_deref(), hi.as_deref());
    let key = order::key_between_with(lo.as_deref(), hi.as_deref(), run, jitter.as_mut())?;
    Ok((key, Some(n), seen))
}

/// Up to `limit` rows of `page` on one side of a gap, nearest first, as
/// (seq, ord); `start` (the nearest key) is included. `None`: nothing on that side.
fn fetch_side(
    tx: &Connection,
    page: &str,
    start: Option<&str>,
    up: bool,
    exclude: i64,
    limit: usize,
) -> Result<Vec<(i64, String)>> {
    let Some(start) = start else { return Ok(Vec::new()) };
    let sql = if up {
        "SELECT seq, ord FROM blocks WHERE page_id = ?1 AND ord >= ?2 AND seq != ?3 ORDER BY ord LIMIT ?4"
    } else {
        "SELECT seq, ord FROM blocks WHERE page_id = ?1 AND ord <= ?2 AND seq != ?3 ORDER BY ord DESC LIMIT ?4"
    };
    let mut st = tx.prepare_cached(sql)?;
    let v = st
        .query_map(params![page, start, exclude, limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(v)
}

/// Re-key a window of blocks around the gap (`lo`, `hi`). The window starts at
/// a handful of rows on each side and doubles until the keys that result from
/// spreading its rows evenly between the two (unchanged) blocks just outside it
/// are all at most `SHORT_KEY_LEN` characters. Hammering one spot makes the
/// keys there longer and denser, so the window grows with the damage (a few
/// dozen rows for ordinary typing, more the longer one spot is hammered, the
/// whole page only if every key of it is long); the amortised cost stays a
/// small constant number of rows per insert. Spreading leaves room for ~4000
/// inserts per gap. `exclude` is a block that is being moved and must not count.
/// Returns the number of blocks re-keyed.
fn rebalance_window(
    tx: &Connection,
    actor: &OpActor,
    page: &str,
    lo: Option<&str>,
    hi: Option<&str>,
    exclude: Option<i64>,
) -> Result<usize> {
    let ex = exclude.unwrap_or(-1);
    if exclude.is_some() {
        // the moved block is re-keyed right after; get its old key out of the way
        tx.prepare_cached("UPDATE blocks SET ord = '~' || seq WHERE seq = ?1")?.execute([ex])?;
    }
    let mut per_side = 4usize;
    let (window, keys) = loop {
        let mut left = fetch_side(tx, page, lo, false, ex, per_side + 1)?;
        let mut right = fetch_side(tx, page, hi, true, ex, per_side + 1)?;
        let lbound = (left.len() > per_side).then(|| left.pop().expect("non-empty").1);
        let rbound = (right.len() > per_side).then(|| right.pop().expect("non-empty").1);
        left.reverse();
        left.extend(right);
        let window = left;
        if window.is_empty() {
            return Ok(0);
        }
        let keys = order::spread_between(lbound.as_deref(), rbound.as_deref(), window.len())?;
        let whole_side = lbound.is_none() && rbound.is_none();
        if whole_side || keys.iter().all(|k| k.len() <= SHORT_KEY_LEN) {
            break (window, keys);
        }
        per_side *= 2;
    };
    // two passes: the unique index is checked row by row and new keys may equal old ones
    {
        let mut tmp = tx.prepare_cached("UPDATE blocks SET ord = '~' || seq WHERE seq = ?1")?;
        for (seq, _) in &window {
            tmp.execute([seq])?;
        }
        let mut up = tx.prepare_cached("UPDATE blocks SET ord = ?1 WHERE seq = ?2")?;
        for ((seq, _), key) in window.iter().zip(&keys) {
            up.execute(params![key, seq])?;
        }
    }
    let first: String = tx.query_row("SELECT id FROM blocks WHERE seq = ?1", [window[0].0], |r| r.get(0))?;
    let last: String = tx.query_row("SELECT id FROM blocks WHERE seq = ?1", [window[window.len() - 1].0], |r| r.get(0))?;
    log_op(
        tx,
        actor,
        Some(page),
        None,
        "page.rebalance",
        Some(&serde_json::json!({"blocks": window.len(), "first": first, "last": last}).to_string()),
    )?;
    Ok(window.len())
}
