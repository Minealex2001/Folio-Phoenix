//! The server's SQLite (WAL): the C2 subset of docs/PLAN_FOLIO_CLOUD.md 7.3. Everything here is
//! synchronous; the async side calls it on blocking threads behind one mutex (one writer).
//!
//! Nothing stored here opens anything: batch bodies are sealed, sessions are kept as SHA-256 hashes,
//! devices as public keys.

use std::path::Path;

use anyhow::{Context, Result, bail};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::wire::{Role, Roster, RosterDevice, RosterMember, StoredBatch};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = "
CREATE TABLE accounts (
  id TEXT PRIMARY KEY, created_at INTEGER NOT NULL, email TEXT NOT NULL UNIQUE,
  email_verified INTEGER NOT NULL, display_name TEXT,
  plan TEXT NOT NULL DEFAULT 'free', delete_after INTEGER
);
CREATE TABLE devices (
  id TEXT PRIMARY KEY, account_id TEXT NOT NULL, ed25519 BLOB NOT NULL,
  label TEXT, created_at INTEGER NOT NULL, revoked_at INTEGER, last_seen INTEGER
);
CREATE INDEX devices_account ON devices(account_id);
CREATE TABLE sessions (token_hash BLOB PRIMARY KEY, device_id TEXT NOT NULL, expires_at INTEGER NOT NULL);
CREATE TABLE notebooks (
  id TEXT PRIMARY KEY, owner_id TEXT NOT NULL, own_password INTEGER NOT NULL DEFAULT 0,
  epoch INTEGER NOT NULL, bytes INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, deleted_at INTEGER,
  head_seq INTEGER NOT NULL DEFAULT 0,          -- last seq assigned
  compacted_upto INTEGER NOT NULL DEFAULT 0     -- batches up to here were deleted after a snapshot
);
CREATE TABLE members (
  notebook_id TEXT, account_id TEXT, role TEXT NOT NULL, added_at INTEGER NOT NULL, member_pub BLOB,
  PRIMARY KEY (notebook_id, account_id)
);
CREATE INDEX members_account ON members(account_id);
CREATE TABLE batches (
  notebook_id TEXT, seq INTEGER, device_id TEXT NOT NULL, epoch INTEGER NOT NULL, counter INTEGER NOT NULL,
  received_at INTEGER NOT NULL, body BLOB NOT NULL, PRIMARY KEY (notebook_id, seq)
) WITHOUT ROWID;
CREATE UNIQUE INDEX batches_counter ON batches(notebook_id, device_id, counter);
-- The last counter of each device per notebook (kept after its batches are compacted away).
CREATE TABLE device_counters (notebook_id TEXT, device_id TEXT, last INTEGER NOT NULL, PRIMARY KEY (notebook_id, device_id)) WITHOUT ROWID;
CREATE TABLE snapshots (
  notebook_id TEXT, doc_key TEXT, upto_seq INTEGER NOT NULL, blob_id TEXT NOT NULL, bytes INTEGER NOT NULL,
  created_at INTEGER NOT NULL, PRIMARY KEY (notebook_id, doc_key)
);
CREATE TABLE blobs (notebook_id TEXT, blob_id TEXT, bytes INTEGER NOT NULL, created_at INTEGER NOT NULL, PRIMARY KEY (notebook_id, blob_id));
";

/// Sessions last this long without use (renewed when used).
pub const SESSION_TTL_MS: i64 = 90 * 24 * 3600 * 1000;

pub fn now_ms() -> i64 {
    folio_log::now_ms()
}

pub fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// Who a session belongs to.
#[derive(Clone, Debug)]
pub struct Authed {
    pub account: Uuid,
    pub device: Uuid,
    pub device_key: [u8; 32],
}

/// A notebook's sequence state.
#[derive(Clone, Copy, Debug, Default)]
pub struct NbState {
    pub head: u64,
    pub compacted_upto: u64,
    pub epoch: u32,
}

pub enum PushOutcome {
    Stored { seq: u64 },
    /// The same device and counter was stored before with the same body: acknowledged again.
    Duplicate { seq: u64 },
    Replay { last: u64 },
}

pub struct Db {
    conn: Connection,
}

fn uuid_of(s: String) -> rusqlite::Result<Uuid> {
    s.parse().map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e)))
}

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let v: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if v == 0 {
            conn.execute_batch(SCHEMA)?;
            conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        } else if v > SCHEMA_VERSION {
            bail!("the database is of a newer server (schema {v}, this build knows {SCHEMA_VERSION})");
        }
        Ok(Db { conn })
    }

    // ------------------------------------------------------------ accounts, devices, sessions

    /// The account of `email`, created if new. Returns (account, created).
    pub fn account_for_email(&self, email: &str) -> Result<(Uuid, bool)> {
        if let Some(id) = self.conn.query_row("SELECT id FROM accounts WHERE email = ?1", [email], |r| uuid_of(r.get(0)?)).optional()? {
            return Ok((id, false));
        }
        let id = Uuid::new_v4();
        self.conn.execute("INSERT INTO accounts(id, created_at, email, email_verified) VALUES (?1, ?2, ?3, 0)", params![id.to_string(), now_ms(), email])?;
        Ok((id, true))
    }

    pub fn account_by_email(&self, email: &str) -> Result<Option<Uuid>> {
        Ok(self.conn.query_row("SELECT id FROM accounts WHERE email = ?1", [email], |r| uuid_of(r.get(0)?)).optional()?)
    }

    /// Register a device of `account` (or find it again with the same key). Returns false if the id
    /// belongs to another account or another key.
    pub fn register_device(&self, account: Uuid, device: Uuid, key: &[u8; 32], label: &str) -> Result<bool> {
        let existing: Option<(String, Vec<u8>)> =
            self.conn.query_row("SELECT account_id, ed25519 FROM devices WHERE id = ?1", [device.to_string()], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        match existing {
            Some((acc, k)) => Ok(acc == account.to_string() && k == key),
            None => {
                self.conn.execute(
                    "INSERT INTO devices(id, account_id, ed25519, label, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![device.to_string(), account.to_string(), key.to_vec(), label, now_ms()],
                )?;
                Ok(true)
            }
        }
    }

    pub fn new_session(&self, device: Uuid) -> Result<String> {
        let mut raw = [0u8; 32];
        getrandom::fill(&mut raw).expect("operating system random generator failed");
        let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        self.conn.execute(
            "INSERT INTO sessions(token_hash, device_id, expires_at) VALUES (?1, ?2, ?3)",
            params![token_hash(&token), device.to_string(), now_ms() + SESSION_TTL_MS],
        )?;
        Ok(token)
    }

    /// The device and account of a live session (renewed), or `None`.
    pub fn session(&self, token: &str) -> Result<Option<Authed>> {
        let h = token_hash(token);
        let row: Option<(String, String, Vec<u8>, i64)> = self
            .conn
            .query_row(
                "SELECT d.id, d.account_id, d.ed25519, s.expires_at FROM sessions s JOIN devices d ON d.id = s.device_id
                 WHERE s.token_hash = ?1 AND d.revoked_at IS NULL",
                [&h],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((dev, acc, key, exp)) = row else { return Ok(None) };
        let now = now_ms();
        if exp < now {
            return Ok(None);
        }
        // Renew at most once an hour (a write per request is not needed).
        if exp - now < SESSION_TTL_MS - 3600 * 1000 {
            self.conn.execute("UPDATE sessions SET expires_at = ?2 WHERE token_hash = ?1", params![h, now + SESSION_TTL_MS])?;
            self.conn.execute("UPDATE devices SET last_seen = ?2 WHERE id = ?1", params![dev, now])?;
        }
        let Ok(key) = <[u8; 32]>::try_from(key.as_slice()) else { return Ok(None) };
        Ok(Some(Authed { account: acc.parse()?, device: dev.parse()?, device_key: key }))
    }

    // ------------------------------------------------------------ notebooks and members

    /// Create a notebook owned by `owner`. Returns false if the id is taken by someone else's.
    pub fn create_notebook(&self, id: Uuid, owner: Uuid) -> Result<bool> {
        let existing: Option<String> = self.conn.query_row("SELECT owner_id FROM notebooks WHERE id = ?1", [id.to_string()], |r| r.get(0)).optional()?;
        if let Some(o) = existing {
            return Ok(o == owner.to_string());
        }
        let now = now_ms();
        self.conn.execute("INSERT INTO notebooks(id, owner_id, epoch, created_at) VALUES (?1, ?2, 1, ?3)", params![id.to_string(), owner.to_string(), now])?;
        self.conn.execute("INSERT INTO members(notebook_id, account_id, role, added_at) VALUES (?1, ?2, 'owner', ?3)", params![id.to_string(), owner.to_string(), now])?;
        Ok(true)
    }

    pub fn notebook(&self, id: Uuid) -> Result<Option<NbState>> {
        Ok(self
            .conn
            .query_row("SELECT head_seq, compacted_upto, epoch FROM notebooks WHERE id = ?1 AND deleted_at IS NULL", [id.to_string()], |r| {
                Ok(NbState { head: r.get::<_, i64>(0)? as u64, compacted_upto: r.get::<_, i64>(1)? as u64, epoch: r.get::<_, i64>(2)? as u32 })
            })
            .optional()?)
    }

    pub fn role(&self, notebook: Uuid, account: Uuid) -> Result<Option<Role>> {
        let r: Option<String> = self
            .conn
            .query_row("SELECT role FROM members WHERE notebook_id = ?1 AND account_id = ?2", params![notebook.to_string(), account.to_string()], |r| r.get(0))
            .optional()?;
        Ok(r.as_deref().and_then(Role::parse))
    }

    /// Add or change a member (not the owner). Returns false if `account` is the owner.
    pub fn set_member(&self, notebook: Uuid, account: Uuid, role: Role) -> Result<bool> {
        if self.role(notebook, account)? == Some(Role::Owner) || role == Role::Owner {
            return Ok(false);
        }
        self.conn.execute(
            "INSERT INTO members(notebook_id, account_id, role, added_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(notebook_id, account_id) DO UPDATE SET role = excluded.role",
            params![notebook.to_string(), account.to_string(), role.as_str(), now_ms()],
        )?;
        Ok(true)
    }

    /// Notebooks `account` belongs to, with its role and head seq.
    pub fn notebooks_of(&self, account: Uuid) -> Result<Vec<(Uuid, Role, u64)>> {
        let mut st = self.conn.prepare(
            "SELECT n.id, m.role, n.head_seq FROM members m JOIN notebooks n ON n.id = m.notebook_id
             WHERE m.account_id = ?1 AND n.deleted_at IS NULL ORDER BY n.created_at",
        )?;
        let v = st
            .query_map([account.to_string()], |r| Ok((uuid_of(r.get(0)?)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)? as u64)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v.into_iter().filter_map(|(n, r, h)| Some((n, Role::parse(&r)?, h))).collect())
    }

    pub fn roster(&self, notebook: Uuid) -> Result<Option<Roster>> {
        let Some(nb) = self.notebook(notebook)? else { return Ok(None) };
        let mut st = self.conn.prepare("SELECT account_id, role FROM members WHERE notebook_id = ?1 ORDER BY added_at, account_id")?;
        let rows: Vec<(String, String)> = st.query_map([notebook.to_string()], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut members = Vec::new();
        for (acc, role) in rows {
            let Some(role) = Role::parse(&role) else { continue };
            let mut ds = self.conn.prepare_cached("SELECT id, ed25519 FROM devices WHERE account_id = ?1 AND revoked_at IS NULL ORDER BY created_at")?;
            let devices = ds
                .query_map([&acc], |r| Ok(RosterDevice { id: uuid_of(r.get(0)?)?, public_key: r.get(1)? }))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            members.push(RosterMember { account: acc.parse()?, role, devices });
        }
        Ok(Some(Roster { notebook, epoch: nb.epoch, members }))
    }

    /// Bytes the notebooks owned by `account` take (what the quota counts).
    pub fn used_bytes(&self, account: Uuid) -> Result<u64> {
        let n: i64 = self.conn.query_row("SELECT COALESCE(SUM(bytes), 0) FROM notebooks WHERE owner_id = ?1 AND deleted_at IS NULL", [account.to_string()], |r| r.get(0))?;
        Ok(n as u64)
    }

    pub fn owner_of(&self, notebook: Uuid) -> Result<Option<Uuid>> {
        Ok(self.conn.query_row("SELECT owner_id FROM notebooks WHERE id = ?1", [notebook.to_string()], |r| uuid_of(r.get(0)?)).optional()?)
    }

    // ------------------------------------------------------------ batches

    /// Store a batch: the next seq of the notebook, unless the device's counter did not go up.
    pub fn push(&mut self, notebook: Uuid, device: Uuid, epoch: u32, counter: u64, body: &[u8]) -> Result<PushOutcome> {
        let tx = self.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let (nb, dev) = (notebook.to_string(), device.to_string());
        let dup: Option<(i64, Vec<u8>)> = tx
            .query_row("SELECT seq, body FROM batches WHERE notebook_id = ?1 AND device_id = ?2 AND counter = ?3", params![nb, dev, counter as i64], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        if let Some((seq, b)) = dup {
            if b == body {
                return Ok(PushOutcome::Duplicate { seq: seq as u64 });
            }
        }
        let last: i64 = tx
            .query_row("SELECT last FROM device_counters WHERE notebook_id = ?1 AND device_id = ?2", params![nb, dev], |r| r.get(0))
            .optional()?
            .unwrap_or(0);
        if counter as i64 <= last {
            return Ok(PushOutcome::Replay { last: last as u64 });
        }
        let seq: i64 = tx.query_row("UPDATE notebooks SET head_seq = head_seq + 1, bytes = bytes + ?2 WHERE id = ?1 RETURNING head_seq", params![nb, body.len() as i64], |r| r.get(0))?;
        tx.execute(
            "INSERT INTO batches(notebook_id, seq, device_id, epoch, counter, received_at, body) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![nb, seq, dev, epoch, counter as i64, now_ms(), body],
        )?;
        tx.execute(
            "INSERT INTO device_counters(notebook_id, device_id, last) VALUES (?1, ?2, ?3) ON CONFLICT(notebook_id, device_id) DO UPDATE SET last = excluded.last",
            params![nb, dev, counter as i64],
        )?;
        tx.commit()?;
        Ok(PushOutcome::Stored { seq: seq as u64 })
    }

    pub fn batches_after(&self, notebook: Uuid, after: u64, limit: usize) -> Result<Vec<StoredBatch>> {
        let mut st = self.conn.prepare_cached("SELECT seq, body FROM batches WHERE notebook_id = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3")?;
        let v = st
            .query_map(params![notebook.to_string(), after as i64, limit as i64], |r| Ok(StoredBatch { seq: r.get::<_, i64>(0)? as u64, sealed: r.get(1)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Batches up to `upto`, between `from` (exclusive) and `upto` (inclusive).
    pub fn batches_between(&self, notebook: Uuid, from: u64, upto: u64) -> Result<Vec<StoredBatch>> {
        let mut st = self.conn.prepare_cached("SELECT seq, body FROM batches WHERE notebook_id = ?1 AND seq > ?2 AND seq <= ?3 ORDER BY seq")?;
        let v = st
            .query_map(params![notebook.to_string(), from as i64, upto as i64], |r| Ok(StoredBatch { seq: r.get::<_, i64>(0)? as u64, sealed: r.get(1)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    // ------------------------------------------------------------ snapshots and blobs

    pub fn snapshot(&self, notebook: Uuid, doc_key: &str) -> Result<Option<(u64, String, u64)>> {
        Ok(self
            .conn
            .query_row("SELECT upto_seq, blob_id, bytes FROM snapshots WHERE notebook_id = ?1 AND doc_key = ?2", params![notebook.to_string(), doc_key], |r| {
                Ok((r.get::<_, i64>(0)? as u64, r.get(1)?, r.get::<_, i64>(2)? as u64))
            })
            .optional()?)
    }

    /// Record a snapshot (replacing the previous one of that document). Returns the blob it replaced.
    pub fn put_snapshot(&mut self, notebook: Uuid, doc_key: &str, upto: u64, blob_id: &str, bytes: u64) -> Result<Option<String>> {
        let tx = self.conn.transaction()?;
        let old: Option<(String, i64)> = tx
            .query_row("SELECT blob_id, bytes FROM snapshots WHERE notebook_id = ?1 AND doc_key = ?2", params![notebook.to_string(), doc_key], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        tx.execute(
            "INSERT OR REPLACE INTO snapshots(notebook_id, doc_key, upto_seq, blob_id, bytes, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![notebook.to_string(), doc_key, upto as i64, blob_id, bytes as i64, now_ms()],
        )?;
        let delta = bytes as i64 - old.as_ref().map_or(0, |o| o.1);
        tx.execute("UPDATE notebooks SET bytes = bytes + ?2 WHERE id = ?1", params![notebook.to_string(), delta])?;
        tx.commit()?;
        Ok(old.map(|o| o.0).filter(|b| b != blob_id))
    }

    pub fn has_blob(&self, notebook: Uuid, blob: &str) -> Result<bool> {
        Ok(self.conn.query_row("SELECT 1 FROM blobs WHERE notebook_id = ?1 AND blob_id = ?2", params![notebook.to_string(), blob], |_| Ok(())).optional()?.is_some())
    }

    pub fn put_blob(&mut self, notebook: Uuid, blob: &str, bytes: u64) -> Result<()> {
        let tx = self.conn.transaction()?;
        let n = tx.execute("INSERT OR IGNORE INTO blobs(notebook_id, blob_id, bytes, created_at) VALUES (?1, ?2, ?3, ?4)", params![notebook.to_string(), blob, bytes as i64, now_ms()])?;
        if n > 0 {
            tx.execute("UPDATE notebooks SET bytes = bytes + ?2 WHERE id = ?1", params![notebook.to_string(), bytes as i64])?;
        }
        tx.commit()?;
        Ok(())
    }

    // ------------------------------------------------------------ compaction

    /// Notebooks with a whole-notebook snapshot covering batches not yet compacted.
    pub fn compactable(&self, whole: &str) -> Result<Vec<(Uuid, u64)>> {
        let mut st = self.conn.prepare("SELECT s.notebook_id, s.upto_seq FROM snapshots s JOIN notebooks n ON n.id = s.notebook_id WHERE s.doc_key = ?1 AND s.upto_seq > n.compacted_upto")?;
        let v = st.query_map([whole], |r| Ok((uuid_of(r.get(0)?)?, r.get::<_, i64>(1)? as u64)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Delete the batches up to `upto` received before `cutoff_ms` (seqs and receive times grow
    /// together, so this deletes a prefix). Returns (batches deleted, new compacted mark).
    pub fn compact(&mut self, notebook: Uuid, upto: u64, cutoff_ms: i64) -> Result<(usize, u64)> {
        let tx = self.conn.transaction()?;
        let nb = notebook.to_string();
        let m: Option<i64> = tx.query_row("SELECT MAX(seq) FROM batches WHERE notebook_id = ?1 AND seq <= ?2 AND received_at < ?3", params![nb, upto as i64, cutoff_ms], |r| r.get(0))?;
        let Some(m) = m else {
            return Ok((0, 0));
        };
        let freed: i64 = tx.query_row("SELECT COALESCE(SUM(length(body)), 0) FROM batches WHERE notebook_id = ?1 AND seq <= ?2", params![nb, m], |r| r.get(0))?;
        let n = tx.execute("DELETE FROM batches WHERE notebook_id = ?1 AND seq <= ?2", params![nb, m])?;
        tx.execute("UPDATE notebooks SET compacted_upto = MAX(compacted_upto, ?2), bytes = MAX(0, bytes - ?3) WHERE id = ?1", params![nb, m, freed])?;
        tx.commit()?;
        Ok((n, m as u64))
    }

    /// Notebooks of which `account` is a member (to tell their subscribers a device was added).
    pub fn notebook_ids_of(&self, account: Uuid) -> Result<Vec<Uuid>> {
        Ok(self.notebooks_of(account)?.into_iter().map(|n| n.0).collect())
    }
}
