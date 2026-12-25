//! What each account may use (docs/PLAN_FOLIO_CLOUD.md 9.2): plans, made by the administrator in the panel, and
//! the plan given by hand to an account. Nothing about a plan is written in the code: the first one, `free`, is
//! only what a new database starts with.
//!
//! A plan has what is published and, while it is being edited, a draft that counts for nothing.

use anyhow::Result;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::{BackupPolicy, PlanInfo};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::billing::offers::Every;
use crate::db::{Db, now_ms};

/// The plan of who has no other. It is always there.
pub const FREE: &str = "free";

/// Schema 10: plans; what each stored file is; the accounts' backups; pages' versions.
///
/// `blobs.kind`: `audio`, the recordings of meetings; NULL, anything else (or not said yet).
/// `versions.about` NULL: a version no longer kept; its row says so to the devices that had it listed.
/// `backups.at` NULL: still coming.
pub(crate) const SCHEMA_10: &str = r#"
CREATE TABLE plans (id TEXT PRIMARY KEY, pos INTEGER NOT NULL, published TEXT, draft TEXT);
INSERT INTO plans(id, pos, published) VALUES ('free', 0, json_set(
  '{"name":{"es":"Gratis","en":"Free"},"about":{"es":"","en":""},"space":null,"history_days":7,"backups":true,"backup_keep":7,"backup_days":14}',
  '$.space', (SELECT CAST(value AS INTEGER) FROM settings WHERE key = 'default_limit')));
DELETE FROM settings WHERE key = 'default_limit';
CREATE TABLE plan_grants (account_id TEXT PRIMARY KEY, plan TEXT NOT NULL, until INTEGER, at INTEGER NOT NULL);
ALTER TABLE blobs ADD COLUMN kind TEXT;
ALTER TABLE notebooks ADD COLUMN versions_n INTEGER NOT NULL DEFAULT 0;
CREATE TABLE versions (
  notebook_id TEXT, id TEXT, n INTEGER NOT NULL, device_id TEXT NOT NULL, epoch INTEGER NOT NULL, at INTEGER NOT NULL,
  bytes INTEGER NOT NULL, about BLOB, gone_at INTEGER, PRIMARY KEY (notebook_id, id)
) WITHOUT ROWID;
CREATE INDEX versions_n ON versions(notebook_id, n);
CREATE TABLE backups (
  id TEXT PRIMARY KEY, account_id TEXT NOT NULL, notebook_id TEXT NOT NULL, device_id TEXT NOT NULL, started_at INTEGER NOT NULL,
  at INTEGER, bytes INTEGER NOT NULL, pieces INTEGER NOT NULL, about BLOB NOT NULL, locked_until INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX backups_account ON backups(account_id);
CREATE TABLE backup_pieces (backup_id TEXT, n INTEGER, bytes INTEGER NOT NULL, PRIMARY KEY (backup_id, n)) WITHOUT ROWID;
"#;

/// A text in the languages Folio speaks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Text {
    pub es: String,
    pub en: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub name: Text,
    pub about: Text,
    /// In bytes. `None`: what the server was started with (`--quota-bytes`); only in `free`, until it is edited.
    pub space: Option<u64>,
    pub history_days: u32,
    pub backups: bool,
    pub backup_keep: u32,
    pub backup_days: u32,
    /// Who has it may pay for a team: `space` for each person who edits in it.
    #[serde(default)]
    pub team: bool,
    /// Its people may publish pages.
    #[serde(default)]
    pub publish: bool,
    /// Prices in cents, with taxes; for each person who edits, if it is for teams. `billing/` sells it.
    #[serde(default)]
    pub month: Option<i64>,
    #[serde(default)]
    pub year: Option<i64>,
    #[serde(default)]
    pub on_sale: bool,
    /// Only for who has shown to be a student.
    #[serde(default)]
    pub student: bool,
    /// It is not a plan of an account, but a licence to run Folio Cloud oneself, paid once (`once`).
    #[serde(default)]
    pub license: Option<Edition>,
    #[serde(default)]
    pub once: Option<i64>,
    /// Nor a plan either: ink for Quill Cloud, so many drops, paid once (`once`).
    #[serde(default)]
    pub pack: Option<u32>,
    /// Drops of ink it gives each month.
    #[serde(default)]
    pub drops: u32,
}

/// What a licence is for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edition {
    /// The major version of Folio Cloud.
    pub major: u32,
    /// `None`: no limit.
    pub max_editors: Option<u32>,
}

/// What Stripe takes: fifty cents at least. https://docs.stripe.com/currencies#minimum-and-maximum-charge-amounts
const CENTS: std::ops::RangeInclusive<i64> = 50..=99_999_999;

impl Plan {
    /// Something paid once, not a plan an account may have.
    pub fn thing(&self) -> bool {
        self.license.is_some() || self.pack.is_some()
    }

    /// What it costs, if it can be bought.
    pub fn price(&self, every: Every) -> Option<i64> {
        let c = match (every, self.thing()) {
            (Every::Month, false) => self.month,
            (Every::Year, false) => self.year,
            (Every::Once, true) => self.once,
            _ => None,
        };
        c.filter(|_| self.on_sale)
    }

    /// What is wrong with it, if it cannot be published.
    pub fn problem(&self) -> Option<&'static str> {
        let short = |t: &str, n: usize| t.chars().count() <= n;
        if self.name.es.trim().is_empty() || self.name.en.trim().is_empty() || !short(&self.name.es, 40) || !short(&self.name.en, 40) {
            return Some("name");
        }
        if !short(&self.about.es, 200) || !short(&self.about.en, 200) {
            return Some("about");
        }
        if self.space.is_some_and(|b| !(1024 * 1024..1 << 53).contains(&b)) {
            return Some("space");
        }
        if self.history_days > 3650 {
            return Some("history_days");
        }
        if self.backups && !((1..=100).contains(&self.backup_keep) && self.backup_days <= 365) {
            return Some("backups");
        }
        if self.license.as_ref().is_some_and(|l| !(1..=999).contains(&l.major) || l.max_editors == Some(0)) {
            return Some("license");
        }
        if self.drops > 1_000_000 || self.pack.is_some_and(|n| !(1..=1_000_000).contains(&n)) || (self.pack.is_some() && self.license.is_some()) {
            return Some("drops");
        }
        let prices = if self.thing() { vec![self.once] } else { vec![self.month, self.year] };
        if prices.iter().flatten().any(|c| !CENTS.contains(c)) || (self.on_sale && prices.iter().all(Option::is_none)) {
            return Some("price");
        }
        None
    }

    pub fn policy(&self) -> Option<BackupPolicy> {
        self.backups.then_some(BackupPolicy { keep: self.backup_keep, lock_days: self.backup_days })
    }

    pub fn info(&self, id: &str) -> PlanInfo {
        PlanInfo { id: id.into(), name_es: self.name.es.clone(), name_en: self.name.en.clone(), history_days: self.history_days, backups: self.policy(), team: self.team, publish: self.publish }
    }
}

/// A plan as the panel edits it.
#[derive(Clone, Debug, Serialize)]
pub struct PlanRow {
    pub id: String,
    /// `None`: never published.
    pub published: Option<Plan>,
    pub draft: Option<Plan>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct GrantEnd {
    pub until: Option<i64>,
}

fn parse(s: Option<String>) -> Result<Option<Plan>> {
    Ok(s.map(|s| serde_json::from_str(&s)).transpose()?)
}

impl Db {
    pub fn plans(&self) -> Result<Vec<PlanRow>> {
        let mut st = self.conn.prepare("SELECT id, published, draft FROM plans ORDER BY pos, id")?;
        let rows: Vec<(String, Option<String>, Option<String>)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        rows.into_iter().map(|(id, p, d)| Ok(PlanRow { id, published: parse(p)?, draft: parse(d)? })).collect()
    }

    /// What is published of `id`.
    pub fn plan(&self, id: &str) -> Result<Option<Plan>> {
        parse(self.conn.query_row("SELECT published FROM plans WHERE id = ?1", [id], |r| r.get(0)).optional()?.flatten())
    }

    /// The account's plan: the one given to it, the one it pays, the one it has, or `free`.
    pub fn plan_of(&self, account: Uuid) -> Result<(String, Plan)> {
        let id = account.to_string();
        let given: Option<String> = self.conn.query_row("SELECT plan FROM plan_grants WHERE account_id = ?1 AND (until IS NULL OR until > ?2)", params![id, now_ms()], |r| r.get(0)).optional()?;
        let own: Option<String> = self.conn.query_row("SELECT plan FROM accounts WHERE id = ?1", [&id], |r| r.get(0)).optional()?;
        let paid = self.sub_of(account)?.map(|s| s.plan);
        for p in given.into_iter().chain(paid).chain(own) {
            if let Some(plan) = self.plan(&p)?.filter(|p| !p.thing()) {
                return Ok((p, plan));
            }
        }
        Ok((FREE.into(), self.plan(FREE)?.unwrap_or_default()))
    }

    /// The plans given by hand that still are.
    pub fn grants(&self) -> Result<Vec<serde_json::Value>> {
        let mut st = self.conn.prepare("SELECT g.account_id, g.plan, g.until, a.email FROM plan_grants g JOIN accounts a ON a.id = g.account_id WHERE a.deleted_at IS NULL AND (g.until IS NULL OR g.until > ?1) ORDER BY g.at DESC")?;
        let v = st.query_map([now_ms()], |r| Ok(serde_json::json!({ "account": r.get::<_, String>(0)?, "plan": r.get::<_, String>(1)?, "until": r.get::<_, Option<i64>>(2)?, "email": r.get::<_, String>(3)? })))?;
        Ok(v.collect::<rusqlite::Result<_>>()?)
    }

    /// The plan given by hand, also one that ended.
    pub fn grant_of(&self, account: Uuid) -> Result<Option<(String, Option<i64>)>> {
        Ok(self.conn.query_row("SELECT plan, until FROM plan_grants WHERE account_id = ?1", [account.to_string()], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
    }

    /// `None`: take it back.
    pub fn set_grant(&self, account: Uuid, grant: Option<(&str, Option<i64>)>) -> Result<()> {
        match grant {
            Some((plan, until)) => self.conn.execute("INSERT OR REPLACE INTO plan_grants(account_id, plan, until, at) VALUES (?1, ?2, ?3, ?4)", params![account.to_string(), plan, until, now_ms()])?,
            None => self.conn.execute("DELETE FROM plan_grants WHERE account_id = ?1", [account.to_string()])?,
        };
        Ok(())
    }

    /// Keep a draft (`None`: discard it; a plan never published goes with it). A new `id` makes a new plan.
    pub fn set_draft(&self, id: &str, draft: Option<&Plan>) -> Result<()> {
        match draft {
            Some(d) => self.conn.execute(
                "INSERT INTO plans(id, pos, draft) VALUES (?1, (SELECT COALESCE(MAX(pos), 0) + 1 FROM plans), ?2) ON CONFLICT(id) DO UPDATE SET draft = excluded.draft",
                params![id, serde_json::to_string(d)?],
            )?,
            None => {
                self.conn.execute("UPDATE plans SET draft = NULL WHERE id = ?1", [id])?;
                self.conn.execute("DELETE FROM plans WHERE id = ?1 AND published IS NULL", [id])?
            }
        };
        Ok(())
    }

    /// The drafts count from now on.
    pub fn publish_plans(&self) -> Result<()> {
        self.conn.execute("UPDATE plans SET published = draft, draft = NULL WHERE draft IS NOT NULL", [])?;
        self.put_prices(now_ms())
    }

    /// Whether some account has the plan, or it was given to it (also if that ended).
    pub fn plan_held(&self, id: &str) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM accounts WHERE plan = ?1 AND deleted_at IS NULL) OR EXISTS(SELECT 1 FROM plan_grants WHERE plan = ?1)
             OR EXISTS(SELECT 1 FROM subscriptions WHERE plan = ?1) OR EXISTS(SELECT 1 FROM licenses WHERE plan = ?1) OR EXISTS(SELECT 1 FROM ink_orders WHERE plan = ?1)",
            [id],
            |r| r.get(0),
        )?)
    }

    pub fn delete_plan(&self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM plans WHERE id = ?1 AND id <> 'free'", [id])?;
        self.put_prices(now_ms())
    }
}
