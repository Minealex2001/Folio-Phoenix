//! The panel's part of the database (tables of schema 6, `db.rs`).

use anyhow::Result;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::account::CredId;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

use crate::db::{CodeCheck, Db, now_ms, token_hash, uuid_of};

pub const DAY_MS: i64 = 24 * 3600 * 1000;
/// A deleted account can be recovered for this long.
pub const GRACE_MS: i64 = 30 * DAY_MS;
/// How long a confirmation with the passkey waits for its action.
const CONFIRM_MS: i64 = 2 * 60 * 1000;
pub const CODE_MS: i64 = 15 * 60 * 1000;
const CODE_TRIES: i64 = 5;
/// Errors are forgotten a week after the last one.
const ERROR_MS: i64 = 7 * DAY_MS;

#[derive(Clone, Debug)]
pub struct AdminWho {
    pub id: Uuid,
    pub email: String,
    pub cred: String,
    pub token_hash: Vec<u8>,
}

#[derive(Serialize)]
pub struct AdminPasskey {
    pub id: String,
    pub label: String,
    pub created: i64,
    pub last_used: Option<i64>,
    pub current: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Invite {
    pub id: String,
    pub email: String,
    pub at: i64,
    pub state: &'static str,
    pub account: Option<String>,
}

/// An account as the panel shows it: counts and sizes, nothing of what it keeps.
#[derive(Clone, Debug, Serialize)]
pub struct AccountRow {
    pub id: Uuid,
    pub email: String,
    pub since: i64,
    pub last: Option<i64>,
    pub state: &'static str,
    pub delete_at: Option<i64>,
    pub devices: i64,
    pub books: i64,
    pub used: u64,
    pub limit: u64,
    pub own_limit: bool,
    /// Its plan's space, whatever its own limit.
    pub plan_limit: u64,
    pub plan: String,
    pub admin: bool,
}

impl AccountRow {
    pub fn near_limit(&self) -> bool {
        self.used as f64 >= self.limit as f64 * 0.8
    }
}

pub struct ErrorRow {
    pub kind: String,
    pub count: i64,
    pub first: i64,
    pub last: i64,
    pub detail: String,
    pub accounts: i64,
}

/// Bytes stored, as the database counts them.
pub struct Stored {
    pub attachments: u64,
    pub notebooks: u64,
}

/// `ABCD-2345`: without the letters and digits that look alike, 40 bits.
pub(crate) fn new_code() -> String {
    const ABC: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let c: String = folio_cloud_proto::crypto::random::<8>().iter().map(|b| ABC[(b % 32) as usize] as char).collect();
    format!("{}-{}", &c[..4], &c[4..])
}

impl Db {
    // ------------------------------------------------------------ settings

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute("INSERT OR REPLACE INTO settings(key, value) VALUES (?1, ?2)", [key, value])?;
        Ok(())
    }

    /// May anybody make an account? `dev`: until someone says otherwise in the panel.
    pub fn registration_open(&self, dev: bool) -> Result<bool> {
        Ok(self.setting("registration_open")?.map_or(dev, |v| v == "1"))
    }

    pub fn mail_result(&self, ok: bool) -> Result<()> {
        self.set_setting("mail_ok", if ok { "1" } else { "0" })?;
        if ok { self.set_setting("mail_last", &now_ms().to_string()) } else { Ok(()) }
    }

    /// Did the last mail go out (`None`: none was sent yet), and when the last good one did.
    pub fn mail_state(&self) -> Result<(Option<bool>, Option<i64>)> {
        Ok((self.setting("mail_ok")?.map(|v| v == "1"), self.setting("mail_last")?.and_then(|v| v.parse().ok())))
    }

    // ------------------------------------------------------------ administrators

    /// A one-use code for `email`, who becomes an administrator if they are not. It replaces any earlier one.
    pub fn new_admin_code(&mut self, email: &str) -> Result<(String, bool)> {
        let shown = new_code();
        let code = shown.replace('-', "");
        let tx = self.conn.transaction()?;
        let new = tx.execute("INSERT OR IGNORE INTO admins(id, email, created_at) VALUES (?1, ?2, ?3)", params![Uuid::new_v4().to_string(), email, now_ms()])? > 0;
        tx.execute(
            "INSERT OR REPLACE INTO admin_codes(admin_id, code_hash, expires_at) SELECT id, ?2, ?3 FROM admins WHERE email = ?1",
            params![email, token_hash(&code), now_ms() + CODE_MS],
        )?;
        tx.commit()?;
        Ok((shown, new))
    }

    /// A code for the administrator there is, or for `given` if there is none yet.
    pub fn code_to_say(&mut self, given: Option<&str>) -> Result<Option<String>> {
        let given = given.map(str::to_string);
        // Nobody has come in yet: what is written now is what counts.
        let who = if self.has_admin()? { self.admin_emails()?.into_iter().next() } else { given.or(self.admin_emails()?.into_iter().next()) };
        who.map(|w| Ok(self.new_admin_code(&w)?.0)).transpose()
    }

    /// Whose code it is. A right one stays until [`Db::admin_code_used`]; a wrong one spends a try of every code.
    pub fn check_admin_code(&self, code: &str) -> Result<Result<(Uuid, String), CodeCheck>> {
        self.conn.execute("DELETE FROM admin_codes WHERE expires_at < ?1 OR attempts >= ?2", params![now_ms(), CODE_TRIES])?;
        let code: String = code.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect();
        let h = token_hash(&code);
        let mut st = self.conn.prepare("SELECT a.id, a.email, c.code_hash FROM admin_codes c JOIN admins a ON a.id = c.admin_id")?;
        let live: Vec<(Uuid, String, Vec<u8>)> = st.query_map([], |r| Ok((uuid_of(r.get(0)?)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        if live.is_empty() {
            return Ok(Err(CodeCheck::Gone));
        }
        if let Some((id, email, _)) = live.into_iter().find(|(_, _, c)| folio_cloud_proto::crypto::ct_eq(c, &h)) {
            return Ok(Ok((id, email)));
        }
        self.conn.execute("UPDATE admin_codes SET attempts = attempts + 1", [])?;
        Ok(Err(CodeCheck::Wrong))
    }

    /// Use the code up. False if it is gone (used meanwhile, or expired).
    pub fn admin_code_used(&self, admin: Uuid) -> Result<bool> {
        Ok(self.conn.execute("DELETE FROM admin_codes WHERE admin_id = ?1 AND expires_at >= ?2 AND attempts < ?3", params![admin.to_string(), now_ms(), CODE_TRIES])? > 0)
    }

    /// Is there an administrator who can come in?
    pub fn has_admin(&self) -> Result<bool> {
        Ok(self.conn.query_row("SELECT EXISTS(SELECT 1 FROM admin_passkeys)", [], |r| r.get(0))?)
    }

    pub fn admin_emails(&self) -> Result<Vec<String>> {
        let mut st = self.conn.prepare("SELECT email FROM admins ORDER BY created_at, email")?;
        Ok(st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn is_admin_email(&self, email: &str) -> Result<bool> {
        Ok(self.conn.query_row("SELECT EXISTS(SELECT 1 FROM admins WHERE email = ?1)", [email], |r| r.get(0))?)
    }

    pub fn add_admin_passkey(&self, admin: Uuid, cred: &CredId, passkey: &str, label: &str) -> Result<bool> {
        Ok(self.conn.execute(
            "INSERT OR IGNORE INTO admin_passkeys(cred_id, admin_id, passkey, label, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![cred.as_str(), admin.to_string(), passkey, label, now_ms()],
        )? > 0)
    }

    pub fn admin_passkey(&self, cred: &CredId) -> Result<Option<(Uuid, String, String)>> {
        Ok(self
            .conn
            .query_row("SELECT p.admin_id, a.email, p.passkey FROM admin_passkeys p JOIN admins a ON a.id = p.admin_id WHERE p.cred_id = ?1", [cred.as_str()], |r| Ok((uuid_of(r.get(0)?)?, r.get(1)?, r.get(2)?)))
            .optional()?)
    }

    pub fn admin_passkey_used(&self, cred: &CredId, passkey: &str) -> Result<()> {
        self.conn.execute("UPDATE admin_passkeys SET passkey = ?2, last_used = ?3 WHERE cred_id = ?1", params![cred.as_str(), passkey, now_ms()])?;
        Ok(())
    }

    pub fn admin_passkeys(&self, admin: Uuid, current: &str) -> Result<Vec<AdminPasskey>> {
        let mut st = self.conn.prepare("SELECT cred_id, label, created_at, last_used FROM admin_passkeys WHERE admin_id = ?1 ORDER BY created_at, cred_id")?;
        let v = st
            .query_map([admin.to_string()], |r| {
                let id: String = r.get(0)?;
                Ok(AdminPasskey { current: id == current, id, label: r.get(1)?, created: r.get(2)?, last_used: r.get(3)? })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Remove a passkey and end the sessions opened with it. `None`: no such passkey; `Some(None)`: it is the last.
    pub fn remove_admin_passkey(&mut self, admin: Uuid, cred: &str) -> Result<Option<Option<String>>> {
        let tx = self.conn.transaction()?;
        let label: Option<String> = tx.query_row("SELECT label FROM admin_passkeys WHERE cred_id = ?1 AND admin_id = ?2", params![cred, admin.to_string()], |r| r.get(0)).optional()?;
        let Some(label) = label else { return Ok(None) };
        let n: i64 = tx.query_row("SELECT COUNT(*) FROM admin_passkeys WHERE admin_id = ?1", [admin.to_string()], |r| r.get(0))?;
        if n < 2 {
            return Ok(Some(None));
        }
        tx.execute("DELETE FROM admin_passkeys WHERE cred_id = ?1", [cred])?;
        tx.execute("DELETE FROM admin_sessions WHERE cred_id = ?1", [cred])?;
        tx.commit()?;
        Ok(Some(Some(label)))
    }

    pub fn new_admin_session(&self, admin: Uuid, cred: &CredId) -> Result<String> {
        let token = folio_cloud_proto::crypto::hex(&folio_cloud_proto::crypto::random::<32>()[..]);
        self.conn.execute("INSERT INTO admin_sessions(token_hash, admin_id, cred_id, last_used) VALUES (?1, ?2, ?3, ?4)", params![token_hash(&token), admin.to_string(), cred.as_str(), now_ms()])?;
        Ok(token)
    }

    /// Who a session is, renewed if a person is using it (`renew`).
    pub fn admin_session(&self, token: &str, renew: bool) -> Result<Option<AdminWho>> {
        let h = token_hash(token);
        let n = self.conn.execute("UPDATE admin_sessions SET last_used = CASE WHEN ?4 THEN ?2 ELSE last_used END WHERE token_hash = ?1 AND last_used > ?3", params![h, now_ms(), now_ms() - self.policy.session_ms, renew])?;
        if n == 0 {
            return Ok(None);
        }
        Ok(self
            .conn
            .query_row("SELECT a.id, a.email, s.cred_id FROM admin_sessions s JOIN admins a ON a.id = s.admin_id WHERE s.token_hash = ?1", [&h], |r| Ok((uuid_of(r.get(0)?)?, r.get(1)?, r.get(2)?)))
            .optional()?
            .map(|(id, email, cred)| AdminWho { id, email, cred, token_hash: h }))
    }

    pub fn end_admin_session(&self, token_hash: &[u8]) -> Result<()> {
        self.conn.execute("DELETE FROM admin_sessions WHERE token_hash = ?1", [token_hash])?;
        Ok(())
    }

    /// The passkey was used again: the next action that asks for it may go.
    pub fn admin_confirmed(&self, token_hash: &[u8]) -> Result<()> {
        self.conn.execute("UPDATE admin_sessions SET confirmed_until = ?2 WHERE token_hash = ?1", params![token_hash, now_ms() + CONFIRM_MS])?;
        Ok(())
    }

    /// Take the confirmation: one action each.
    pub fn take_confirmation(&self, token_hash: &[u8]) -> Result<bool> {
        Ok(self.conn.execute("UPDATE admin_sessions SET confirmed_until = NULL WHERE token_hash = ?1 AND confirmed_until >= ?2", params![token_hash, now_ms()])? > 0)
    }

    // ------------------------------------------------------------ the log

    pub fn log_admin(&self, who: &str, kind: &str, action: &str, args: Value) -> Result<()> {
        self.conn.execute("INSERT INTO admin_log(at, who, kind, action, args) VALUES (?1, ?2, ?3, ?4, ?5)", params![now_ms(), who, kind, action, args.to_string()])?;
        Ok(())
    }

    /// A page of the log, newest first, and whether there is more.
    pub fn admin_log(&self, kind: Option<&str>, before: Option<i64>) -> Result<(Vec<Value>, bool)> {
        const PAGE: usize = 100;
        let mut st = self.conn.prepare("SELECT id, at, who, kind, action, args FROM admin_log WHERE (?1 IS NULL OR kind = ?1) AND id < ?2 ORDER BY id DESC LIMIT ?3")?;
        let mut v: Vec<Value> = st
            .query_map(params![kind, before.unwrap_or(i64::MAX), PAGE as i64 + 1], |r| {
                let args: String = r.get(5)?;
                Ok(json!({ "id": r.get::<_, i64>(0)?, "at": r.get::<_, i64>(1)?, "who": r.get::<_, String>(2)?, "kind": r.get::<_, String>(3)?, "action": r.get::<_, String>(4)?,
                    "args": serde_json::from_str::<Value>(&args).unwrap_or(Value::Null) }))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let more = v.len() > PAGE;
        v.truncate(PAGE);
        Ok((v, more))
    }

    // ------------------------------------------------------------ invitations

    /// May this address have a code? It has an account, a live invitation, or is an administrator's; or
    /// registration is open.
    pub fn may_register(&self, email: &str, dev: bool) -> Result<bool> {
        if self.registration_open(dev)? || self.account_by_email(email)?.is_some() || self.is_admin_email(email)? {
            return Ok(true);
        }
        Ok(self.conn.query_row("SELECT EXISTS(SELECT 1 FROM invites WHERE email = ?1 AND (accepted_at IS NOT NULL OR at > ?2))", params![email, now_ms() - self.policy.invite_ms], |r| r.get(0))?)
    }

    pub fn accept_invite(&self, email: &str) -> Result<()> {
        self.conn.execute("UPDATE invites SET accepted_at = ?2 WHERE email = ?1", params![email, now_ms()])?;
        Ok(())
    }

    /// Invite an address (again, if its invitation expired). `None`: it has an account or a live invitation.
    /// `quiet`: without a mail.
    pub fn invite(&self, email: &str, quiet: bool) -> Result<Option<String>> {
        if self.account_by_email(email)?.is_some() {
            return Ok(None);
        }
        let now = now_ms();
        let id = Uuid::new_v4().to_string();
        let n = self.conn.execute(
            "INSERT INTO invites(id, email, at, sent_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(email) DO UPDATE SET id = excluded.id, at = excluded.at, sent_at = excluded.sent_at, accepted_at = NULL WHERE accepted_at IS NOT NULL OR at <= ?5",
            params![id, email, now, quiet.then_some(now), now - self.policy.invite_ms],
        )?;
        Ok((n > 0).then_some(id))
    }

    /// Start an invitation over, to be mailed again. False if there is none waiting with that id.
    pub fn renew_invite(&self, id: &str) -> Result<bool> {
        Ok(self.conn.execute("UPDATE invites SET at = ?2, sent_at = NULL WHERE id = ?1 AND accepted_at IS NULL", params![id, now_ms()])? > 0)
    }

    pub fn invite_sent(&self, id: &str) -> Result<()> {
        self.conn.execute("UPDATE invites SET sent_at = ?2 WHERE id = ?1", params![id, now_ms()])?;
        Ok(())
    }

    /// Invitations whose mail has not gone out: (id, address).
    pub fn unsent_invites(&self) -> Result<Vec<(String, String)>> {
        let mut st = self.conn.prepare("SELECT id, email FROM invites WHERE sent_at IS NULL AND accepted_at IS NULL AND at > ?1 ORDER BY at, rowid")?;
        Ok(st.query_map([now_ms() - self.policy.invite_ms], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
    }

    /// Remove an invitation. `None`: no such one; `Some(None)`: it was accepted.
    pub fn remove_invite(&self, id: &str) -> Result<Option<Option<String>>> {
        let row: Option<(String, bool)> = self.conn.query_row("SELECT email, accepted_at IS NOT NULL FROM invites WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        match row {
            None => Ok(None),
            Some((_, true)) => Ok(Some(None)),
            Some((email, false)) => {
                self.conn.execute("DELETE FROM invites WHERE id = ?1", [id])?;
                Ok(Some(Some(email)))
            }
        }
    }

    pub fn invites(&self) -> Result<Vec<Invite>> {
        let old = now_ms() - self.policy.invite_ms;
        let mut st = self.conn.prepare("SELECT i.id, i.email, i.at, i.sent_at, i.accepted_at, a.id FROM invites i LEFT JOIN accounts a ON a.email = i.email ORDER BY i.at DESC, i.rowid DESC")?;
        let v = st
            .query_map([], |r| {
                let (at, sent, accepted): (i64, Option<i64>, Option<i64>) = (r.get(2)?, r.get(3)?, r.get(4)?);
                let state = match (accepted, sent) {
                    (Some(_), _) => "accepted",
                    _ if at <= old => "expired",
                    (_, None) => "failed",
                    _ => "sent",
                };
                Ok(Invite { id: r.get(0)?, email: r.get(1)?, at: accepted.unwrap_or(at), state, account: r.get(5)? })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    // ------------------------------------------------------------ accounts

    /// Every account, or just `one`.
    pub fn account_rows(&self, one: Option<Uuid>, default_limit: u64) -> Result<Vec<AccountRow>> {
        let default = self.default_limit(default_limit)?;
        let mut st = self.conn.prepare(
            "SELECT a.id, a.email, a.created_at, (SELECT MAX(last_seen) FROM devices d WHERE d.account_id = a.id), a.suspended_at IS NOT NULL, a.delete_after, a.quota_bytes,
               (SELECT COUNT(DISTINCT d.id) FROM devices d JOIN sessions s ON s.device_id = d.id WHERE d.account_id = a.id AND s.expires_at > ?2),
               (SELECT COUNT(*) FROM notebooks n WHERE n.owner_id = a.id AND n.deleted_at IS NULL),
               (SELECT COALESCE(SUM(bytes), 0) FROM notebooks n WHERE n.owner_id = a.id AND n.deleted_at IS NULL) + (SELECT COALESCE(SUM(bytes), 0) FROM backups b WHERE b.account_id = a.id),
               EXISTS(SELECT 1 FROM admins x WHERE x.email = a.email)
             FROM accounts a WHERE a.deleted_at IS NULL AND (?1 IS NULL OR a.id = ?1) ORDER BY a.email",
        )?;
        let mut v: Vec<AccountRow> = st
            .query_map(params![one.map(|id| id.to_string()), now_ms()], |r| {
                let (suspended, delete_at, own): (bool, Option<i64>, Option<i64>) = (r.get(4)?, r.get(5)?, r.get(6)?);
                Ok(AccountRow {
                    id: uuid_of(r.get(0)?)?,
                    email: r.get(1)?,
                    since: r.get(2)?,
                    last: r.get(3)?,
                    state: if delete_at.is_some() { "deleting" } else if suspended { "suspended" } else { "active" },
                    delete_at,
                    devices: r.get(7)?,
                    books: r.get(8)?,
                    used: r.get::<_, i64>(9)?.max(0) as u64,
                    limit: own.map_or(default, |q| q.max(0) as u64),
                    own_limit: own.is_some(),
                    plan_limit: 0,
                    plan: String::new(),
                    admin: r.get(10)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        for r in &mut v {
            let (id, plan) = self.plan_of(r.id)?;
            r.plan_limit = plan.space.unwrap_or(default);
            r.plan = id;
            if !r.own_limit {
                r.limit = r.plan_limit;
            }
        }
        Ok(v)
    }

    /// Size and last change of each notebook the account owns and whether others are in it, oldest first, and the bytes of its attachments.
    pub fn books_of(&self, account: Uuid) -> Result<(Vec<Value>, u64)> {
        let mut st = self.conn.prepare(
            "SELECT bytes, COALESCE(changed_at, created_at),
               EXISTS(SELECT 1 FROM members m JOIN accounts a ON a.id = m.account_id WHERE m.notebook_id = n.id AND m.account_id <> n.owner_id AND a.delete_after IS NULL AND a.deleted_at IS NULL)
             FROM notebooks n WHERE owner_id = ?1 AND deleted_at IS NULL ORDER BY created_at, id",
        )?;
        let books = st.query_map([account.to_string()], |r| Ok(json!({ "bytes": r.get::<_, i64>(0)?, "last": r.get::<_, i64>(1)?, "shared": r.get::<_, bool>(2)? })))?.collect::<rusqlite::Result<_>>()?;
        let files: i64 = self.conn.query_row(
            "SELECT COALESCE(SUM(b.bytes), 0) FROM blobs b JOIN notebooks n ON n.id = b.notebook_id WHERE n.owner_id = ?1 AND n.deleted_at IS NULL",
            [account.to_string()],
            |r| r.get(0),
        )?;
        Ok((books, files as u64))
    }

    /// The account's devices with a session: (id, name, last seen).
    pub fn signed_in_devices(&self, account: Uuid) -> Result<Vec<(Uuid, String, Option<i64>)>> {
        let mut st = self.conn.prepare(
            "SELECT id, COALESCE(label, ''), last_seen FROM devices d WHERE account_id = ?1 AND EXISTS(SELECT 1 FROM sessions s WHERE s.device_id = d.id AND s.expires_at > ?2)
             ORDER BY last_seen DESC, id",
        )?;
        Ok(st.query_map(params![account.to_string(), now_ms()], |r| Ok((uuid_of(r.get(0)?)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?)
    }

    /// End a device's sessions, or all of the account's. Which devices they were.
    pub fn sign_out(&self, account: Uuid, device: Option<Uuid>) -> Result<Vec<(Uuid, String)>> {
        let v: Vec<(Uuid, String)> = self.signed_in_devices(account)?.into_iter().filter(|(id, _, _)| device.is_none_or(|d| d == *id)).map(|(id, label, _)| (id, label)).collect();
        for (id, _) in &v {
            self.conn.execute("DELETE FROM sessions WHERE device_id = ?1", [id.to_string()])?;
        }
        if device.is_none() {
            self.conn.execute("DELETE FROM web_sessions WHERE account_id = ?1", [account.to_string()])?;
        }
        Ok(v)
    }

    /// Its owner cannot undo it: suspended, or being deleted by an administrator.
    pub fn is_suspended(&self, account: Uuid) -> Result<bool> {
        Ok(self.conn.query_row("SELECT suspended_at IS NOT NULL OR (delete_after IS NOT NULL AND delete_own = 0) FROM accounts WHERE id = ?1", [account.to_string()], |r| r.get(0)).optional()?.unwrap_or(false))
    }

    pub fn set_suspended(&self, account: Uuid, on: bool) -> Result<()> {
        self.conn.execute("UPDATE accounts SET suspended_at = ?2 WHERE id = ?1", params![account.to_string(), on.then(now_ms)])?;
        Ok(())
    }

    /// An administrator's deletion, or its end.
    pub fn set_delete_after(&self, account: Uuid, at: Option<i64>) -> Result<()> {
        self.conn.execute("UPDATE accounts SET delete_after = ?2, delete_own = 0 WHERE id = ?1", params![account.to_string(), at])?;
        Ok(())
    }

    /// Accounts whose time to change their mind is over.
    pub fn accounts_to_purge(&self) -> Result<Vec<(Uuid, String)>> {
        let mut st = self.conn.prepare("SELECT id, email FROM accounts WHERE delete_after <= ?1 AND deleted_at IS NULL")?;
        Ok(st.query_map([now_ms()], |r| Ok((uuid_of(r.get(0)?)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
    }

    /// Delete an account and the notebooks it owns; the files of these are the caller's. Its row stays without
    /// address or keys, but for the public ones (see `SCHEMA_6`). It can be run again if it was cut short.
    pub fn purge_account(&mut self, account: Uuid) -> Result<Vec<Uuid>> {
        let id = account.to_string();
        let mut owned: Vec<Uuid> = {
            let mut st = self.conn.prepare("SELECT id FROM notebooks WHERE owner_id = ?1 AND deleted_at IS NULL")?;
            st.query_map([&id], |r| uuid_of(r.get(0)?))?.collect::<rusqlite::Result<_>>()?
        };
        for nb in &owned {
            self.delete_notebook(*nb)?;
        }
        owned.extend(self.purge_teams_of(account)?);
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM sessions WHERE device_id IN (SELECT id FROM devices WHERE account_id = ?1)", [&id])?;
        tx.execute("UPDATE devices SET label = NULL, revoked_at = COALESCE(revoked_at, ?2) WHERE account_id = ?1", params![id, now_ms()])?;
        // What it pays stops as soon as Stripe answers. Its licences stay: a company's server lives on one.
        tx.execute("INSERT OR IGNORE INTO billing_ends(subscription) SELECT id FROM subscriptions WHERE account_id = ?1 AND status <> 'ended'", [&id])?;
        for t in ["passkeys", "account_slots", "members", "member_slots", "notebook_key_envelopes", "notebook_names", "server_error_accounts", "web_sessions", "plan_grants", "departures", "team_names", "team_asks", "account_settings", "students", "student_codes", "checkouts", "ink_left", "ink_orders", "key_boxes"] {
            tx.execute(&format!("DELETE FROM {t} WHERE account_id = ?1"), [&id])?;
        }
        // What was spent still counts for the month; not whose it was.
        tx.execute("UPDATE ink_use SET account_id = '' WHERE account_id = ?1", [&id])?;
        tx.execute("DELETE FROM opaque_records WHERE owner = 'acct:' || ?1 OR owner LIKE 'nb:%:' || ?1", [&id])?;
        tx.execute("DELETE FROM backup_pieces WHERE backup_id IN (SELECT id FROM backups WHERE account_id = ?1)", [&id])?;
        tx.execute("DELETE FROM backups WHERE account_id = ?1", [&id])?;
        crate::pages::purge(&tx, &id)?;
        tx.execute("DELETE FROM shares WHERE accepted_by = ?1", [&id])?;
        tx.execute("DELETE FROM team_invites WHERE accepted_by = ?1", [&id])?;
        for t in ["email_codes", "invites", "shares", "team_invites"] {
            tx.execute(&format!("DELETE FROM {t} WHERE email = (SELECT email FROM accounts WHERE id = ?1)"), [&id])?;
        }
        tx.execute(
            "UPDATE accounts SET email = 'deleted:' || id, display_name = NULL, sealed_identity = NULL, former_keys = NULL, recovery_proof_hash = NULL, suspended_at = NULL, delete_after = NULL, delete_own = 0, lang = NULL, deleted_at = ?2 WHERE id = ?1",
            params![id, now_ms()],
        )?;
        tx.commit()?;
        Ok(owned)
    }

    // ------------------------------------------------------------ errors and sizes

    /// Count an error. `detail`: a code or a route, never anything of a person's.
    pub fn add_error(&self, kind: &str, account: Option<Uuid>, detail: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO server_errors(kind, count, first, last, detail) VALUES (?1, 1, ?2, ?2, ?3)
             ON CONFLICT(kind) DO UPDATE SET count = count + 1, last = excluded.last, detail = excluded.detail",
            params![kind, now_ms(), detail],
        )?;
        if let Some(a) = account {
            self.conn.execute("INSERT OR IGNORE INTO server_error_accounts(kind, account_id) VALUES (?1, ?2)", params![kind, a.to_string()])?;
        }
        Ok(())
    }

    pub fn server_errors(&self) -> Result<Vec<ErrorRow>> {
        let mut st = self
            .conn
            .prepare("SELECT kind, count, first, last, detail, (SELECT COUNT(*) FROM server_error_accounts a WHERE a.kind = e.kind) FROM server_errors e WHERE last > ?1 ORDER BY last DESC")?;
        let v = st
            .query_map([now_ms() - ERROR_MS], |r| Ok(ErrorRow { kind: r.get(0)?, count: r.get(1)?, first: r.get(2)?, last: r.get(3)?, detail: r.get(4)?, accounts: r.get(5)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn forget_error(&self, kind: &str) -> Result<()> {
        self.conn.execute("DELETE FROM server_errors WHERE kind = ?1", [kind])?;
        self.conn.execute("DELETE FROM server_error_accounts WHERE kind = ?1", [kind])?;
        Ok(())
    }

    /// What has had its time: sessions, codes, errors, the log.
    pub fn purge_admin(&self) -> Result<()> {
        let now = now_ms();
        self.conn.execute("DELETE FROM admin_sessions WHERE last_used < ?1", [now - self.policy.session_ms])?;
        self.conn.execute("DELETE FROM admin_codes WHERE expires_at < ?1", [now])?;
        self.conn.execute("DELETE FROM admin_log WHERE at < ?1", [now - self.policy.log_ms])?;
        self.conn.execute("DELETE FROM server_errors WHERE last < ?1", [now - ERROR_MS])?;
        self.conn.execute("DELETE FROM server_error_accounts WHERE kind NOT IN (SELECT kind FROM server_errors)", [])?;
        Ok(())
    }

    /// Accounts and notebooks there are.
    pub fn live_counts(&self) -> Result<(u64, u64)> {
        Ok(self.conn.query_row(
            "SELECT (SELECT COUNT(*) FROM accounts WHERE deleted_at IS NULL), (SELECT COUNT(*) FROM notebooks WHERE deleted_at IS NULL)",
            [],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)),
        )?)
    }

    pub fn stored(&self) -> Result<Stored> {
        let (all, files): (i64, i64) = self.conn.query_row(
            "SELECT (SELECT COALESCE(SUM(bytes), 0) FROM notebooks WHERE deleted_at IS NULL), (SELECT COALESCE(SUM(bytes), 0) FROM blobs)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(Stored { attachments: files.max(0) as u64, notebooks: (all - files).max(0) as u64 })
    }
}
