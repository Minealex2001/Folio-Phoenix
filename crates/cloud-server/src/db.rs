//! The server's SQLite (WAL): docs/PLAN_FOLIO_CLOUD.md 7.3 (plans, backups and pages' versions: `plans.rs`, `copies.rs`, `versions.rs`). Everything
//! here is synchronous; the async side calls it on blocking threads behind one mutex (one writer).
//!
//! Nothing stored here opens anything: batch bodies are sealed, sessions and email codes are kept as
//! hashes, devices as public keys, account and member-key slots are wrapped with keys from passwords
//! or recovery keys the server never sees, notebook-key envelopes are sealed (HPKE) to members' keys,
//! and the OPAQUE records cannot be tested offline without the server's OPRF seed (kept in a file
//! outside the database, `setup_key.rs`).

use std::path::Path;

use anyhow::{Context, Result, bail};
use crate::mail::Lang;
use crate::oauth::db::SCHEMA_9;
use crate::invites::SCHEMA_12;
use crate::teams::SCHEMA_13;
use crate::pages::SCHEMA_14;
use crate::billing::store::SCHEMA_16;
use crate::ink::SCHEMA_18;
use crate::license::SCHEMA_17;
use crate::rotate::SCHEMA_19;
use crate::settings::SCHEMA_15;
use crate::plans::{FREE, SCHEMA_10};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::account::{CredId, IdentityPublic, SlotKind};
use folio_cloud_proto::api::{AccountSpace, DeviceRow, EnvelopeOut, JoinSize, NotebookRow, PasskeyInfo, Slot};
use folio_cloud_proto::wire::{Role, StoredBatch};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

/// 1: C2a. 2: C3a (accounts with keys, codes, OPAQUE, signed rosters, envelopes). A C2 database
/// holds only development accounts without keys: it is refused, not migrated. 3: C3b (passkeys; a new
/// table, so 2 is migrated). 4: C3c (space per account, notebook names, when a notebook last changed).
/// 5: sessions that must prove themselves, and the recovery key's proof. 6: C3d (the admin panel,
/// `admin/db.rs`; suspended and deleted accounts). 7: deletion by the account's owner, the language to write to
/// each account in, and which devices it was told about. 8: attachments nobody uses. 9: the website
/// (`oauth/db.rs`). 10: plans, backups and versions (`plans.rs`). 11: sessions on somebody else's computer.
/// 12: C7 (`invites.rs`: invitations to notebooks, and members that left). 13: teams (`teams.rs`).
/// 14: published pages (`pages.rs`).
const SCHEMA_VERSION: i64 = 19;

/// Added in 11. `brief`: a browser on somebody else's computer ([`Db::make_brief`]).
const SCHEMA_11: &str = "ALTER TABLE devices ADD COLUMN brief INTEGER NOT NULL DEFAULT 0;";

/// Added in 7. `delete_own`: its owner asked for the deletion (`delete_after`) and may take it back; an
/// administrator's is not theirs to undo. `lang`: `es` or `en`, NULL until a client says. `known`: the device has
/// proved itself before, so its return is no news.
const SCHEMA_7: &str = "
ALTER TABLE accounts ADD COLUMN delete_own INTEGER NOT NULL DEFAULT 0;
ALTER TABLE accounts ADD COLUMN lang TEXT;
ALTER TABLE devices ADD COLUMN known INTEGER NOT NULL DEFAULT 0;
UPDATE devices SET known = 1;
";

/// Added in 8. `unused_since`: no device up to date has said since then that the notebook uses the attachment.
const SCHEMA_8: &str = "ALTER TABLE blobs ADD COLUMN unused_since INTEGER;";

/// Added in 6. `suspended_at`: nothing of the account works until an administrator resumes it. `deleted_at`: the
/// account is gone ([`Db::purge_account`]); its row stays without its address, with the public keys the other
/// members of a notebook still check what it wrote with.
const SCHEMA_6: &str = "
ALTER TABLE accounts ADD COLUMN suspended_at INTEGER;
ALTER TABLE accounts ADD COLUMN deleted_at INTEGER;
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE admins (id TEXT PRIMARY KEY, email TEXT NOT NULL UNIQUE, created_at INTEGER NOT NULL);
CREATE TABLE admin_codes (admin_id TEXT PRIMARY KEY, code_hash BLOB NOT NULL, expires_at INTEGER NOT NULL, attempts INTEGER NOT NULL DEFAULT 0);
CREATE TABLE admin_passkeys (
  cred_id TEXT PRIMARY KEY, admin_id TEXT NOT NULL, passkey TEXT NOT NULL, label TEXT NOT NULL,
  created_at INTEGER NOT NULL, last_used INTEGER
);
CREATE TABLE admin_sessions (
  token_hash BLOB PRIMARY KEY, admin_id TEXT NOT NULL, cred_id TEXT NOT NULL,
  last_used INTEGER NOT NULL, confirmed_until INTEGER
);
-- `sent_at` NULL: the mail has not gone out yet.
CREATE TABLE invites (id TEXT PRIMARY KEY, email TEXT NOT NULL UNIQUE, at INTEGER NOT NULL, sent_at INTEGER, accepted_at INTEGER);
CREATE TABLE admin_log (id INTEGER PRIMARY KEY, at INTEGER NOT NULL, who TEXT NOT NULL, kind TEXT NOT NULL, action TEXT NOT NULL, args TEXT NOT NULL);
CREATE TABLE server_errors (kind TEXT PRIMARY KEY, count INTEGER NOT NULL, first INTEGER NOT NULL, last INTEGER NOT NULL, detail TEXT NOT NULL);
CREATE TABLE server_error_accounts (kind TEXT, account_id TEXT, PRIMARY KEY (kind, account_id)) WITHOUT ROWID;
";

/// Added in 5. `sessions.proven`: more than an email code is behind it ([`Db::prove_session`]); the earlier
/// sessions cannot say, so they end. `recovery_proof_hash`: SHA-256 of a value derived from the recovery key
/// (`RecoveryKey::proof`), with its own count of wrong tries. The account key proves nothing any more.
const SCHEMA_5: &str = "
DELETE FROM sessions;
ALTER TABLE sessions ADD COLUMN proven INTEGER NOT NULL DEFAULT 0;
ALTER TABLE accounts DROP COLUMN ak_proof_hash;
ALTER TABLE accounts ADD COLUMN recovery_proof_hash BLOB;
ALTER TABLE accounts ADD COLUMN recovery_failed INTEGER NOT NULL DEFAULT 0;
ALTER TABLE accounts ADD COLUMN recovery_locked_until INTEGER NOT NULL DEFAULT 0;
";

/// Added in 4. `quota_bytes`: this account's own limit (NULL: the server's default). `sealed`: the name
/// an account gives a notebook, sealed with its account key.
const SCHEMA_4: &str = "
ALTER TABLE accounts ADD COLUMN quota_bytes INTEGER;
ALTER TABLE notebooks ADD COLUMN changed_at INTEGER;
UPDATE notebooks SET changed_at = (SELECT MAX(received_at) FROM batches b WHERE b.notebook_id = notebooks.id);
CREATE TABLE notebook_names (
  account_id TEXT, notebook_id TEXT, sealed BLOB NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY (account_id, notebook_id)
);
";

/// Added in 3. `passkey`: webauthn-rs's credential (public key, counter, flags) as JSON.
const SCHEMA_3: &str = "
CREATE TABLE passkeys (
  cred_id TEXT PRIMARY KEY, account_id TEXT NOT NULL, passkey TEXT NOT NULL, label TEXT NOT NULL,
  created_at INTEGER NOT NULL, last_used INTEGER
);
CREATE INDEX passkeys_account ON passkeys(account_id);
";

const SCHEMA: &str = "
CREATE TABLE accounts (
  id TEXT PRIMARY KEY, created_at INTEGER NOT NULL, email TEXT NOT NULL UNIQUE,
  email_verified INTEGER NOT NULL, display_name TEXT,
  plan TEXT NOT NULL DEFAULT 'free', delete_after INTEGER,
  identity_x25519 BLOB, identity_ed25519 BLOB, sealed_identity BLOB,
  device_list BLOB, device_list_version INTEGER NOT NULL DEFAULT 0,
  ak_proof_hash BLOB  -- dropped in 5
);
CREATE TABLE devices (
  id TEXT PRIMARY KEY, account_id TEXT NOT NULL, ed25519 BLOB NOT NULL,
  label TEXT, created_at INTEGER NOT NULL, revoked_at INTEGER, last_seen INTEGER
);
CREATE INDEX devices_account ON devices(account_id);
CREATE TABLE sessions (token_hash BLOB PRIMARY KEY, device_id TEXT NOT NULL, expires_at INTEGER NOT NULL);
CREATE INDEX sessions_device ON sessions(device_id);
CREATE TABLE email_codes (email TEXT PRIMARY KEY, code_hash BLOB NOT NULL, expires_at INTEGER NOT NULL, attempts INTEGER NOT NULL DEFAULT 0);
CREATE TABLE account_slots (account_id TEXT, kind TEXT, wrapped BLOB NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY (account_id, kind));
-- owner: 'acct:<account>' or 'nb:<notebook>:<account>'.
CREATE TABLE opaque_records (owner TEXT PRIMARY KEY, record BLOB NOT NULL, failed INTEGER NOT NULL DEFAULT 0, locked_until INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL);
CREATE TABLE notebooks (
  id TEXT PRIMARY KEY, owner_id TEXT NOT NULL, own_password INTEGER NOT NULL DEFAULT 0,
  epoch INTEGER NOT NULL, bytes INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, deleted_at INTEGER,
  head_seq INTEGER NOT NULL DEFAULT 0,          -- last seq assigned
  compacted_upto INTEGER NOT NULL DEFAULT 0,    -- batches up to here were deleted after a snapshot
  roster BLOB NOT NULL, roster_version INTEGER NOT NULL
);
-- Signed rosters where the owner changed, for devices that missed one.
CREATE TABLE roster_handovers (notebook_id TEXT, version INTEGER, roster BLOB NOT NULL, PRIMARY KEY (notebook_id, version));
-- The current role of each account (from the signed roster), for the server's own checks.
CREATE TABLE members (
  notebook_id TEXT, account_id TEXT, role TEXT NOT NULL, added_at INTEGER NOT NULL, member_pub BLOB,
  PRIMARY KEY (notebook_id, account_id)
);
CREATE INDEX members_account ON members(account_id);
CREATE TABLE member_slots (notebook_id TEXT, account_id TEXT, kind TEXT, wrapped BLOB NOT NULL, PRIMARY KEY (notebook_id, account_id, kind));
CREATE TABLE notebook_key_envelopes (notebook_id TEXT, epoch INTEGER, account_id TEXT, sealed BLOB NOT NULL, PRIMARY KEY (notebook_id, epoch, account_id));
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
/// Of a session on somebody else's computer: it ends when its tab is closed, and if nobody says so, after this long unused.
pub const BRIEF_TTL_MS: i64 = 12 * 3600 * 1000;

/// How exact a device's `last_seen` is.
const SEEN_EVERY_MS: i64 = 5 * 60 * 1000;

pub fn now_ms() -> i64 {
    folio_log::now_ms()
}

pub fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// How an email code check went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeCheck {
    Ok,
    Wrong,
    /// No code, expired, or out of attempts (the code is gone).
    Gone,
}

/// An OPAQUE record's lock state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginGate {
    /// `left`: tries left if this one turns out wrong (`None`: there is no such record).
    Open { left: Option<u32> },
    LockedFor { ms: i64 },
}

/// Wrong passwords in a row before the record locks, and the first lock. Nothing is ever deleted.
pub const LOGIN_TRIES: i64 = 10;
pub const LOCK_MS: i64 = 15 * 60 * 1000;
const MAX_LOCK_MS: i64 = 24 * 3600 * 1000;

/// Who a session belongs to.
#[derive(Clone, Debug)]
pub struct Authed {
    pub account: Uuid,
    pub device: Uuid,
    pub device_key: [u8; 32],
    /// The account has its keys (it is not waiting for its first device's setup).
    pub ready: bool,
    /// The session proved itself: an email code alone does not ([`Db::prove_session`]).
    pub proven: bool,
    /// Suspended, or being deleted by an administrator: it may only log out.
    pub suspended: bool,
    /// When it goes, if its owner is deleting it: it may prove itself and keep the account, nothing else.
    pub leaving: Option<i64>,
    /// The language the server writes to it in.
    pub lang: Option<Lang>,
    pub token_hash: Vec<u8>,
}

/// What [`Db::prove_session`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proved {
    /// The session is gone.
    Gone,
    Known,
    NewDevice,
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
    pub(crate) conn: Connection,
    /// What the owner of a server of their own set; on Folio's, what it always is.
    pub(crate) policy: crate::home::settings::Policy,
    /// A company's own server, and how many may edit in it ([`crate::license`]).
    pub(crate) company: bool,
    pub(crate) most_editors: Option<u32>,
}

/// One more try at a secret with `failed` wrong ones in a row: refused while locked; otherwise it counts as
/// wrong until it is known to be right, and what to store is (failed, locked until).
fn count_try(failed: i64, locked_until: i64) -> (LoginGate, Option<(i64, i64)>) {
    let now = now_ms();
    if locked_until > now {
        return (LoginGate::LockedFor { ms: locked_until - now }, None);
    }
    let failed = failed + 1;
    let lock = if failed >= LOGIN_TRIES { now + (LOCK_MS << (failed - LOGIN_TRIES).min(10)).min(MAX_LOCK_MS) } else { 0 };
    (LoginGate::Open { left: Some((LOGIN_TRIES - failed).max(0) as u32) }, Some((failed, lock)))
}

pub(crate) fn uuid_of(s: String) -> rusqlite::Result<Uuid> {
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
        // What each older schema still needs: all that came after it.
        const STEPS: [&str; 18] = [SCHEMA, SCHEMA_3, SCHEMA_4, SCHEMA_5, SCHEMA_6, SCHEMA_7, SCHEMA_8, SCHEMA_9, SCHEMA_10, SCHEMA_11, SCHEMA_12, SCHEMA_13, SCHEMA_14, SCHEMA_15, SCHEMA_16, SCHEMA_17, SCHEMA_18, SCHEMA_19];
        let steps: Option<&[&str]> = match v {
            0 => Some(&STEPS),
            2..SCHEMA_VERSION => Some(&STEPS[v as usize - 1..]),
            _ => None,
        };
        if let Some(steps) = steps {
            if v > 0 {
                // What there was, in case this build turns out bad.
                let old = path.with_extension(format!("v{v}.db"));
                if !old.exists() {
                    conn.execute("VACUUM INTO ?1", [old.to_string_lossy()]).with_context(|| format!("copying the database before upgrading it, to {}", old.display()))?;
                }
            }
            conn.execute_batch(&format!("BEGIN; {} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;", steps.concat()))?;
        } else if v < SCHEMA_VERSION {
            bail!("the database is of an older development build (schema {v}): it only holds development accounts without keys; delete the data folder and start again");
        } else if v > SCHEMA_VERSION {
            bail!("the database is of a newer server (schema {v}, this build knows {SCHEMA_VERSION})");
        }
        Ok(Db { conn, policy: Default::default(), company: false, most_editors: None })
    }

    /// The connection itself (tests that play a dishonest server edit rows with it).
    #[doc(hidden)]
    pub fn conn(&self) -> &Connection {
        &self.conn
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

    pub fn set_lang(&self, account: Uuid, lang: Lang) -> Result<()> {
        self.conn.execute("UPDATE accounts SET lang = ?2 WHERE id = ?1", params![account.to_string(), lang.code()])?;
        Ok(())
    }

    /// The language to write to `email` in, if it has an account that said one.
    pub fn lang_of(&self, email: &str) -> Result<Option<Lang>> {
        Ok(self.conn.query_row("SELECT lang FROM accounts WHERE email = ?1", [email], |r| r.get::<_, Option<String>>(0)).optional()?.flatten().as_deref().and_then(Lang::parse))
    }

    pub fn account_ready(&self, account: Uuid) -> Result<bool> {
        Ok(self.conn.query_row("SELECT sealed_identity IS NOT NULL FROM accounts WHERE id = ?1", [account.to_string()], |r| r.get(0)).optional()?.unwrap_or(false))
    }

    pub fn account_by_email(&self, email: &str) -> Result<Option<Uuid>> {
        Ok(self.conn.query_row("SELECT id FROM accounts WHERE email = ?1", [email], |r| uuid_of(r.get(0)?)).optional()?)
    }

    /// Register a device of `account` (or find it again with the same key). One that was removed stays so
    /// until its new session proves itself ([`Db::prove_session`]). Returns false if the id belongs to
    /// another account or another key.
    pub fn register_device(&self, account: Uuid, device: Uuid, key: &[u8; 32], label: &str) -> Result<bool> {
        let existing: Option<(String, Vec<u8>)> =
            self.conn.query_row("SELECT account_id, ed25519 FROM devices WHERE id = ?1", [device.to_string()], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        match existing {
            Some((acc, k)) if acc == account.to_string() && k == key => {
                self.conn.execute("UPDATE devices SET label = ?2 WHERE id = ?1", params![device.to_string(), label])?;
                Ok(true)
            }
            Some(_) => Ok(false),
            None => {
                self.conn.execute(
                    "INSERT INTO devices(id, account_id, ed25519, label, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![device.to_string(), account.to_string(), key.to_vec(), label, now_ms()],
                )?;
                Ok(true)
            }
        }
    }

    /// Whether the device `id` is registered for another account (or with another key), so that it cannot be
    /// one of `account` (`None`: an account that does not exist yet).
    pub fn device_taken(&self, account: Option<Uuid>, device: Uuid, key: &[u8; 32]) -> Result<bool> {
        let row: Option<(String, Vec<u8>)> =
            self.conn.query_row("SELECT account_id, ed25519 FROM devices WHERE id = ?1", [device.to_string()], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        Ok(row.is_some_and(|(acc, k)| account.is_none_or(|a| a.to_string() != acc) || k != key))
    }

    pub fn device_label(&self, device: Uuid) -> Result<String> {
        Ok(self.conn.query_row("SELECT label FROM devices WHERE id = ?1", [device.to_string()], |r| r.get::<_, Option<String>>(0)).optional()?.flatten().unwrap_or_default())
    }

    /// A new session, not proven yet.
    pub fn new_session(&self, device: Uuid) -> Result<String> {
        let mut raw = [0u8; 32];
        getrandom::fill(&mut raw).expect("operating system random generator failed");
        let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        self.conn.execute(
            "INSERT INTO sessions(token_hash, device_id, expires_at) VALUES (?1, ?2, ?3)",
            params![token_hash(&token), device.to_string(), now_ms() + SESSION_TTL_MS],
        )?;
        self.conn.execute("UPDATE devices SET last_seen = ?2 WHERE id = ?1", params![device.to_string(), now_ms()])?;
        Ok(token)
    }

    /// More than an email code is behind this session now: the password, the recovery key, a passkey, another
    /// device, or it created the account. A device removed before is back. Returns false if the session is
    /// gone. The first time of a device, or its return after a removal, is news to the account.
    pub fn prove_session(&mut self, token_hash: &[u8]) -> Result<Proved> {
        let tx = self.conn.transaction()?;
        let n = tx.execute("UPDATE sessions SET proven = 1 WHERE token_hash = ?1", [token_hash])?;
        let news = tx.execute("UPDATE devices SET revoked_at = NULL, known = 1 WHERE id = (SELECT device_id FROM sessions WHERE token_hash = ?1) AND (known = 0 OR revoked_at IS NOT NULL)", [token_hash])?;
        tx.commit()?;
        Ok(if n == 0 { Proved::Gone } else if news > 0 { Proved::NewDevice } else { Proved::Known })
    }

    /// The device and account of a live session (renewed), or `None`. Removing a device ends its sessions;
    /// one it opens later can only try to prove itself.
    pub fn session(&self, token: &str) -> Result<Option<Authed>> {
        let h = token_hash(token);
        let row: Option<(String, String, Vec<u8>, i64, bool, Option<i64>, bool, bool, Option<i64>, Option<String>, bool)> = self
            .conn
            .query_row(
                "SELECT d.id, d.account_id, d.ed25519, s.expires_at, a.sealed_identity IS NOT NULL, d.last_seen, s.proven, a.suspended_at IS NOT NULL OR (a.delete_after IS NOT NULL AND a.delete_own = 0), a.delete_after, a.lang, d.brief FROM sessions s JOIN devices d ON d.id = s.device_id
                 JOIN accounts a ON a.id = d.account_id WHERE s.token_hash = ?1 AND (d.revoked_at IS NULL OR s.proven = 0)",
                [&h],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?, r.get(10)?)),
            )
            .optional()?;
        let Some((dev, acc, key, exp, ready, seen, proven, suspended, leaving, lang, brief)) = row else { return Ok(None) };
        let now = now_ms();
        if exp < now {
            return Ok(None);
        }
        // Renew at most once an hour (a write per request is not needed).
        let ttl = if brief { BRIEF_TTL_MS } else { SESSION_TTL_MS };
        if exp - now < ttl - 3600 * 1000 {
            self.conn.execute("UPDATE sessions SET expires_at = ?2 WHERE token_hash = ?1", params![h, now + ttl])?;
        }
        if !suspended && seen.is_none_or(|s| now - s > SEEN_EVERY_MS) {
            self.conn.execute("UPDATE devices SET last_seen = ?2 WHERE id = ?1", params![dev, now])?;
        }
        let Ok(key) = <[u8; 32]>::try_from(key.as_slice()) else { return Ok(None) };
        Ok(Some(Authed { account: acc.parse()?, device: dev.parse()?, device_key: key, ready, proven, suspended, leaving, lang: lang.as_deref().and_then(Lang::parse), token_hash: h }))
    }

    /// The device of `token_hash` is on somebody else's computer: its sessions last [`BRIEF_TTL_MS`] unused, and once
    /// none is left nobody has to remove it.
    pub fn make_brief(&mut self, token_hash: &[u8]) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("UPDATE devices SET brief = 1 WHERE id = (SELECT device_id FROM sessions WHERE token_hash = ?1)", [token_hash])?;
        tx.execute(
            "UPDATE sessions SET expires_at = MIN(expires_at, ?2) WHERE device_id = (SELECT device_id FROM sessions WHERE token_hash = ?1)",
            params![token_hash, now_ms() + BRIEF_TTL_MS],
        )?;
        Ok(tx.commit()?)
    }

    pub fn delete_session(&self, token_hash: &[u8]) -> Result<()> {
        self.conn.execute("DELETE FROM sessions WHERE token_hash = ?1", [token_hash])?;
        Ok(())
    }

    /// Revoke a device of `account` and end its sessions (again, for one already revoked). Returns the
    /// highest counter stored from it, or `None` if it is not the account's.
    pub fn revoke_device(&mut self, account: Uuid, device: Uuid) -> Result<Option<u64>> {
        let tx = self.conn.transaction()?;
        let dev = device.to_string();
        let n = tx.execute("UPDATE devices SET revoked_at = COALESCE(revoked_at, ?3) WHERE id = ?1 AND account_id = ?2", params![dev, account.to_string(), now_ms()])?;
        if n == 0 {
            return Ok(None);
        }
        tx.execute("DELETE FROM sessions WHERE device_id = ?1", [&dev])?;
        tx.execute("DELETE FROM key_boxes WHERE device_id = ?1", [&dev])?;
        let last: i64 = tx.query_row("SELECT COALESCE(MAX(last), 0) FROM device_counters WHERE device_id = ?1", [&dev], |r| r.get(0))?;
        tx.commit()?;
        Ok(Some(last as u64))
    }

    pub fn device_revoked(&self, device: Uuid) -> Result<bool> {
        Ok(self.conn.query_row("SELECT revoked_at IS NOT NULL FROM devices WHERE id = ?1", [device.to_string()], |r| r.get(0)).optional()?.unwrap_or(true))
    }

    pub fn devices_of(&self, account: Uuid) -> Result<Vec<DeviceRow>> {
        let mut st = self.conn.prepare(
            "SELECT id, COALESCE(label, ''), created_at, last_seen, revoked_at IS NOT NULL,
               brief = 1 AND NOT EXISTS(SELECT 1 FROM sessions s WHERE s.device_id = devices.id AND s.expires_at > ?2)
             FROM devices WHERE account_id = ?1 ORDER BY created_at, id",
        )?;
        let v = st
            .query_map(params![account.to_string(), now_ms()], |r| Ok(DeviceRow { id: uuid_of(r.get(0)?)?, label: r.get(1)?, added_ms: r.get(2)?, last_seen_ms: r.get(3)?, revoked: r.get(4)?, left: r.get(5)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    // ------------------------------------------------------------ space

    /// The free plan's space, or `default` (the server's options) while it says none.
    pub fn default_limit(&self, default: u64) -> Result<u64> {
        Ok(self.plan(FREE)?.and_then(|p| p.space).unwrap_or(default))
    }

    /// The account's limit: its own, or its plan's. Of the owner of a notebook that is a team, the team's.
    pub fn quota_of(&self, account: Uuid, default: u64) -> Result<u64> {
        if let Some(t) = self.team_of(account)? {
            return Ok(self.team_space(t, default)?.quota_bytes);
        }
        let own: Option<i64> = self.conn.query_row("SELECT quota_bytes FROM accounts WHERE id = ?1", [account.to_string()], |r| r.get(0)).optional()?.flatten();
        let own = match own {
            Some(q) => q.max(0) as u64,
            None => self.plan_of(account)?.1.space.map_or_else(|| self.default_limit(default), Ok)?,
        };
        // Everybody together: what is left of the server's is also this account's limit.
        let Some(all) = self.policy.space_max else { return Ok(own) };
        Ok(own.min(self.used_bytes(account)?.saturating_add(all.saturating_sub(self.all_used()?))))
    }

    /// Give an account its own limit (`None`: back to its plan's).
    pub fn set_quota(&self, account: Uuid, quota: Option<u64>) -> Result<bool> {
        let q = quota.map(|q| q.min(i64::MAX as u64) as i64);
        Ok(self.conn.execute("UPDATE accounts SET quota_bytes = ?2 WHERE id = ?1", params![account.to_string(), q])? > 0)
    }

    pub fn space(&self, account: Uuid, default_quota: u64) -> Result<Option<AccountSpace>> {
        let Some(email) = self.email_of(account)? else { return Ok(None) };
        let (plan_id, plan) = self.plan_of(account)?;
        let recovery_ms =
            self.conn.query_row("SELECT updated_at FROM account_slots WHERE account_id = ?1 AND kind = ?2", params![account.to_string(), SlotKind::Recovery.text()], |r| r.get(0)).optional()?;
        Ok(Some(AccountSpace { email, name: Some(self.name_of(account)?.unwrap_or_default()), used_bytes: self.used_bytes(account)?, quota_bytes: self.quota_of(account, default_quota)?, recovery_ms, plan: Some(plan.info(&plan_id)), plans_at: None, paid: self.paid_plan(account)? }))
    }

    // ------------------------------------------------------------ email codes

    /// Store a new code for `email` (replacing any earlier one).
    pub fn put_code(&self, email: &str, code_hash: &[u8], ttl_ms: i64) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO email_codes(email, code_hash, expires_at, attempts) VALUES (?1, ?2, ?3, 0)",
            params![email, code_hash, now_ms() + ttl_ms],
        )?;
        Ok(())
    }

    /// Check a code (its hash) for `email`: a right code is used up; a wrong one spends an attempt.
    pub fn check_code(&self, email: &str, code_hash: &[u8], max_attempts: i64) -> Result<CodeCheck> {
        let row: Option<(Vec<u8>, i64, i64)> =
            self.conn.query_row("SELECT code_hash, expires_at, attempts FROM email_codes WHERE email = ?1", [email], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
        let Some((stored, exp, attempts)) = row else { return Ok(CodeCheck::Gone) };
        if exp < now_ms() || attempts >= max_attempts {
            self.conn.execute("DELETE FROM email_codes WHERE email = ?1", [email])?;
            return Ok(CodeCheck::Gone);
        }
        if folio_cloud_proto::crypto::ct_eq(&stored, code_hash) {
            self.conn.execute("DELETE FROM email_codes WHERE email = ?1", [email])?;
            return Ok(CodeCheck::Ok);
        }
        if attempts + 1 >= max_attempts {
            self.conn.execute("DELETE FROM email_codes WHERE email = ?1", [email])?;
        } else {
            self.conn.execute("UPDATE email_codes SET attempts = attempts + 1 WHERE email = ?1", [email])?;
        }
        Ok(CodeCheck::Wrong)
    }

    pub fn purge_codes(&self) -> Result<usize> {
        Ok(self.conn.execute("DELETE FROM email_codes WHERE expires_at < ?1", [now_ms()])?)
    }

    // ------------------------------------------------------------ OPAQUE records and slots

    pub fn opaque_record(&self, owner: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.conn.query_row("SELECT record FROM opaque_records WHERE owner = ?1", [owner], |r| r.get(0)).optional()?)
    }

    pub fn put_opaque_record(&self, owner: &str, record: &[u8]) -> Result<()> {
        self.conn.execute(
            "INSERT INTO opaque_records(owner, record, failed, locked_until, updated_at) VALUES (?1, ?2, 0, 0, ?3)
             ON CONFLICT(owner) DO UPDATE SET record = excluded.record, failed = 0, locked_until = 0, updated_at = excluded.updated_at",
            params![owner, record, now_ms()],
        )?;
        Ok(())
    }

    /// Replace a password together with the slot it opens (both or none).
    pub fn replace_opaque_record(&mut self, owner: &str, record: &[u8], account: Uuid, notebook: Option<Uuid>, slot: &Slot) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO opaque_records(owner, record, failed, locked_until, updated_at) VALUES (?1, ?2, 0, 0, ?3)
             ON CONFLICT(owner) DO UPDATE SET record = excluded.record, failed = 0, locked_until = 0, updated_at = excluded.updated_at",
            params![owner, record, now_ms()],
        )?;
        match notebook {
            None => tx.execute(
                "INSERT OR REPLACE INTO account_slots(account_id, kind, wrapped, updated_at) VALUES (?1, ?2, ?3, ?4)",
                params![account.to_string(), slot.kind.text(), slot.wrapped, now_ms()],
            )?,
            Some(nb) => tx.execute(
                "INSERT OR REPLACE INTO member_slots(notebook_id, account_id, kind, wrapped) VALUES (?1, ?2, ?3, ?4)",
                params![nb.to_string(), account.to_string(), slot.kind.text(), slot.wrapped],
            )?,
        };
        tx.commit()?;
        Ok(())
    }

    /// A login attempt starts: locked records refuse; otherwise the attempt counts as failed until
    /// it finishes well ([`Db::login_succeeded`]). The [`LOGIN_TRIES`]th wrong one locks the record for
    /// [`LOCK_MS`], doubling with each further failure (at most a day).
    pub fn login_attempt(&self, owner: &str) -> Result<LoginGate> {
        let row: Option<(i64, i64)> = self.conn.query_row("SELECT failed, locked_until FROM opaque_records WHERE owner = ?1", [owner], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let Some((failed, locked)) = row else { return Ok(LoginGate::Open { left: None }) };
        let (gate, next) = count_try(failed, locked);
        if let Some((failed, lock)) = next {
            self.conn.execute("UPDATE opaque_records SET failed = ?2, locked_until = ?3 WHERE owner = ?1", params![owner, failed, lock])?;
        }
        Ok(gate)
    }

    pub fn login_succeeded(&self, owner: &str) -> Result<()> {
        self.conn.execute("UPDATE opaque_records SET failed = 0, locked_until = 0 WHERE owner = ?1", [owner])?;
        Ok(())
    }

    /// Check a proof of the recovery key (its hash), counted like the passwords. `Ok(false)`: wrong, or
    /// the account has no recovery key.
    pub fn check_recovery(&self, account: Uuid, proof_hash: &[u8]) -> Result<Result<bool, i64>> {
        let id = account.to_string();
        let row: Option<(Option<Vec<u8>>, i64, i64)> =
            self.conn.query_row("SELECT recovery_proof_hash, recovery_failed, recovery_locked_until FROM accounts WHERE id = ?1", [&id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
        let Some((stored, failed, locked)) = row else { return Ok(Ok(false)) };
        let (failed, lock) = match count_try(failed, locked) {
            (LoginGate::LockedFor { ms }, _) => return Ok(Err(ms)),
            (_, next) => next.unwrap_or_default(),
        };
        let right = stored.is_some_and(|s| folio_cloud_proto::crypto::ct_eq(&s, proof_hash));
        let (failed, lock) = if right { (0, 0) } else { (failed, lock) };
        self.conn.execute("UPDATE accounts SET recovery_failed = ?2, recovery_locked_until = ?3 WHERE id = ?1", params![id, failed, lock])?;
        Ok(Ok(right))
    }

    /// Put these slots and, with a recovery slot, the hash of its key's proof (all or none).
    /// Whether they bring another recovery key (the same one may come again, to be renewed later).
    pub fn put_account_slots(&mut self, account: Uuid, slots: &[Slot], recovery_proof_hash: Option<&[u8]>) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let id = account.to_string();
        let had: Option<Vec<u8>> = tx.query_row("SELECT recovery_proof_hash FROM accounts WHERE id = ?1", [&id], |r| r.get(0)).optional()?.flatten();
        let new = recovery_proof_hash.is_some_and(|h| had.as_deref() != Some(h));
        let made: Option<i64> = tx.query_row("SELECT updated_at FROM account_slots WHERE account_id = ?1 AND kind = 'recovery'", [&id], |r| r.get(0)).optional()?;
        Self::account_slots_in(&tx, account, slots, recovery_proof_hash)?;
        if let (false, Some(at)) = (new, made) {
            tx.execute("UPDATE account_slots SET updated_at = ?2 WHERE account_id = ?1 AND kind = 'recovery'", params![id, at])?;
        }
        tx.commit()?;
        Ok(new)
    }

    fn account_slots_in(tx: &rusqlite::Transaction, account: Uuid, slots: &[Slot], recovery_proof_hash: Option<&[u8]>) -> Result<()> {
        for s in slots {
            tx.execute(
                "INSERT OR REPLACE INTO account_slots(account_id, kind, wrapped, updated_at) VALUES (?1, ?2, ?3, ?4)",
                params![account.to_string(), s.kind.text(), s.wrapped, now_ms()],
            )?;
        }
        if let Some(h) = recovery_proof_hash {
            tx.execute("UPDATE accounts SET recovery_proof_hash = ?2, recovery_failed = 0, recovery_locked_until = 0 WHERE id = ?1", params![account.to_string(), h])?;
        }
        Ok(())
    }

    fn slots(&self, sql: &str, p: impl rusqlite::Params) -> Result<Vec<Slot>> {
        let mut st = self.conn.prepare(sql)?;
        let v: Vec<(String, Vec<u8>)> = st.query_map(p, |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v.into_iter().filter_map(|(k, w)| Some(Slot { kind: SlotKind::parse(&k)?, wrapped: w })).collect())
    }

    pub fn account_slots(&self, account: Uuid) -> Result<Vec<Slot>> {
        self.slots("SELECT kind, wrapped FROM account_slots WHERE account_id = ?1 ORDER BY kind", [account.to_string()])
    }

    // ------------------------------------------------------------ passkeys

    /// How the person wants to be called.
    pub fn name_of(&self, account: Uuid) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT display_name FROM accounts WHERE id = ?1", [account.to_string()], |r| r.get(0)).optional()?.flatten())
    }

    pub fn set_name(&self, account: Uuid, name: &str) -> Result<()> {
        self.conn.execute("UPDATE accounts SET display_name = ?2 WHERE id = ?1", params![account.to_string(), (!name.is_empty()).then_some(name)])?;
        Ok(())
    }

    pub fn email_of(&self, account: Uuid) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT email FROM accounts WHERE id = ?1", [account.to_string()], |r| r.get(0)).optional()?)
    }

    /// Store a new passkey. Returns false if the credential is registered already or the account has
    /// `max` of them.
    pub fn add_passkey(&self, account: Uuid, cred: &CredId, passkey: &str, label: &str, max: usize) -> Result<bool> {
        let n = self.conn.execute(
            "INSERT OR IGNORE INTO passkeys(cred_id, account_id, passkey, label, created_at)
             SELECT ?1, ?2, ?3, ?4, ?5 WHERE (SELECT COUNT(*) FROM passkeys WHERE account_id = ?2) < ?6",
            params![cred.as_str(), account.to_string(), passkey, label, now_ms(), max as i64],
        )?;
        Ok(n > 0)
    }

    /// The account of a passkey and its stored credential.
    pub fn passkey(&self, cred: &CredId) -> Result<Option<(Uuid, String)>> {
        Ok(self.conn.query_row("SELECT account_id, passkey FROM passkeys WHERE cred_id = ?1", [cred.as_str()], |r| Ok((uuid_of(r.get(0)?)?, r.get(1)?))).optional()?)
    }

    /// The passkey signed someone in: its new state (counter, flags) and when.
    pub fn passkey_used(&self, cred: &CredId, passkey: &str) -> Result<()> {
        self.conn.execute("UPDATE passkeys SET passkey = ?2, last_used = ?3 WHERE cred_id = ?1", params![cred.as_str(), passkey, now_ms()])?;
        Ok(())
    }

    pub fn passkeys_of(&self, account: Uuid) -> Result<Vec<PasskeyInfo>> {
        let mut st = self.conn.prepare(
            "SELECT p.cred_id, p.label, p.created_at, p.last_used, s.kind IS NOT NULL FROM passkeys p
             LEFT JOIN account_slots s ON s.account_id = p.account_id AND s.kind = 'prf:' || p.cred_id
             WHERE p.account_id = ?1 ORDER BY p.created_at, p.cred_id",
        )?;
        let v: Vec<(String, String, i64, Option<i64>, bool)> =
            st.query_map([account.to_string()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v.into_iter()
            .filter_map(|(c, label, created_ms, last_used_ms, opens_keys)| Some(PasskeyInfo { credential: CredId::parse(&c)?, label, created_ms, last_used_ms, opens_keys }))
            .collect())
    }

    /// Remove a passkey of `account` and its slot. Returns false if it is not the account's.
    pub fn delete_passkey(&mut self, account: Uuid, cred: &CredId) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let n = tx.execute("DELETE FROM passkeys WHERE cred_id = ?1 AND account_id = ?2", params![cred.as_str(), account.to_string()])?;
        if n > 0 {
            tx.execute("DELETE FROM account_slots WHERE account_id = ?1 AND kind = ?2", params![account.to_string(), SlotKind::Prf(cred.clone()).text()])?;
        }
        tx.commit()?;
        Ok(n > 0)
    }

    pub fn put_member_slots(&self, notebook: Uuid, account: Uuid, slots: &[Slot]) -> Result<()> {
        for s in slots {
            self.conn.execute(
                "INSERT OR REPLACE INTO member_slots(notebook_id, account_id, kind, wrapped) VALUES (?1, ?2, ?3, ?4)",
                params![notebook.to_string(), account.to_string(), s.kind.text(), s.wrapped],
            )?;
        }
        Ok(())
    }

    pub fn member_slots(&self, notebook: Uuid, account: Uuid) -> Result<Vec<Slot>> {
        self.slots("SELECT kind, wrapped FROM member_slots WHERE notebook_id = ?1 AND account_id = ?2 ORDER BY kind", params![notebook.to_string(), account.to_string()])
    }

    // ------------------------------------------------------------ account keys

    /// Put the first device's account keys and slots, and prove its session (all or none). Returns false if
    /// the account has them already.
    #[allow(clippy::too_many_arguments)]
    pub fn setup_account(&mut self, account: Uuid, identity: &IdentityPublic, sealed_identity: &[u8], device_list: &[u8], version: u64, slots: &[Slot], recovery_proof_hash: Option<&[u8]>, token_hash: &[u8]) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let n = tx.execute(
            "UPDATE accounts SET identity_x25519 = ?2, identity_ed25519 = ?3, sealed_identity = ?4, device_list = ?5, device_list_version = ?6, email_verified = 1
             WHERE id = ?1 AND sealed_identity IS NULL",
            params![account.to_string(), identity.x25519.to_vec(), identity.ed25519.to_vec(), sealed_identity, device_list, version as i64],
        )?;
        if n == 0 {
            return Ok(false);
        }
        Self::account_slots_in(&tx, account, slots, recovery_proof_hash)?;
        tx.execute("UPDATE sessions SET proven = 1 WHERE token_hash = ?1", [token_hash])?;
        tx.execute("UPDATE devices SET known = 1 WHERE id = (SELECT device_id FROM sessions WHERE token_hash = ?1)", [token_hash])?;
        tx.commit()?;
        Ok(true)
    }

    /// (identity, sealed identity, signed device list) of a ready account.
    pub fn account_keys(&self, account: Uuid) -> Result<Option<(IdentityPublic, Vec<u8>, Vec<u8>)>> {
        let row: Option<(Option<Vec<u8>>, Option<Vec<u8>>, Option<Vec<u8>>, Option<Vec<u8>>)> = self
            .conn
            .query_row("SELECT identity_x25519, identity_ed25519, sealed_identity, device_list FROM accounts WHERE id = ?1", [account.to_string()], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .optional()?;
        let Some((Some(x), Some(e), Some(s), Some(d))) = row else { return Ok(None) };
        let (Ok(x25519), Ok(ed25519)) = (x.as_slice().try_into(), e.as_slice().try_into()) else { return Ok(None) };
        Ok(Some((IdentityPublic { x25519, ed25519 }, s, d)))
    }

    /// Of an account, or of a team that owns notebooks.
    pub fn identity_of(&self, account: Uuid) -> Result<Option<IdentityPublic>> {
        match self.account_keys(account)? {
            Some(k) => Ok(Some(k.0)),
            None => self.team_identity(account),
        }
    }

    pub fn device_list_version(&self, account: Uuid) -> Result<u64> {
        Ok(self.conn.query_row("SELECT device_list_version FROM accounts WHERE id = ?1", [account.to_string()], |r| r.get::<_, i64>(0))? as u64)
    }

    pub fn put_device_list(&self, account: Uuid, signed: &[u8], version: u64) -> Result<()> {
        self.conn.execute("UPDATE accounts SET device_list = ?2, device_list_version = ?3 WHERE id = ?1", params![account.to_string(), signed, version as i64])?;
        Ok(())
    }

    /// Signed device lists of these accounts (those that have one).
    pub fn device_lists(&self, accounts: &[Uuid]) -> Result<Vec<(Uuid, Vec<u8>)>> {
        let mut out = Vec::new();
        for a in accounts {
            if let Some(d) = self.conn.query_row("SELECT device_list FROM accounts WHERE id = ?1 AND device_list IS NOT NULL", [a.to_string()], |r| r.get::<_, Vec<u8>>(0)).optional()? {
                out.push((*a, d));
            }
        }
        Ok(out)
    }

    // ------------------------------------------------------------ notebooks and members

    /// Create a notebook from its first signed roster (already checked by the caller), with the
    /// owner's envelopes and member-key slots. Returns false if the id is taken.
    pub fn create_notebook(&mut self, id: Uuid, roster: &folio_cloud_proto::roster::Roster, signed: &[u8], envelopes: &[(Uuid, u32, Vec<u8>)], slots: &[Slot]) -> Result<bool> {
        let most = self.most_editors;
        let tx = self.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let taken: bool = tx.query_row("SELECT 1 FROM notebooks WHERE id = ?1", [id.to_string()], |_| Ok(())).optional()?.is_some();
        if taken {
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO notebooks(id, owner_id, own_password, epoch, created_at, roster, roster_version) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id.to_string(), roster.owner.to_string(), roster.own_password, roster.epoch(), now_ms(), signed, roster.version as i64],
        )?;
        crate::license::within(&tx, most, || Self::sync_members(&tx, id, roster))?;
        Self::put_envelopes(&tx, id, envelopes)?;
        for s in slots {
            tx.execute(
                "INSERT OR REPLACE INTO member_slots(notebook_id, account_id, kind, wrapped) VALUES (?1, ?2, ?3, ?4)",
                params![id.to_string(), roster.owner.to_string(), s.kind.text(), s.wrapped],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    fn sync_members(tx: &rusqlite::Transaction, id: Uuid, roster: &folio_cloud_proto::roster::Roster) -> Result<()> {
        tx.execute("DELETE FROM members WHERE notebook_id = ?1", [id.to_string()])?;
        Self::settle_shares(tx, id, roster)?;
        for m in roster.current_members() {
            let Some(role) = m.role_now(roster) else { continue };
            // Who left stays out, whatever a roster from before says.
            if tx.query_row("SELECT EXISTS(SELECT 1 FROM departures WHERE notebook_id = ?1 AND account_id = ?2)", params![id.to_string(), m.account.to_string()], |r| r.get(0))? {
                continue;
            }
            tx.execute(
                "INSERT INTO members(notebook_id, account_id, role, added_at, member_pub) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id.to_string(), m.account.to_string(), role.as_str(), now_ms(), m.member_key.map(|k| k.to_vec())],
            )?;
        }
        crate::teams::after_roster(tx, id, roster)
    }

    fn put_envelopes(tx: &rusqlite::Transaction, id: Uuid, envelopes: &[(Uuid, u32, Vec<u8>)]) -> Result<()> {
        for (acc, epoch, sealed) in envelopes {
            tx.execute(
                "INSERT OR REPLACE INTO notebook_key_envelopes(notebook_id, epoch, account_id, sealed) VALUES (?1, ?2, ?3, ?4)",
                params![id.to_string(), epoch, acc.to_string(), sealed],
            )?;
        }
        Ok(())
    }

    /// The signed roster, its version and the handovers.
    pub fn roster(&self, id: Uuid) -> Result<Option<(Vec<u8>, u64, Vec<Vec<u8>>)>> {
        let row: Option<(Vec<u8>, i64)> =
            self.conn.query_row("SELECT roster, roster_version FROM notebooks WHERE id = ?1 AND deleted_at IS NULL", [id.to_string()], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let Some((roster, version)) = row else { return Ok(None) };
        let mut st = self.conn.prepare("SELECT roster FROM roster_handovers WHERE notebook_id = ?1 ORDER BY version")?;
        let handovers = st.query_map([id.to_string()], |r| r.get(0))?.collect::<rusqlite::Result<Vec<Vec<u8>>>>()?;
        Ok(Some((roster, version as u64, handovers)))
    }

    /// Replace the roster with a newer version (checked by the caller). When it starts a new epoch,
    /// `from_seq` must still be the next seq (no batch arrived meanwhile): otherwise nothing changes
    /// and `Ok(false)` says to try again.
    pub fn put_roster(&mut self, id: Uuid, roster: &folio_cloud_proto::roster::Roster, signed: &[u8], handover: bool, envelopes: &[(Uuid, u32, Vec<u8>)]) -> Result<bool> {
        let most = self.most_editors;
        let tx = self.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let (version, epoch, head): (i64, i64, i64) =
            tx.query_row("SELECT roster_version, epoch, head_seq FROM notebooks WHERE id = ?1", [id.to_string()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        if roster.version as i64 != version + 1 {
            return Ok(false);
        }
        let new_epoch = roster.epoch() as i64;
        if new_epoch != epoch {
            let from = roster.epochs.last().map_or(0, |e| e.from_seq) as i64;
            if new_epoch != epoch + 1 || from != head + 1 {
                return Ok(false);
            }
        }
        tx.execute(
            "UPDATE notebooks SET roster = ?2, roster_version = ?3, epoch = ?4, owner_id = ?5 WHERE id = ?1",
            params![id.to_string(), signed, roster.version as i64, new_epoch, roster.owner.to_string()],
        )?;
        if handover {
            tx.execute("INSERT OR REPLACE INTO roster_handovers(notebook_id, version, roster) VALUES (?1, ?2, ?3)", params![id.to_string(), roster.version as i64, signed])?;
        }
        crate::license::within(&tx, most, || Self::sync_members(&tx, id, roster))?;
        Self::put_envelopes(&tx, id, envelopes)?;
        // Whom the roster still lists and is out all the same.
        tx.execute("DELETE FROM notebook_key_envelopes WHERE notebook_id = ?1 AND account_id IN (SELECT account_id FROM departures WHERE notebook_id = ?1)", [id.to_string()])?;
        tx.commit()?;
        Ok(true)
    }

    /// [`Db::put_roster`] when the notebook gets a password of its own or loses it: the envelopes and the slots
    /// are these and no others. `password`: whose record goes with the password.
    pub fn rekey(&mut self, id: Uuid, roster: &folio_cloud_proto::roster::Roster, signed: &[u8], envelopes: &[(Uuid, u32, Vec<u8>)], slots: &[Slot], password: &str) -> Result<bool> {
        let most = self.most_editors;
        let tx = self.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let nb = id.to_string();
        let from = roster.epochs.last().map_or(0, |e| e.from_seq) as i64;
        let n = tx.execute(
            "UPDATE notebooks SET roster = ?2, roster_version = ?3, epoch = ?4, own_password = ?5 WHERE id = ?1 AND roster_version = ?3 - 1 AND epoch = ?4 - 1 AND head_seq = ?6 - 1",
            params![nb, signed, roster.version as i64, roster.epoch(), roster.own_password, from],
        )?;
        if n == 0 {
            return Ok(false);
        }
        crate::license::within(&tx, most, || Self::sync_members(&tx, id, roster))?;
        tx.execute("DELETE FROM notebook_key_envelopes WHERE notebook_id = ?1", [&nb])?;
        Self::put_envelopes(&tx, id, envelopes)?;
        tx.execute("DELETE FROM member_slots WHERE notebook_id = ?1", [&nb])?;
        for s in slots {
            tx.execute("INSERT INTO member_slots(notebook_id, account_id, kind, wrapped) VALUES (?1, ?2, ?3, ?4)", params![nb, roster.owner.to_string(), s.kind.text(), s.wrapped])?;
        }
        if !roster.own_password {
            tx.execute("DELETE FROM opaque_records WHERE owner = ?1", [password])?;
        }
        tx.commit()?;
        Ok(true)
    }

    pub fn members_of(&self, id: Uuid) -> Result<Vec<Uuid>> {
        let mut st = self.conn.prepare("SELECT account_id FROM members WHERE notebook_id = ?1")?;
        let v = st.query_map([id.to_string()], |r| uuid_of(r.get(0)?))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn member_count(&self, id: Uuid) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM members WHERE notebook_id = ?1", [id.to_string()], |r| r.get(0))?)
    }

    pub fn envelopes_for(&self, id: Uuid, account: Uuid) -> Result<Vec<EnvelopeOut>> {
        let mut st = self.conn.prepare("SELECT epoch, sealed FROM notebook_key_envelopes WHERE notebook_id = ?1 AND account_id = ?2 ORDER BY epoch")?;
        let v = st
            .query_map(params![id.to_string(), account.to_string()], |r| Ok(EnvelopeOut { epoch: r.get::<_, i64>(0)? as u32, sealed: r.get(1)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn own_password(&self, id: Uuid) -> Result<bool> {
        Ok(self.conn.query_row("SELECT own_password FROM notebooks WHERE id = ?1", [id.to_string()], |r| r.get(0))?)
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

    /// The public half of `account`'s member key in an own-password notebook.
    pub fn member_pub(&self, notebook: Uuid, account: Uuid) -> Result<Option<[u8; 32]>> {
        let k: Option<Vec<u8>> = self
            .conn
            .query_row("SELECT member_pub FROM members WHERE notebook_id = ?1 AND account_id = ?2", params![notebook.to_string(), account.to_string()], |r| r.get(0))
            .optional()?
            .flatten();
        Ok(k.and_then(|k| k.try_into().ok()))
    }

    /// Notebooks `account` belongs to.
    pub fn notebooks_of(&self, account: Uuid) -> Result<Vec<NotebookRow>> {
        let mut st = self.conn.prepare(
            "SELECT n.id, m.role, n.own_password, n.bytes, COALESCE(n.changed_at, n.created_at), n.head_seq, x.sealed, (SELECT i.team_id FROM team_identities i WHERE i.id = n.owner_id)
             FROM members m JOIN notebooks n ON n.id = m.notebook_id
             LEFT JOIN notebook_names x ON x.notebook_id = n.id AND x.account_id = m.account_id
             WHERE m.account_id = ?1 AND n.deleted_at IS NULL ORDER BY n.created_at, n.id",
        )?;
        let v = st
            .query_map([account.to_string()], |r| {
                Ok((r.get::<_, String>(1)?, NotebookRow {
                    id: uuid_of(r.get(0)?)?,
                    role: Role::Reader,
                    own_password: r.get(2)?,
                    bytes: r.get::<_, i64>(3)?.max(0) as u64,
                    changed_ms: r.get(4)?,
                    head: r.get::<_, i64>(5)? as u64,
                    name: r.get(6)?,
                    team: r.get::<_, Option<String>>(7)?.map(uuid_of).transpose()?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v.into_iter().filter_map(|(role, n)| Some(NotebookRow { role: Role::parse(&role)?, ..n })).collect())
    }

    /// The account's own (sealed) name for a notebook.
    pub fn put_name(&self, account: Uuid, notebook: Uuid, sealed: &[u8]) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO notebook_names(account_id, notebook_id, sealed, updated_at) VALUES (?1, ?2, ?3, ?4)",
            params![account.to_string(), notebook.to_string(), sealed, now_ms()],
        )?;
        Ok(())
    }

    pub fn join_size(&self, notebook: Uuid) -> Result<JoinSize> {
        let (upto, _, snapshot_bytes) = self.snapshot(notebook, folio_cloud_proto::wire::WHOLE_NOTEBOOK)?.unwrap_or_default();
        let batch_bytes: i64 =
            self.conn.query_row("SELECT COALESCE(SUM(length(body)), 0) FROM batches WHERE notebook_id = ?1 AND seq > ?2", params![notebook.to_string(), upto as i64], |r| r.get(0))?;
        Ok(JoinSize { snapshot_bytes, batch_bytes: batch_bytes as u64 })
    }

    /// Delete everything stored for a notebook. Its row stays, empty, so its id is never used again. The
    /// files are the caller's ([`Db::deleted_notebooks`]).
    pub fn delete_notebook(&mut self, id: Uuid) -> Result<()> {
        let tx = self.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let nb = id.to_string();
        for t in ["batches", "device_counters", "snapshots", "blobs", "members", "member_slots", "notebook_key_envelopes", "roster_handovers", "notebook_names", "versions", "shares", "departures", "team_asks", "page_editors"] {
            tx.execute(&format!("DELETE FROM {t} WHERE notebook_id = ?1"), [&nb])?;
        }
        tx.execute("DELETE FROM opaque_records WHERE owner LIKE 'nb:' || ?1 || ':%'", [&nb])?;
        // The activity of a team still says the name of what it had.
        tx.execute("DELETE FROM team_names WHERE notebook_id = ?1 AND NOT EXISTS(SELECT 1 FROM team_log l WHERE l.notebook_id = ?1)", [&nb])?;
        tx.execute("UPDATE notebooks SET deleted_at = ?2, bytes = 0, roster = x'' WHERE id = ?1", params![nb, now_ms()])?;
        tx.commit()?;
        Ok(())
    }

    pub fn deleted_notebooks(&self) -> Result<Vec<Uuid>> {
        let mut st = self.conn.prepare("SELECT id FROM notebooks WHERE deleted_at IS NOT NULL")?;
        let v = st.query_map([], |r| uuid_of(r.get(0)?))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Bytes the notebooks owned by `account`, its backups and the pages it published take (what the quota counts).
    pub fn used_bytes(&self, account: Uuid) -> Result<u64> {
        if let Some(t) = self.team_of(account)? {
            return self.team_used(t);
        }
        let pages = self.published_bytes(account)?;
        let n: i64 = self.conn.query_row("SELECT (SELECT COALESCE(SUM(bytes), 0) FROM notebooks WHERE owner_id = ?1 AND deleted_at IS NULL) + (SELECT COALESCE(SUM(bytes), 0) FROM backups WHERE account_id = ?1)", [account.to_string()], |r| r.get(0))?;
        Ok(n as u64 + pages)
    }

    pub fn notebook_bytes(&self, notebook: Uuid) -> Result<u64> {
        let n: i64 = self.conn.query_row("SELECT bytes FROM notebooks WHERE id = ?1", [notebook.to_string()], |r| r.get(0))?;
        Ok(n.max(0) as u64)
    }

    /// Whether `account` is in use: neither suspended nor on its way out.
    pub fn is_active(&self, account: Uuid) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM accounts WHERE id = ?1 AND suspended_at IS NULL AND delete_after IS NULL AND deleted_at IS NULL)",
            [account.to_string()],
            |r| r.get(0),
        )?)
    }

    pub fn owner_of(&self, notebook: Uuid) -> Result<Option<Uuid>> {
        Ok(self.conn.query_row("SELECT owner_id FROM notebooks WHERE id = ?1 AND deleted_at IS NULL", [notebook.to_string()], |r| uuid_of(r.get(0)?)).optional()?)
    }

    // ------------------------------------------------------------ batches

    /// Whether this very batch is stored already (sent again after a lost acknowledgement).
    pub fn has_batch(&self, notebook: Uuid, device: Uuid, counter: u64, body: &[u8]) -> Result<bool> {
        Ok(self
            .conn
            .query_row("SELECT body = ?4 FROM batches WHERE notebook_id = ?1 AND device_id = ?2 AND counter = ?3", params![notebook.to_string(), device.to_string(), counter as i64, body], |r| r.get(0))
            .optional()?
            .unwrap_or(false))
    }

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
        let seq: i64 = tx.query_row("UPDATE notebooks SET head_seq = head_seq + 1, bytes = bytes + ?2, changed_at = ?3 WHERE id = ?1 RETURNING head_seq", params![nb, body.len() as i64, now_ms()], |r| r.get(0))?;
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

    /// What there is here of an attachment, counting its parts.
    pub fn file_bytes(&self, notebook: Uuid, whole: &str) -> Result<u64> {
        let n: i64 = self
            .conn
            .prepare_cached("SELECT COALESCE(SUM(bytes), 0) FROM blobs WHERE notebook_id = ?1 AND (blob_id = ?2 OR (blob_id > ?2 || '-' AND blob_id < ?2 || '.'))")?
            .query_row(params![notebook.to_string(), whole], |r| r.get(0))?;
        Ok(n.max(0) as u64)
    }

    /// The attachment is being used (it was sent again).
    pub fn blob_in_use(&self, notebook: Uuid, blob: &str) -> Result<()> {
        self.conn.execute("UPDATE blobs SET unused_since = NULL WHERE notebook_id = ?1 AND blob_id = ?2 AND unused_since IS NOT NULL", params![notebook.to_string(), blob])?;
        Ok(())
    }

    /// Note which attachments a notebook uses; the others count from now, or from when they were first left out.
    /// `audio`: which of them are recordings. Of `ids`, those that are not here.
    pub fn note_used(&mut self, notebook: Uuid, ids: &std::collections::HashSet<String>, audio: &std::collections::HashSet<String>) -> Result<Vec<String>> {
        let (nb, now) = (notebook.to_string(), now_ms());
        let tx = self.conn.transaction()?;
        let mut missing = ids.clone();
        {
            let rows: Vec<(String, bool, bool)> = tx
                .prepare_cached("SELECT blob_id, unused_since IS NOT NULL, kind IS 'audio' FROM blobs WHERE notebook_id = ?1")?
                .query_map([&nb], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut mark = tx.prepare_cached("UPDATE blobs SET kind = 'audio' WHERE notebook_id = ?1 AND blob_id = ?2")?;
            let mut set = tx.prepare_cached("UPDATE blobs SET unused_since = ?3 WHERE notebook_id = ?1 AND blob_id = ?2")?;
            for (id, unused, known) in rows {
                missing.remove(&id);
                // The parts of an attachment go with it.
                let used = ids.contains(folio_cloud_proto::keys::blob_whole(&id));
                if !known && audio.contains(folio_cloud_proto::keys::blob_whole(&id)) {
                    mark.execute(params![nb, id])?;
                }
                if used == unused {
                    set.execute(params![nb, id, (!used).then_some(now)])?;
                }
            }
        }
        tx.commit()?;
        let mut missing: Vec<String> = missing.into_iter().collect();
        missing.sort();
        Ok(missing)
    }

    /// Forget these attachments and their parts. Returns what there was of them: the files are the caller's to delete.
    pub fn delete_blobs(&mut self, notebook: Uuid, ids: &[String]) -> Result<Vec<String>> {
        let nb = notebook.to_string();
        let tx = self.conn.transaction()?;
        let mut gone = Vec::new();
        let mut bytes = 0;
        {
            // The parts are `<id>-<n>`, and `.` is what follows `-`.
            let mut st = tx.prepare_cached("DELETE FROM blobs WHERE notebook_id = ?1 AND (blob_id = ?2 OR (blob_id > ?2 || '-' AND blob_id < ?2 || '.')) RETURNING blob_id, bytes")?;
            for id in ids {
                for r in st.query_map([&nb, id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
                    let (id, n) = r?;
                    gone.push(id);
                    bytes += n;
                }
            }
        }
        tx.execute("UPDATE notebooks SET bytes = MAX(0, bytes - ?2) WHERE id = ?1", params![nb, bytes])?;
        tx.commit()?;
        Ok(gone)
    }

    /// Forget the attachments nobody has used since `cutoff`: their files are the caller's to delete.
    pub fn forget_unused_blobs(&mut self, cutoff: i64) -> Result<Vec<(Uuid, String, u64)>> {
        let tx = self.conn.transaction()?;
        let gone: Vec<(String, String, i64)> = tx
            .prepare_cached("DELETE FROM blobs WHERE unused_since <= ?1 RETURNING notebook_id, blob_id, bytes")?
            .query_map([cutoff], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (nb, _, bytes) in &gone {
            tx.execute("UPDATE notebooks SET bytes = MAX(0, bytes - ?2) WHERE id = ?1", params![nb, bytes])?;
        }
        tx.commit()?;
        gone.into_iter().map(|(nb, id, bytes)| Ok((Uuid::parse_str(&nb)?, id, bytes.max(0) as u64))).collect()
    }

    // ------------------------------------------------------------ compaction

    /// [`Db::compactable`], only the notebooks `account` owns.
    pub fn compactable_of(&self, whole: &str, account: Uuid) -> Result<Vec<(Uuid, u64)>> {
        let mut st = self.conn.prepare(
            "SELECT s.notebook_id, s.upto_seq FROM snapshots s JOIN notebooks n ON n.id = s.notebook_id
             WHERE s.doc_key = ?1 AND s.upto_seq > n.compacted_upto AND n.deleted_at IS NULL
               AND (n.owner_id = ?2 OR n.owner_id IN (SELECT id FROM team_identities WHERE team_id = (SELECT team_id FROM team_identities WHERE id = ?2)))",
        )?;
        let v = st.query_map([whole, &account.to_string()], |r| Ok((uuid_of(r.get(0)?)?, r.get::<_, i64>(1)? as u64)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Bytes of the notebook's batches up to `upto`.
    pub fn batch_bytes(&self, notebook: Uuid, upto: u64) -> Result<u64> {
        let n: i64 = self.conn.query_row(
            "SELECT COALESCE(SUM(length(body)), 0) FROM batches WHERE notebook_id = ?1 AND seq <= ?2",
            params![notebook.to_string(), upto.min(i64::MAX as u64) as i64],
            |r| r.get(0),
        )?;
        Ok(n as u64)
    }

    /// Notebooks with a whole-notebook snapshot covering batches not yet compacted.
    pub fn compactable(&self, whole: &str) -> Result<Vec<(Uuid, u64)>> {
        let mut st = self.conn.prepare("SELECT s.notebook_id, s.upto_seq FROM snapshots s JOIN notebooks n ON n.id = s.notebook_id WHERE s.doc_key = ?1 AND s.upto_seq > n.compacted_upto AND n.deleted_at IS NULL")?;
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
        Ok(self.notebooks_of(account)?.into_iter().map(|n| n.id).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database of an earlier version (schema 2 to 18) opens, keeps what it had and gets what is new.
    #[test]
    fn schemas_2_to_18_are_migrated() {
        migrated(2, SCHEMA);
        migrated(3, &format!("{SCHEMA} {SCHEMA_3}"));
        migrated(4, &format!("{SCHEMA} {SCHEMA_3} {SCHEMA_4}"));
        migrated(5, &format!("{SCHEMA} {SCHEMA_3} {SCHEMA_4} {SCHEMA_5}"));
        migrated(6, &format!("{SCHEMA} {SCHEMA_3} {SCHEMA_4} {SCHEMA_5} {SCHEMA_6}"));
        migrated(7, &format!("{SCHEMA} {SCHEMA_3} {SCHEMA_4} {SCHEMA_5} {SCHEMA_6} {SCHEMA_7}"));
        migrated(9, &format!("{SCHEMA} {SCHEMA_3} {SCHEMA_4} {SCHEMA_5} {SCHEMA_6} {SCHEMA_7} {SCHEMA_8} {SCHEMA_9} INSERT INTO settings VALUES ('default_limit', '9');"));
        migrated(10, &format!("{SCHEMA} {SCHEMA_3} {SCHEMA_4} {SCHEMA_5} {SCHEMA_6} {SCHEMA_7} {SCHEMA_8} {SCHEMA_9} {SCHEMA_10}"));
        migrated(11, &format!("{SCHEMA} {SCHEMA_3} {SCHEMA_4} {SCHEMA_5} {SCHEMA_6} {SCHEMA_7} {SCHEMA_8} {SCHEMA_9} {SCHEMA_10} {SCHEMA_11}"));
        migrated(12, &format!("{SCHEMA} {SCHEMA_3} {SCHEMA_4} {SCHEMA_5} {SCHEMA_6} {SCHEMA_7} {SCHEMA_8} {SCHEMA_9} {SCHEMA_10} {SCHEMA_11} {SCHEMA_12}"));
        migrated(13, &format!("{SCHEMA} {SCHEMA_3} {SCHEMA_4} {SCHEMA_5} {SCHEMA_6} {SCHEMA_7} {SCHEMA_8} {SCHEMA_9} {SCHEMA_10} {SCHEMA_11} {SCHEMA_12} {SCHEMA_13}"));
        migrated(14, &format!("{SCHEMA} {SCHEMA_3} {SCHEMA_4} {SCHEMA_5} {SCHEMA_6} {SCHEMA_7} {SCHEMA_8} {SCHEMA_9} {SCHEMA_10} {SCHEMA_11} {SCHEMA_12} {SCHEMA_13} {SCHEMA_14}"));
        migrated(15, &format!("{SCHEMA} {SCHEMA_3} {SCHEMA_4} {SCHEMA_5} {SCHEMA_6} {SCHEMA_7} {SCHEMA_8} {SCHEMA_9} {SCHEMA_10} {SCHEMA_11} {SCHEMA_12} {SCHEMA_13} {SCHEMA_14} {SCHEMA_15}"));
        migrated(16, &format!("{SCHEMA} {SCHEMA_3} {SCHEMA_4} {SCHEMA_5} {SCHEMA_6} {SCHEMA_7} {SCHEMA_8} {SCHEMA_9} {SCHEMA_10} {SCHEMA_11} {SCHEMA_12} {SCHEMA_13} {SCHEMA_14} {SCHEMA_15} {SCHEMA_16}"));
        migrated(18, &[SCHEMA, SCHEMA_3, SCHEMA_4, SCHEMA_5, SCHEMA_6, SCHEMA_7, SCHEMA_8, SCHEMA_9, SCHEMA_10, SCHEMA_11, SCHEMA_12, SCHEMA_13, SCHEMA_14, SCHEMA_15, SCHEMA_16, SCHEMA_17, SCHEMA_18].concat());
    }

    fn migrated(from: i64, schema: &str) {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.db");
        let nb = Uuid::new_v4();
        let id = Uuid::new_v4();
        {
            let c = Connection::open(&p).unwrap();
            c.execute_batch(&format!("{schema} PRAGMA user_version = {from};")).unwrap();
            c.execute("INSERT INTO accounts(id, email, created_at, email_verified) VALUES (?1, 'a@example.test', 1, 1)", [id.to_string()]).unwrap();
            c.execute("INSERT INTO notebooks(id, owner_id, epoch, created_at, roster, roster_version) VALUES (?1, ?2, 1, 5, x'00', 1)", [nb.to_string(), id.to_string()]).unwrap();
            c.execute("INSERT INTO members(notebook_id, account_id, role, added_at) VALUES (?1, ?2, 'owner', 5)", [nb.to_string(), id.to_string()]).unwrap();
            c.execute("INSERT INTO batches VALUES (?1, 1, 'd', 1, 1, 77, x'0102')", [nb.to_string()]).unwrap();
            if from >= 4 {
                c.execute("UPDATE notebooks SET changed_at = 77", []).unwrap();
            }
            c.execute("INSERT INTO sessions(token_hash, device_id, expires_at) VALUES (x'01', 'd', 9)", []).unwrap();
        }
        let sessions = i64::from(from >= 5);
        for _ in 0..2 {
            let db = Db::open(&p).unwrap();
            assert_eq!(db.email_of(id).unwrap().as_deref(), Some("a@example.test"));
            assert!(db.passkeys_of(id).unwrap().is_empty());
            let n = db.notebooks_of(id).unwrap();
            assert_eq!((n.len(), n[0].id, n[0].changed_ms, n[0].name.clone()), (1, nb, 77, None));
            assert_eq!(db.quota_of(id, 9).unwrap(), 9);
            assert!(db.plan_of(id).unwrap().1.publish);
            assert_eq!(db.conn.query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get::<_, i64>(0)).unwrap(), sessions, "no session is proven by moving up");
            assert!(p.with_extension(format!("v{from}.db")).is_file(), "what there was is kept");
            assert_eq!(db.check_recovery(id, &[1; 32]).unwrap(), Ok(false), "no recovery key yet");
            assert_eq!(db.conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).unwrap(), SCHEMA_VERSION);
        }
    }
}
