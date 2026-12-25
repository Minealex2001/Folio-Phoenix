//! What signing in to the website keeps: which websites may ask (`web_clients`) and who is signed in where
//! (`web_sessions`). No token is stored: they are derived ([`super::token`]), and a row says which are valid.

use anyhow::{Context, Result, bail};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::crypto::{ct_eq, hex, random};
use rusqlite::{OptionalExtension as _, params};
use sha2::{Digest as _, Sha256};
use webauthn_rs::prelude::Url;

use crate::db::{Db, now_ms, uuid_of};

/// Added in 9. `web_sessions.turn`: how many times the tokens were renewed; only the last ones are good.
pub(crate) const SCHEMA_9: &str = "
CREATE TABLE web_clients (id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE, secret_hash BLOB NOT NULL, redirects TEXT NOT NULL, created_at INTEGER NOT NULL);
CREATE TABLE web_sessions (
  id TEXT PRIMARY KEY, client_id TEXT NOT NULL, account_id TEXT NOT NULL, scope TEXT NOT NULL,
  turn INTEGER NOT NULL, turned_at INTEGER NOT NULL, created_at INTEGER NOT NULL
);
CREATE INDEX web_sessions_account ON web_sessions(account_id);
";

/// The access token's life.
pub(crate) const ACCESS_MS: i64 = 3600 * 1000;
/// Without a renewal for this long, or this long after signing in, a website's session is over.
const IDLE_MS: i64 = 30 * 24 * 3600 * 1000;
const WHOLE_MS: i64 = 90 * 24 * 3600 * 1000;
/// Two pages of the website may renew at once: the token just spent gives the same new ones for a moment.
const GRACE_MS: i64 = 30 * 1000;

#[derive(Clone, Debug)]
pub struct WebClient {
    pub id: String,
    pub name: String,
    pub redirects: Vec<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct WebSession {
    pub id: Uuid,
    pub account: Uuid,
    pub scope: String,
    pub turn: i64,
}

/// What a renewal found.
pub(crate) enum Renewed {
    Yes(WebSession),
    /// Over, or never was.
    No,
    /// A token spent long ago: somebody else has it. The session is ended.
    Stolen,
}

/// An address a website may be sent back to: `https`, or this computer while it is being made.
fn check_redirect(s: &str) -> Result<()> {
    let u = Url::parse(s).with_context(|| format!("{s}: not an address"))?;
    let local = u.scheme() == "http" && matches!(u.host_str(), Some("localhost" | "127.0.0.1"));
    if !(u.scheme() == "https" || local) || u.host_str().is_none() || u.fragment().is_some() || !u.username().is_empty() || u.password().is_some() {
        bail!("{s}: it must be https:// (or http://localhost), without user or fragment");
    }
    Ok(())
}

fn secret_hash(secret: &str) -> Vec<u8> {
    Sha256::digest(secret.as_bytes()).to_vec()
}

impl Db {
    /// Register a website, or give the one of that name new addresses and a new secret. Its id and secret; the
    /// secret is not seen again.
    pub fn put_web_client(&self, name: &str, redirects: &[&str]) -> Result<(String, String)> {
        if name.is_empty() || name.len() > 64 || redirects.is_empty() {
            bail!("a name and at least one address are needed");
        }
        for r in redirects {
            check_redirect(r)?;
        }
        // Hexadecimal: some libraries escape anything else in the `Authorization` header.
        let (id, secret) = (hex(&random::<12>()[..]), hex(&random::<32>()[..]));
        self.conn().execute(
            "INSERT INTO web_clients(id, name, secret_hash, redirects, created_at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(name) DO UPDATE SET secret_hash = excluded.secret_hash, redirects = excluded.redirects",
            params![id, name, secret_hash(&secret), serde_json::to_string(redirects)?, now_ms()],
        )?;
        let id = self.conn().query_row("SELECT id FROM web_clients WHERE name = ?1", [name], |r| r.get(0))?;
        Ok((id, secret))
    }

    pub fn web_clients(&self) -> Result<Vec<WebClient>> {
        let mut st = self.conn().prepare("SELECT id, name, redirects FROM web_clients ORDER BY name")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter().map(|(id, name, j)| Ok(WebClient { id, name, redirects: serde_json::from_str(&j)? })).collect()
    }

    /// Forget a website and end its sessions.
    pub fn remove_web_client(&self, name: &str) -> Result<bool> {
        self.conn().execute("DELETE FROM web_sessions WHERE client_id = (SELECT id FROM web_clients WHERE name = ?1)", [name])?;
        Ok(self.conn().execute("DELETE FROM web_clients WHERE name = ?1", [name])? > 0)
    }

    pub(crate) fn web_client(&self, id: &str) -> Result<Option<WebClient>> {
        Ok(self.web_clients()?.into_iter().find(|c| c.id == id))
    }

    /// The website whose session it is.
    pub(crate) fn web_session_client(&self, id: Uuid) -> Result<Option<String>> {
        Ok(self.conn().query_row("SELECT client_id FROM web_sessions WHERE id = ?1", [id.to_string()], |r| r.get(0)).optional()?)
    }

    pub(crate) fn web_client_secret(&self, id: &str, secret: &str) -> Result<bool> {
        let kept: Option<Vec<u8>> = self.conn().query_row("SELECT secret_hash FROM web_clients WHERE id = ?1", [id], |r| r.get(0)).optional()?;
        Ok(kept.is_some_and(|k| ct_eq(&k, &secret_hash(secret))))
    }

    pub(crate) fn new_web_session(&self, id: Uuid, client: &str, account: Uuid, scope: &str) -> Result<WebSession> {
        let now = now_ms();
        self.conn().execute(
            "INSERT INTO web_sessions(id, client_id, account_id, scope, turn, turned_at, created_at) VALUES (?1, ?2, ?3, ?4, 0, ?5, ?5)",
            params![id.to_string(), client, account.to_string(), scope, now],
        )?;
        Ok(WebSession { id, account, scope: scope.into(), turn: 0 })
    }

    /// A live session of an account that may use it: (session, client, when its tokens were made).
    fn live_web_session(&self, id: Uuid) -> Result<Option<(WebSession, String, i64)>> {
        let row = self
            .conn()
            .query_row(
                "SELECT s.account_id, s.scope, s.turn, s.client_id, s.turned_at, s.created_at FROM web_sessions s JOIN accounts a ON a.id = s.account_id
                 WHERE s.id = ?1 AND a.deleted_at IS NULL AND a.suspended_at IS NULL AND (a.delete_after IS NULL OR a.delete_own = 1)",
                [id.to_string()],
                |r| Ok((WebSession { id, account: uuid_of(r.get(0)?)?, scope: r.get(1)?, turn: r.get(2)? }, r.get::<_, String>(3)?, r.get::<_, i64>(4)?, r.get::<_, i64>(5)?)),
            )
            .optional()?;
        let now = now_ms();
        Ok(row.filter(|(_, _, turned, made)| now - turned < IDLE_MS && now - made < WHOLE_MS).map(|(s, c, t, _)| (s, c, t)))
    }

    /// The session behind an access token of its `turn`.
    pub(crate) fn web_access(&self, id: Uuid, turn: i64) -> Result<Option<WebSession>> {
        let now = now_ms();
        Ok(self.live_web_session(id)?.filter(|(s, _, at)| (s.turn == turn && now - at < ACCESS_MS) || (s.turn == turn + 1 && now - at < GRACE_MS)).map(|(s, _, _)| s))
    }

    /// Spend a refresh token of `turn`, given by `client`.
    pub(crate) fn renew_web_session(&self, id: Uuid, turn: i64, client: &str) -> Result<Renewed> {
        let Some((mut s, whose, at)) = self.live_web_session(id)? else { return Ok(Renewed::No) };
        if whose != client {
            return Ok(Renewed::No);
        }
        if s.turn == turn {
            s.turn += 1;
            self.conn().execute("UPDATE web_sessions SET turn = ?2, turned_at = ?3 WHERE id = ?1", params![id.to_string(), s.turn, now_ms()])?;
            return Ok(Renewed::Yes(s));
        }
        if s.turn == turn + 1 && now_ms() - at < GRACE_MS {
            return Ok(Renewed::Yes(s));
        }
        self.end_web_session(id, client)?;
        Ok(Renewed::Stolen)
    }

    pub(crate) fn end_web_session(&self, id: Uuid, client: &str) -> Result<()> {
        self.conn().execute("DELETE FROM web_sessions WHERE id = ?1 AND client_id = ?2", params![id.to_string(), client])?;
        Ok(())
    }

    pub(crate) fn purge_web_sessions(&self) -> Result<()> {
        let now = now_ms();
        self.conn().execute("DELETE FROM web_sessions WHERE turned_at < ?1 OR created_at < ?2", params![now - IDLE_MS, now - WHOLE_MS])?;
        Ok(())
    }

    /// When its owner's deletion of the account happens, if asked for.
    pub(crate) fn leaving_at(&self, account: Uuid) -> Result<Option<i64>> {
        Ok(self.conn().query_row("SELECT delete_after FROM accounts WHERE id = ?1", [account.to_string()], |r| r.get(0)).optional()?.flatten())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_a_website_may_be_sent_back_to() {
        for ok in ["https://example.org/api/cb", "https://example.org/cb?x=1", "http://localhost:3000/cb", "http://127.0.0.1/cb"] {
            check_redirect(ok).unwrap();
        }
        for bad in ["http://example.org/cb", "javascript:alert(1)", "https://example.org/cb#x", "https://a:b@example.org/", "/cb", "http://localhost.example.org/cb"] {
            assert!(check_redirect(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn sessions_end_by_age_and_by_reuse() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("x.db")).unwrap();
        let (client, _) = db.put_web_client("web", &["https://example.org/cb"]).unwrap();
        let (account, _) = db.account_for_email("a@example.org").unwrap();
        let new = || db.new_web_session(Uuid::new_v4(), &client, account, "openid").unwrap().id;
        let age = |id: Uuid, col: &str, ms: i64| assert_eq!(db.conn().execute(&format!("UPDATE web_sessions SET {col} = {col} - ?2 WHERE id = ?1"), params![id.to_string(), ms]).unwrap(), 1);

        let id = new();
        assert!(db.web_access(id, 0).unwrap().is_some());
        age(id, "turned_at", ACCESS_MS);
        assert!(db.web_access(id, 0).unwrap().is_none(), "the access token is over; the session is not");
        assert!(matches!(db.renew_web_session(id, 0, "another").unwrap(), Renewed::No));
        assert!(matches!(db.renew_web_session(id, 0, &client).unwrap(), Renewed::Yes(s) if s.turn == 1));
        // The same one at once: the same answer. Later: a thief.
        assert!(matches!(db.renew_web_session(id, 0, &client).unwrap(), Renewed::Yes(s) if s.turn == 1));
        age(id, "turned_at", GRACE_MS);
        assert!(matches!(db.renew_web_session(id, 0, &client).unwrap(), Renewed::Stolen));
        assert!(db.web_access(id, 1).unwrap().is_none());

        for (col, ms) in [("turned_at", IDLE_MS), ("created_at", WHOLE_MS)] {
            let id = new();
            age(id, col, ms);
            assert!(matches!(db.renew_web_session(id, 0, &client).unwrap(), Renewed::No), "{col}");
        }
        db.purge_web_sessions().unwrap();
        let id = new();
        db.set_suspended(account, true).unwrap();
        assert!(db.web_access(id, 0).unwrap().is_none());
        db.set_suspended(account, false).unwrap();
        assert!(db.web_access(id, 0).unwrap().is_some());
        assert!(db.remove_web_client("web").unwrap() && db.web_access(id, 0).unwrap().is_none());
    }
}
