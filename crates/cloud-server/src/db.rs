//! The server's SQLite (WAL): docs/PLAN_FOLIO_CLOUD.md 7.3 without plans. Everything
//! here is synchronous; the async side calls it on blocking threads behind one mutex (one writer).
//!
//! Nothing stored here opens anything: batch bodies are sealed, sessions and email codes are kept as
//! hashes, devices as public keys, account and member-key slots are wrapped with keys from passwords
//! or recovery keys the server never sees, notebook-key envelopes are sealed (HPKE) to members' keys,
//! and the OPAQUE records cannot be tested offline without the server's OPRF seed (kept in a file
//! outside the database, `setup_key.rs`).

use std::path::Path;

use anyhow::{Context, Result, bail};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::account::{CredId, IdentityPublic, SlotKind};
use folio_cloud_proto::api::{EnvelopeOut, PasskeyInfo, Slot};
use folio_cloud_proto::wire::{Role, StoredBatch};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

/// 1: C2a. 2: C3a (accounts with keys, codes, OPAQUE, signed rosters, envelopes). A C2 database
/// holds only development accounts without keys: it is refused, not migrated. 3: C3b (passkeys; a new
/// table, so 2 is migrated).
const SCHEMA_VERSION: i64 = 3;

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
  ak_proof_hash BLOB  -- SHA-256 of a value derived from the account key (proves the key, reveals nothing)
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
    Open,
    LockedFor { ms: i64 },
}

/// Wrong password attempts allowed before the record locks, and the first lock.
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
    pub token_hash: Vec<u8>,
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
            conn.execute_batch(&format!("BEGIN; {SCHEMA} {SCHEMA_3} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;"))?;
        } else if v == 2 {
            conn.execute_batch(&format!("BEGIN; {SCHEMA_3} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;"))?;
        } else if v < SCHEMA_VERSION {
            bail!("the database is of an older development build (schema {v}): it only holds development accounts without keys; delete the data folder and start again");
        } else if v > SCHEMA_VERSION {
            bail!("the database is of a newer server (schema {v}, this build knows {SCHEMA_VERSION})");
        }
        Ok(Db { conn })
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

    pub fn account_ready(&self, account: Uuid) -> Result<bool> {
        Ok(self.conn.query_row("SELECT sealed_identity IS NOT NULL FROM accounts WHERE id = ?1", [account.to_string()], |r| r.get(0)).optional()?.unwrap_or(false))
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

    pub fn device_label(&self, device: Uuid) -> Result<String> {
        Ok(self.conn.query_row("SELECT label FROM devices WHERE id = ?1", [device.to_string()], |r| r.get::<_, Option<String>>(0)).optional()?.flatten().unwrap_or_default())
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
        let row: Option<(String, String, Vec<u8>, i64, bool)> = self
            .conn
            .query_row(
                "SELECT d.id, d.account_id, d.ed25519, s.expires_at, a.sealed_identity IS NOT NULL FROM sessions s JOIN devices d ON d.id = s.device_id
                 JOIN accounts a ON a.id = d.account_id WHERE s.token_hash = ?1 AND d.revoked_at IS NULL",
                [&h],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        let Some((dev, acc, key, exp, ready)) = row else { return Ok(None) };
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
        Ok(Some(Authed { account: acc.parse()?, device: dev.parse()?, device_key: key, ready, token_hash: h }))
    }

    pub fn delete_session(&self, token_hash: &[u8]) -> Result<()> {
        self.conn.execute("DELETE FROM sessions WHERE token_hash = ?1", [token_hash])?;
        Ok(())
    }

    /// Revoke a device of `account` and end its sessions. Returns false if it is not the account's.
    pub fn revoke_device(&self, account: Uuid, device: Uuid) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE devices SET revoked_at = ?3 WHERE id = ?1 AND account_id = ?2 AND revoked_at IS NULL",
            params![device.to_string(), account.to_string(), now_ms()],
        )?;
        self.conn.execute("DELETE FROM sessions WHERE device_id = ?1", [device.to_string()])?;
        Ok(n > 0)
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

    /// A login attempt starts: locked records refuse; otherwise the attempt counts as failed until
    /// it finishes well ([`Db::login_succeeded`]). After [`LOGIN_TRIES`] the record locks for
    /// [`LOCK_MS`], doubling with each further failure (at most a day).
    pub fn login_attempt(&self, owner: &str) -> Result<LoginGate> {
        let row: Option<(i64, i64)> = self.conn.query_row("SELECT failed, locked_until FROM opaque_records WHERE owner = ?1", [owner], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let Some((failed, locked)) = row else { return Ok(LoginGate::Open) };
        let now = now_ms();
        if locked > now {
            return Ok(LoginGate::LockedFor { ms: locked - now });
        }
        let failed = failed + 1;
        let lock = if failed > LOGIN_TRIES { now + (LOCK_MS << (failed - LOGIN_TRIES - 1).min(10)).min(MAX_LOCK_MS) } else { 0 };
        self.conn.execute("UPDATE opaque_records SET failed = ?2, locked_until = ?3 WHERE owner = ?1", params![owner, failed, lock])?;
        Ok(LoginGate::Open)
    }

    pub fn login_succeeded(&self, owner: &str) -> Result<()> {
        self.conn.execute("UPDATE opaque_records SET failed = 0, locked_until = 0 WHERE owner = ?1", [owner])?;
        Ok(())
    }

    pub fn put_account_slots(&self, account: Uuid, slots: &[Slot]) -> Result<()> {
        for s in slots {
            self.conn.execute(
                "INSERT OR REPLACE INTO account_slots(account_id, kind, wrapped, updated_at) VALUES (?1, ?2, ?3, ?4)",
                params![account.to_string(), s.kind.text(), s.wrapped, now_ms()],
            )?;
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

    /// Put the first device's account keys. Returns false if the account has them already.
    pub fn setup_account(&self, account: Uuid, identity: &IdentityPublic, sealed_identity: &[u8], device_list: &[u8], version: u64, ak_proof_hash: &[u8]) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE accounts SET identity_x25519 = ?2, identity_ed25519 = ?3, sealed_identity = ?4, device_list = ?5, device_list_version = ?6, email_verified = 1, ak_proof_hash = ?7
             WHERE id = ?1 AND sealed_identity IS NULL",
            params![account.to_string(), identity.x25519.to_vec(), identity.ed25519.to_vec(), sealed_identity, device_list, version as i64, ak_proof_hash],
        )?;
        Ok(n > 0)
    }

    pub fn ak_proof_hash(&self, account: Uuid) -> Result<Option<Vec<u8>>> {
        Ok(self.conn.query_row("SELECT ak_proof_hash FROM accounts WHERE id = ?1", [account.to_string()], |r| r.get(0)).optional()?.flatten())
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

    pub fn identity_of(&self, account: Uuid) -> Result<Option<IdentityPublic>> {
        Ok(self.account_keys(account)?.map(|k| k.0))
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
        let tx = self.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let taken: bool = tx.query_row("SELECT 1 FROM notebooks WHERE id = ?1", [id.to_string()], |_| Ok(())).optional()?.is_some();
        if taken {
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO notebooks(id, owner_id, own_password, epoch, created_at, roster, roster_version) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id.to_string(), roster.owner.to_string(), roster.own_password, roster.epoch(), now_ms(), signed, roster.version as i64],
        )?;
        Self::sync_members(&tx, id, roster)?;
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
        for m in roster.current_members() {
            let Some(role) = m.role_now(roster) else { continue };
            tx.execute(
                "INSERT INTO members(notebook_id, account_id, role, added_at, member_pub) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id.to_string(), m.account.to_string(), role.as_str(), now_ms(), m.member_key.map(|k| k.to_vec())],
            )?;
        }
        Ok(())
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
        Self::sync_members(&tx, id, roster)?;
        Self::put_envelopes(&tx, id, envelopes)?;
        tx.commit()?;
        Ok(true)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A C3a database (schema 2) opens, keeps what it had and gets the passkeys.
    #[test]
    fn schema_2_is_migrated() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.db");
        let id = Uuid::new_v4();
        {
            let c = Connection::open(&p).unwrap();
            c.execute_batch(&format!("{SCHEMA} PRAGMA user_version = 2;")).unwrap();
            c.execute("INSERT INTO accounts(id, email, created_at, email_verified) VALUES (?1, 'a@example.test', 1, 1)", [id.to_string()]).unwrap();
        }
        for _ in 0..2 {
            let db = Db::open(&p).unwrap();
            assert_eq!(db.email_of(id).unwrap().as_deref(), Some("a@example.test"));
            assert!(db.passkeys_of(id).unwrap().is_empty());
            assert_eq!(db.conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).unwrap(), SCHEMA_VERSION);
        }
    }
}
