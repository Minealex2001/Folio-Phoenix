//! Quill Cloud (docs/QUILL_CLOUD.md): Quill for who has no provider of their own. Whoever runs the server keeps the keys
//! of one or several providers and offers a few choices («Rápida», «Capaz»), each resting on one or more models.
//!
//! - `mod.rs`: what is set up in the panel, and the ink: what each question took and what is left.
//! - `balance.rs`: which provider answers.
//! - `relay.rs`: `GET /ink` and `POST /ink/ask`, what Folio talks to.
//! - `media.rs`: recordings made into text, and pictures.
//! - `panel.rs`: the panel's part.
//!
//! **Nothing of a question or an answer is kept or logged**, nor the provider's words when it refuses one (it may
//! repeat it): only when, which choice, who answered, how many tokens and what they cost. The provider is not told who asks.
//!
//! Everything is counted in millionths of a euro of what the provider charges; a drop of ink is a thousand
//! ([`folio_cloud_proto::ink::DROP`]). A server of one's own counts no ink: only what is spent, and answers a day if wanted.

pub(crate) mod balance;
pub(crate) mod media;
pub(crate) mod panel;
pub(crate) mod relay;

use anyhow::Result;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::crypto::{self, X25519Pair, b64url, unb64url};
use folio_cloud_proto::ink::{DROP, Ink, InkUsed, PICTURE, Place, VOICE};
use folio_llm::ProviderKind;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::admin::db::DAY_MS;
use crate::db::{Db, now_ms};
use crate::plans::Text;
use crate::setup_key::SetupKey;

/// Schema 18: what was asked of Quill Cloud (never what it said), the ink bought, and what is left of it.
///
/// `ink_use.hold`: what an answer still being written may come to cost at most; 0 once it is known. `bought`: the part of
/// `cost` paid with bought ink. `account_id` is empty once the account is gone: what was spent still counts for the month.
pub(crate) const SCHEMA_18: &str = "
CREATE TABLE ink_use (
  id BLOB PRIMARY KEY, account_id TEXT NOT NULL, at INTEGER NOT NULL, model TEXT NOT NULL, provider TEXT NOT NULL,
  tokens_in INTEGER NOT NULL DEFAULT 0, cached INTEGER NOT NULL DEFAULT 0, tokens_out INTEGER NOT NULL DEFAULT 0,
  hold INTEGER NOT NULL DEFAULT 0, cost INTEGER NOT NULL DEFAULT 0, bought INTEGER NOT NULL DEFAULT 0
) WITHOUT ROWID;
CREATE INDEX ink_use_account ON ink_use(account_id, at);
CREATE INDEX ink_use_at ON ink_use(at);
CREATE TABLE ink_left (account_id TEXT PRIMARY KEY, micros INTEGER NOT NULL);
CREATE TABLE ink_orders (
  payment TEXT PRIMARY KEY, account_id TEXT NOT NULL, plan TEXT NOT NULL, micros INTEGER NOT NULL, cents INTEGER NOT NULL,
  at INTEGER NOT NULL, refunded_at INTEGER
);
";

const KEY: &str = "ink";
/// How long what each question took is kept: the year before is still to be seen.
const KEEP_MS: i64 = 400 * DAY_MS;
/// An answer that never ended (the server stopped): its ink goes back.
const STUCK_MS: i64 = 20 * 60 * 1000;

// ------------------------------------------------------------------ what is set up

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub on: bool,
    pub providers: Vec<Provider>,
    pub models: Vec<Model>,
    /// The most that may be spent in a month, in cents, among all. `None`: no limit.
    pub cap: Option<i64>,
    /// The most a person may use in a day: drops in Folio's server, answers in one's own.
    pub day: Option<u32>,
    /// Who makes text out of a recording, and who draws: without routes, nobody. Of [`Model`], only who does it and
    /// how it is shared among them; of [`Route`], `each`.
    pub voice: Model,
    pub picture: Model,
    /// The most pictures a person may ask for in a day.
    pub pictures_day: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Provider {
    pub id: String,
    pub name: String,
    /// [`ProviderKind::id`], or `compat`: any other that speaks like OpenAI.
    pub kind: String,
    /// Empty: the usual one.
    pub url: String,
    pub place: Place,
    /// It has said, for this account, that it keeps nothing.
    pub keeps_nothing: bool,
    /// The most it may cost in a month, in cents.
    pub cap: Option<i64>,
    /// Used in turns.
    pub keys: Vec<Key>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Key {
    pub id: String,
    /// Its last letters, to tell one from another.
    pub end: String,
    sealed: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Model {
    pub id: String,
    pub name: Text,
    pub about: Text,
    /// Among all of `routes`, by their weight; else the first one that can.
    pub share: bool,
    /// It takes pictures.
    pub sees: bool,
    /// Tokens it can be asked with.
    pub context: u32,
    pub routes: Vec<Route>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Route {
    pub provider: String,
    /// As the provider calls it.
    pub model: String,
    pub weight: u32,
    /// Millionths of a euro per million tokens: what goes in, what was already read, and what comes out.
    pub price_in: i64,
    pub price_cached: Option<i64>,
    pub price_out: i64,
    /// Millionths of a euro each minute of a recording, or each picture.
    pub each: i64,
}

impl Route {
    pub fn cost(&self, tokens_in: u64, cached: u64, out: u64) -> i64 {
        let cached = cached.min(tokens_in);
        let all = i128::from(tokens_in - cached) * i128::from(self.price_in) + i128::from(cached) * i128::from(self.price_cached.unwrap_or(self.price_in)) + i128::from(out) * i128::from(self.price_out);
        i64::try_from((all + 999_999) / 1_000_000).unwrap_or(i64::MAX)
    }
}

impl Provider {
    pub fn kind(&self) -> Option<ProviderKind> {
        match self.kind.as_str() {
            // Chat Completions with nothing particular of anybody.
            "compat" => Some(ProviderKind::LmStudio),
            k => ProviderKind::from_id(k).filter(|k| k.needs_key() || matches!(k, ProviderKind::Ollama | ProviderKind::LmStudio)),
        }
    }

    pub fn url(&self) -> &str {
        if self.url.is_empty() { self.kind().map_or("", ProviderKind::default_base_url) } else { &self.url }
    }

    /// Changes with whatever a person says yes to.
    pub fn seal(&self) -> String {
        let d = Sha256::digest(format!("{}\0{}\0{}\0{:?}\0{}", self.id, self.name, self.url(), self.place, self.keeps_nothing).as_bytes());
        b64url(&d[..12])
    }

    /// An answer may come from it.
    pub fn ready(&self) -> bool {
        self.kind().is_some_and(|k| !self.url().is_empty() && (!k.needs_key() || !self.keys.is_empty()))
    }
}

fn key_ad(provider: &str) -> Vec<u8> {
    format!("folio-cloud/ink/provider/{provider}").into_bytes()
}

impl Key {
    /// Sealed with a key that is not in the database: a copy of it gives nobody the providers' keys.
    pub(crate) fn new(setup: &SetupKey, provider: &str, key: &str) -> Key {
        let end: String = key.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
        Key { id: Uuid::new_v4().simple().to_string()[..8].into(), end, sealed: b64url(&crypto::wrap(&sealing(setup), &key_ad(provider), key.as_bytes())) }
    }

    pub(crate) fn open(&self, setup: &SetupKey, provider: &str) -> Option<Zeroizing<String>> {
        let b = unb64url(&self.sealed)?;
        let v = crypto::unwrap(&sealing(setup), &key_ad(provider), &b, b.len().checked_sub(crypto::WRAP_OVERHEAD)?).ok()?;
        String::from_utf8(v.to_vec()).ok().map(Zeroizing::new)
    }
}

fn sealing(setup: &SetupKey) -> Zeroizing<[u8; 32]> {
    crypto::hkdf32(&setup.code_key[..], b"folio-cloud/ink/keys/v1", &[])
}

/// What questions are sealed to.
pub(crate) fn pair(setup: &SetupKey) -> Result<X25519Pair> {
    X25519Pair::from_secret(&crypto::hkdf32(&setup.code_key[..], b"folio-cloud/ink/ask/v1", &[])).map_err(|e| anyhow::anyhow!("{e}"))
}

impl Setup {
    pub fn provider(&self, id: &str) -> Option<&Provider> {
        self.providers.iter().find(|p| p.id == id)
    }

    pub fn model(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.id == id)
    }

    /// There is nothing to offer.
    pub(crate) fn empty(&self) -> bool {
        self.models.is_empty() && self.voice.routes.is_empty() && self.picture.routes.is_empty()
    }

    /// [`VOICE`] or [`PICTURE`].
    pub fn tool(&self, id: &str) -> Option<&Model> {
        match id {
            VOICE => Some(&self.voice),
            PICTURE => Some(&self.picture),
            _ => None,
        }
    }
}

// ------------------------------------------------------------------ the month

/// The first day of `at`'s month and of the next one, in UTC.
pub(crate) fn month_of(at: i64) -> (i64, i64) {
    // Days to a date and back (Howard Hinnant's `civil_from_days`).
    let z = at.div_euclid(DAY_MS) + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mp = (5 * (doe - (365 * yoe + yoe / 4 - yoe / 100)) + 2) / 153;
    let (m, y) = if mp < 10 { (mp + 3, yoe + era * 400) } else { (mp - 9, yoe + era * 400 + 1) };
    let first = |y: i64, m: i64| {
        let y = if m <= 2 { y - 1 } else { y };
        let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5;
        (era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468) * DAY_MS
    };
    (first(y, m), if m == 12 { first(y + 1, 1) } else { first(y, m + 1) })
}

/// What was asked of a provider, once it is known.
#[derive(Clone, Debug, Default)]
pub(crate) struct Took {
    pub provider: String,
    pub tokens_in: u32,
    pub cached: u32,
    pub tokens_out: u32,
    pub cost: i64,
}

impl Db {
    pub fn ink_setup(&self) -> Result<Setup> {
        Ok(self.setting(KEY)?.map(|s| serde_json::from_str(&s)).transpose()?.unwrap_or_default())
    }

    pub fn set_ink_setup(&self, s: &Setup) -> Result<()> {
        self.set_setting(KEY, &serde_json::to_string(s)?)
    }

    /// Drops a month: those of the account's plan, or of a team it edits in.
    pub(crate) fn drops_of(&self, account: Uuid) -> Result<i64> {
        let mut most = self.plan_of(account)?.1.drops;
        let mut st = self.conn.prepare_cached("SELECT team_id FROM team_members WHERE account_id = ?1 AND role <> 'reader'")?;
        let teams: Vec<Uuid> = st.query_map([account.to_string()], |r| crate::db::uuid_of(r.get(0)?))?.collect::<rusqlite::Result<_>>()?;
        for t in teams {
            most = most.max(self.team_plan(t)?.map_or(0, |p| p.drops));
        }
        Ok(i64::from(most))
    }

    /// What `account` has left. What is being written now is already taken out.
    pub(crate) fn ink_of(&self, account: Uuid) -> Result<Ink> {
        let (from, to) = month_of(now_ms());
        let id = account.to_string();
        let month = self.drops_of(account)? * DROP;
        let (used, held): (i64, i64) = self.conn.query_row("SELECT COALESCE(SUM(cost - bought), 0), COALESCE(SUM(hold), 0) FROM ink_use WHERE account_id = ?1 AND at >= ?2", params![id, from], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let bought: i64 = self.conn.query_row("SELECT micros FROM ink_left WHERE account_id = ?1", [&id], |r| r.get(0)).optional()?.unwrap_or(0);
        let left = (month - used).max(0);
        // First the month's, then the bought.
        let of_month = held.min(left);
        Ok(Ink { month, month_left: left - of_month, bought: (bought - (held - of_month)).max(0), renews_ms: to, page: None })
    }

    /// (spent, answers) of an account since `from`.
    pub(crate) fn ink_since(&self, account: Uuid, from: i64) -> Result<(i64, u32)> {
        Ok(self.conn.query_row("SELECT COALESCE(SUM(cost + hold), 0), COUNT(*) FROM ink_use WHERE account_id = ?1 AND at >= ?2", params![account.to_string(), from], |r| Ok((r.get(0)?, r.get(1)?)))?)
    }

    /// How many of `model` since `from`.
    pub(crate) fn ink_asked(&self, account: Uuid, model: &str, from: i64) -> Result<u32> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM ink_use WHERE account_id = ?1 AND model = ?2 AND at >= ?3", params![account.to_string(), model, from], |r| r.get(0))?)
    }

    pub(crate) fn ink_used(&self, account: Uuid) -> Result<Vec<InkUsed>> {
        let mut st = self.conn.prepare_cached("SELECT model, COUNT(*), SUM(cost) FROM ink_use WHERE account_id = ?1 AND at >= ?2 AND hold = 0 GROUP BY model ORDER BY SUM(cost) DESC, model")?;
        Ok(st.query_map(params![account.to_string(), month_of(now_ms()).0], |r| Ok(InkUsed { model: r.get(0)?, answers: r.get(1)?, cost: r.get(2)? }))?.collect::<rusqlite::Result<_>>()?)
    }

    /// What each provider cost this month: (provider, spent and maybe to be spent, answers).
    pub(crate) fn ink_spent(&self) -> Result<Vec<(String, i64, u32)>> {
        let mut st = self.conn.prepare_cached("SELECT provider, SUM(cost + hold), COUNT(*) FROM ink_use WHERE at >= ?1 GROUP BY provider")?;
        Ok(st.query_map([month_of(now_ms()).0], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?)
    }

    /// Keep `hold` for the answer to `id`. `false`: that very question was asked already.
    pub(crate) fn ink_begin(&self, id: &[u8], account: Uuid, model: &str, provider: &str, hold: i64) -> Result<bool> {
        // At least one: it is how one that has not ended is told.
        Ok(self.conn.execute("INSERT OR IGNORE INTO ink_use(id, account_id, at, model, provider, hold) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![id, account.to_string(), now_ms(), model, provider, hold.max(1)])? > 0)
    }

    /// `None`: there was no answer, and it takes nothing.
    pub(crate) fn ink_end(&mut self, id: &[u8], account: Uuid, took: Option<&Took>, count: bool) -> Result<()> {
        let Some(t) = took else {
            self.conn.execute("DELETE FROM ink_use WHERE id = ?1", [id])?;
            return Ok(());
        };
        self.conn.execute("UPDATE ink_use SET hold = 0 WHERE id = ?1", [id])?;
        let of_month = if count { self.ink_of(account)?.month_left } else { i64::MAX };
        let bought = (t.cost - of_month).max(0);
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE ink_use SET provider = ?2, tokens_in = ?3, cached = ?4, tokens_out = ?5, cost = ?6, bought = ?7 WHERE id = ?1",
            params![id, t.provider, t.tokens_in, t.cached, t.tokens_out, t.cost, bought],
        )?;
        if bought > 0 {
            tx.execute("UPDATE ink_left SET micros = MAX(0, micros - ?2) WHERE account_id = ?1", params![account.to_string(), bought])?;
        }
        Ok(tx.commit()?)
    }

    /// Ink that was paid. `false`: it was here already.
    pub(crate) fn buy_ink(&self, account: Uuid, plan: &str, drops: u32, cents: i64, payment: &str) -> Result<bool> {
        let micros = i64::from(drops) * DROP;
        let new = self.conn.execute(
            "INSERT OR IGNORE INTO ink_orders(payment, account_id, plan, micros, cents, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![payment, account.to_string(), plan, micros, cents, now_ms()],
        )? > 0;
        if new {
            self.conn.execute("INSERT INTO ink_left(account_id, micros) VALUES (?1, ?2) ON CONFLICT(account_id) DO UPDATE SET micros = micros + excluded.micros", params![account.to_string(), micros])?;
        }
        Ok(new)
    }

    /// Its money went back: so does what is left of its ink.
    pub(crate) fn refund_ink(&self, payment: &str) -> Result<bool> {
        let found: Option<(String, i64)> = self.conn.query_row("SELECT account_id, micros FROM ink_orders WHERE payment = ?1 AND refunded_at IS NULL", [payment], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let Some((account, micros)) = found else { return Ok(false) };
        self.conn.execute("UPDATE ink_orders SET refunded_at = ?2 WHERE payment = ?1", params![payment, now_ms()])?;
        self.conn.execute("UPDATE ink_left SET micros = MAX(0, micros - ?2) WHERE account_id = ?1", params![account, micros])?;
        Ok(true)
    }

    pub(crate) fn tidy_ink(&self) -> Result<()> {
        let now = now_ms();
        self.conn.execute("DELETE FROM ink_use WHERE (hold > 0 AND at < ?1) OR at < ?2", [now - STUCK_MS, now - KEEP_MS])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> (tempfile::TempDir, Db, Uuid) {
        let d = tempfile::tempdir().unwrap();
        let db = Db::open(&d.path().join("x.db")).unwrap();
        let a = db.account_for_email("a@example.test").unwrap().0;
        (d, db, a)
    }

    fn drops(db: &Db, n: u32) {
        let mut p = db.plan("free").unwrap().unwrap();
        p.drops = n;
        db.set_draft("free", Some(&p)).unwrap();
        db.publish_plans().unwrap();
    }

    fn ask(db: &mut Db, a: Uuid, id: u8, hold: i64, cost: Option<i64>) {
        assert!(db.ink_begin(&[id], a, "fast", "m", hold).unwrap());
        let t = cost.map(|cost| Took { provider: "m".into(), cost, ..Default::default() });
        db.ink_end(&[id], a, t.as_ref(), true).unwrap();
    }

    #[test]
    fn the_month_is_used_first_and_what_is_bought_stays() {
        let (_d, mut db, a) = db();
        let left = |db: &Db| db.ink_of(a).map(|i| (i.month_left, i.bought)).unwrap();
        assert_eq!(left(&db), (0, 0));
        drops(&db, 5);
        assert!(db.buy_ink(a, "pack", 10, 499, "pi_1").unwrap() && !db.buy_ink(a, "pack", 10, 499, "pi_1").unwrap());
        assert_eq!(left(&db), (5000, 10_000));
        // While it is being written, the most it may cost is taken out.
        assert!(db.ink_begin(&[9], a, "fast", "m", 7000).unwrap() && !db.ink_begin(&[9], a, "fast", "m", 1).unwrap());
        assert_eq!(left(&db), (0, 8000));
        db.ink_end(&[9], a, None, true).unwrap();
        assert_eq!(left(&db), (5000, 10_000));
        ask(&mut db, a, 1, 4000, Some(3000));
        assert_eq!(left(&db), (2000, 10_000));
        ask(&mut db, a, 2, 6000, Some(5000));
        assert_eq!(left(&db), (0, 7000));
        // Another month: the plan's comes back, and what was bought is as it was.
        db.conn.execute("UPDATE ink_use SET at = at - ?1", [40 * DAY_MS]).unwrap();
        assert_eq!(left(&db), (5000, 7000));
        assert!(db.refund_ink("pi_1").unwrap() && !db.refund_ink("pi_1").unwrap());
        assert_eq!(left(&db), (5000, 0));
        // One that never ended gives its ink back.
        db.ink_begin(&[3], a, "fast", "m", 2000).unwrap();
        db.conn.execute("UPDATE ink_use SET at = at - ?1 WHERE hold > 0", [STUCK_MS + 1]).unwrap();
        db.tidy_ink().unwrap();
        assert_eq!(left(&db), (5000, 0));
    }

    #[test]
    fn months_and_costs() {
        let day = |d: i64| d * DAY_MS;
        assert_eq!(month_of(0), (0, day(31)));
        // 2028-02-29 and 2026-12-31.
        assert_eq!(month_of(day(21_243) + 5), (day(21_215), day(21_244)));
        assert_eq!(month_of(day(20_818)), (day(20_788), day(20_819)));
        let r = Route { price_in: 140_000, price_cached: Some(14_000), price_out: 560_000, ..Default::default() };
        // The simple question of docs/QUILL_CLOUD.md: about a drop.
        assert_eq!(r.cost(6000, 0, 500), 1120);
        assert_eq!(r.cost(6000, 6000, 500), 364);
        assert_eq!(r.cost(1, 0, 0), 1);
        assert_eq!(Route::default().cost(1000, 0, 1000), 0);
    }

    #[test]
    fn a_copy_of_the_database_has_no_keys() {
        let d = tempfile::tempdir().unwrap();
        let of = |n: &str| SetupKey::load_or_create(&d.path().join(n)).unwrap();
        let (mine, other) = (of("a"), of("b"));
        let k = Key::new(&mine, "p", "something-long-1234");
        assert_eq!(k.end, "1234");
        assert!(!serde_json::to_string(&k).unwrap().contains("something"));
        assert_eq!(k.open(&mine, "p").unwrap().as_str(), "something-long-1234");
        assert!(k.open(&mine, "q").is_none() && k.open(&other, "p").is_none());
    }
}
