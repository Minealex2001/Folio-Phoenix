//! What the server keeps of payments: prices and their past, discounts, who pays what, and licences. Never a card, an
//! address or an invoice: those are Stripe's.

use anyhow::Result;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::PaidPlan;
use folio_cloud_proto::crypto::{hex, random};
use rusqlite::{OptionalExtension as _, Row, params};
use serde::Serialize;

use super::offers::{Discount, Every, Price};
use crate::admin::db::DAY_MS;
use crate::db::{Db, now_ms, uuid_of};
use crate::plans::Plan;

/// After a plan ends, what it kept of history stays this long: a card that expired costs nobody their versions.
const GRACE_MS: i64 = 30 * DAY_MS;

/// `prices.until_ms` NULL: on sale. `subscriptions.renews`: the end of what is paid; `ends`: it stops, or stopped, then;
/// `cut`: why this server asked for it to stop (`student`, `leaving`), and may take it back. `students.until` NULL: its
/// school waits for the administrator. `schools.ok` NULL: nobody has said yet.
pub(crate) const SCHEMA_16: &str = "
CREATE TABLE prices (id TEXT PRIMARY KEY, plan TEXT NOT NULL, every TEXT NOT NULL, cents INTEGER NOT NULL, from_ms INTEGER NOT NULL, until_ms INTEGER, stripe TEXT UNIQUE);
CREATE INDEX prices_plan ON prices(plan, every);
CREATE TABLE discounts (id TEXT PRIMARY KEY, made_at INTEGER NOT NULL, body TEXT NOT NULL);
CREATE TABLE discount_uses (discount TEXT, account_id TEXT, at INTEGER NOT NULL, PRIMARY KEY (discount, account_id)) WITHOUT ROWID;
CREATE TABLE customers (account_id TEXT PRIMARY KEY, stripe TEXT NOT NULL UNIQUE);
CREATE TABLE checkouts (
  stripe TEXT PRIMARY KEY, account_id TEXT NOT NULL, idem TEXT NOT NULL, asked TEXT NOT NULL, url TEXT NOT NULL,
  discount TEXT, plan INTEGER NOT NULL, at INTEGER NOT NULL, expires INTEGER NOT NULL, done_at INTEGER
);
CREATE INDEX checkouts_account ON checkouts(account_id);
CREATE TABLE subscriptions (
  id TEXT PRIMARY KEY, account_id TEXT NOT NULL, plan TEXT NOT NULL, every TEXT NOT NULL, seats INTEGER, status TEXT NOT NULL,
  cents INTEGER NOT NULL, next_cents INTEGER NOT NULL, discount TEXT, started INTEGER NOT NULL, renews INTEGER NOT NULL, ends INTEGER,
  cut TEXT, seen_at INTEGER NOT NULL
);
CREATE INDEX subscriptions_account ON subscriptions(account_id);
CREATE TABLE licenses (
  id TEXT PRIMARY KEY, account_id TEXT NOT NULL, plan TEXT NOT NULL, major INTEGER NOT NULL, max_editors INTEGER, cents INTEGER NOT NULL,
  payment TEXT NOT NULL UNIQUE, bought_at INTEGER NOT NULL, refunded_at INTEGER
);
CREATE INDEX licenses_account ON licenses(account_id);
CREATE TABLE students (account_id TEXT PRIMARY KEY, email TEXT NOT NULL, domain TEXT NOT NULL, until INTEGER, at INTEGER NOT NULL);
CREATE TABLE student_codes (account_id TEXT PRIMARY KEY, email TEXT NOT NULL, hash BLOB NOT NULL, until INTEGER NOT NULL, tries INTEGER NOT NULL);
CREATE TABLE schools (domain TEXT PRIMARY KEY, ok INTEGER, at INTEGER NOT NULL);
CREATE TABLE billing_ends (subscription TEXT PRIMARY KEY);
";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Active,
    PastDue,
    /// It goes on until its end.
    Cancelled,
    Ended,
}

impl Status {
    fn text(self) -> &'static str {
        match self {
            Status::Active => "active",
            Status::PastDue => "past_due",
            Status::Cancelled => "cancelled",
            Status::Ended => "ended",
        }
    }

    fn parse(s: &str) -> Status {
        [Status::Active, Status::PastDue, Status::Cancelled].into_iter().find(|x| x.text() == s).unwrap_or(Status::Ended)
    }
}

/// Somebody's subscription, as Stripe last said it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Sub {
    #[serde(skip)]
    pub id: String,
    pub account: Uuid,
    pub plan: String,
    pub every: Every,
    /// Who edits, in a plan for teams.
    pub seats: Option<u32>,
    pub status: Status,
    /// What is paid each time, by seat, without discounts; and the next time, with the one it has.
    pub cents: i64,
    pub next_cents: i64,
    pub discount: Option<String>,
    pub started: i64,
    pub renews: i64,
    pub ends: Option<i64>,
    #[serde(skip)]
    pub cut: Option<String>,
}

const SUB: &str = "id, account_id, plan, every, seats, status, cents, next_cents, discount, started, renews, ends, cut";

fn sub(r: &Row<'_>) -> rusqlite::Result<Sub> {
    Ok(Sub {
        id: r.get(0)?,
        account: uuid_of(r.get(1)?)?,
        plan: r.get(2)?,
        every: Every::parse(&r.get::<_, String>(3)?).unwrap_or(Every::Year),
        seats: r.get(4)?,
        status: Status::parse(&r.get::<_, String>(5)?),
        cents: r.get(6)?,
        next_cents: r.get(7)?,
        discount: r.get(8)?,
        started: r.get(9)?,
        renews: r.get(10)?,
        ends: r.get(11)?,
        cut: r.get(12)?,
    })
}

fn price(r: &Row<'_>) -> rusqlite::Result<Price> {
    Ok(Price { id: r.get(0)?, plan: r.get(1)?, every: Every::parse(&r.get::<_, String>(2)?).unwrap_or(Every::Year), cents: r.get(3)?, from: r.get(4)?, until: r.get(5)?, stripe: r.get(6)? })
}

#[derive(Clone, Debug, Serialize)]
pub struct License {
    pub id: Uuid,
    pub account: Uuid,
    pub plan: String,
    pub major: u32,
    pub max_editors: Option<u32>,
    pub cents: i64,
    pub bought: i64,
    pub refunded: Option<i64>,
    /// The server it is in, by its own number, and what it is called.
    #[serde(skip)]
    pub install: Option<String>,
    pub server: Option<String>,
    pub active: Option<i64>,
    pub seen: Option<i64>,
    /// It is not asked about any more.
    pub fixed: Option<i64>,
    /// Let go, until it is put in another.
    pub released: Option<i64>,
    /// Whoever bought it says that its server is broken, and wants it for another.
    pub move_asked: Option<i64>,
}

/// A payment begun: Stripe's id, its address, and until when.
#[derive(Clone, Debug)]
pub struct Checkout {
    pub stripe: String,
    pub url: String,
    pub expires: i64,
    pub asked: String,
}

pub(crate) fn short_id() -> String {
    hex(&random::<8>()[..])
}

impl Db {
    // -------------------------------------------------------------- prices

    /// Every price there has been, the oldest first.
    pub fn prices(&self) -> Result<Vec<Price>> {
        let mut st = self.conn.prepare_cached("SELECT id, plan, every, cents, from_ms, until_ms, stripe FROM prices ORDER BY from_ms, id")?;
        Ok(st.query_map([], price)?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn price(&self, id: &str) -> Result<Option<Price>> {
        Ok(self.prices()?.into_iter().find(|p| p.id == id))
    }

    pub fn price_of_stripe(&self, id: &str) -> Result<Option<Price>> {
        Ok(self.prices()?.into_iter().find(|p| p.stripe.as_deref() == Some(id)))
    }

    pub fn set_price_stripe(&self, id: &str, stripe: &str) -> Result<()> {
        self.conn.execute("UPDATE prices SET stripe = ?2 WHERE id = ?1", [id, stripe])?;
        Ok(())
    }

    /// What the plans published say is on sale from now on. A price that changes is another one: who pays the old goes on.
    pub fn put_prices(&self, now: i64) -> Result<()> {
        let all = self.prices()?;
        let plans = self.plans()?;
        for p in all.iter().filter(|p| p.until.is_none()) {
            let wanted = plans.iter().find(|r| r.id == p.plan).and_then(|r| r.published.as_ref()).and_then(|x| x.price(p.every));
            if wanted != Some(p.cents) {
                self.conn.execute("UPDATE prices SET until_ms = ?2 WHERE id = ?1", params![p.id, now])?;
            }
        }
        for r in &plans {
            let Some(plan) = &r.published else { continue };
            for every in [Every::Month, Every::Year, Every::Once] {
                let Some(cents) = plan.price(every) else { continue };
                if !all.iter().any(|p| p.until.is_none() && p.plan == r.id && p.every == every && p.cents == cents) {
                    self.conn.execute("INSERT INTO prices(id, plan, every, cents, from_ms) VALUES (?1, ?2, ?3, ?4, ?5)", params![short_id(), r.id, every.text(), cents, now])?;
                }
            }
        }
        Ok(())
    }

    // -------------------------------------------------------------- discounts

    /// All of them, the last first, with their uses.
    pub fn discounts(&self) -> Result<Vec<(String, Discount)>> {
        let mut st = self.conn.prepare_cached("SELECT id, body, (SELECT COUNT(*) FROM discount_uses u WHERE u.discount = d.id) FROM discounts d ORDER BY made_at DESC, id")?;
        let rows: Vec<(String, String, u32)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        rows.into_iter().map(|(id, b, uses)| Ok((id, Discount { uses, ..serde_json::from_str(&b)? }))).collect()
    }

    /// Those `account` may still have: each one once, and no more are promised than there are.
    pub fn discounts_for(&self, account: Option<Uuid>, now: i64) -> Result<Vec<(String, Discount)>> {
        let mut out = self.discounts()?;
        let who = account.map(|a| a.to_string()).unwrap_or_default();
        let mut spent = self.conn.prepare_cached("SELECT EXISTS(SELECT 1 FROM discount_uses WHERE discount = ?1 AND account_id = ?2)")?;
        let mut coming = self.conn.prepare_cached("SELECT COUNT(*) FROM checkouts WHERE discount = ?1 AND account_id <> ?2 AND done_at IS NULL AND expires > ?3")?;
        let mut err = None;
        out.retain(|(id, d)| {
            let mut fits = || -> Result<bool> {
                if account.is_some() && spent.query_row([id, &who], |r| r.get(0))? {
                    return Ok(false);
                }
                let waiting: u32 = if d.max.is_some() { coming.query_row(params![id, who, now], |r| r.get(0))? } else { 0 };
                Ok(d.max.is_none_or(|m| d.uses + waiting < m))
            };
            fits().unwrap_or_else(|e| {
                err = Some(e);
                false
            })
        });
        err.map_or(Ok(out), Err)
    }

    pub fn put_discount(&self, id: &str, d: &Discount) -> Result<()> {
        self.conn.execute(
            "INSERT INTO discounts(id, made_at, body) VALUES (?1, ?2, ?3) ON CONFLICT(id) DO UPDATE SET body = excluded.body",
            params![id, now_ms(), serde_json::to_string(&Discount { uses: 0, ..d.clone() })?],
        )?;
        Ok(())
    }

    pub fn delete_discount(&self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM discounts WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Whether somebody has it, or is about to.
    pub fn discount_held(&self, id: &str) -> Result<bool> {
        Ok(self.conn.query_row("SELECT EXISTS(SELECT 1 FROM discount_uses WHERE discount = ?1) OR EXISTS(SELECT 1 FROM checkouts WHERE discount = ?1)", [id], |r| r.get(0))?)
    }

    /// `account` paid with it.
    pub fn use_discount(&self, id: &str, account: Uuid) -> Result<()> {
        let now = now_ms();
        let n = self.conn.execute("INSERT OR IGNORE INTO discount_uses(discount, account_id, at) VALUES (?1, ?2, ?3)", params![id, account.to_string(), now])?;
        if let Some((_, mut d)) = self.discounts()?.into_iter().find(|(i, d)| n > 0 && i == id && d.gone.is_none() && d.max.is_some_and(|m| d.uses >= m)) {
            d.gone = Some(now);
            self.put_discount(id, &d)?;
        }
        Ok(())
    }

    // -------------------------------------------------------------- who pays

    pub fn customer(&self, account: Uuid) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT stripe FROM customers WHERE account_id = ?1", [account.to_string()], |r| r.get(0)).optional()?)
    }

    pub fn set_customer(&self, account: Uuid, stripe: &str) -> Result<()> {
        self.conn.execute("INSERT OR REPLACE INTO customers(account_id, stripe) VALUES (?1, ?2)", params![account.to_string(), stripe])?;
        Ok(())
    }

    pub fn account_of_customer(&self, stripe: &str) -> Result<Option<Uuid>> {
        Ok(self.conn.query_row("SELECT account_id FROM customers WHERE stripe = ?1", [stripe], |r| uuid_of(r.get(0)?)).optional()?)
    }

    /// What Stripe says of a subscription, over what was known. The one of an account that is gone is asked to end.
    pub fn put_sub(&self, s: &Sub) -> Result<()> {
        self.conn.execute(
            "INSERT INTO subscriptions(id, account_id, plan, every, seats, status, cents, next_cents, discount, started, renews, ends, seen_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(id) DO UPDATE SET plan = excluded.plan, every = excluded.every, seats = excluded.seats, status = excluded.status, cents = excluded.cents,
               next_cents = excluded.next_cents, discount = excluded.discount, renews = excluded.renews, ends = excluded.ends, seen_at = excluded.seen_at,
               cut = CASE WHEN excluded.status = 'cancelled' THEN cut END",
            params![s.id, s.account.to_string(), s.plan, s.every.text(), s.seats, s.status.text(), s.cents, s.next_cents, s.discount, s.started, s.renews, s.ends, now_ms()],
        )?;
        if s.status != Status::Ended && self.email_of(s.account)?.is_none_or(|e| e.starts_with("deleted:")) {
            self.end_sub(&s.id)?;
        }
        Ok(())
    }

    pub fn sub(&self, id: &str) -> Result<Option<Sub>> {
        Ok(self.conn.query_row(&format!("SELECT {SUB} FROM subscriptions WHERE id = ?1"), [id], sub).optional()?)
    }

    /// What `account` pays now.
    pub fn sub_of(&self, account: Uuid) -> Result<Option<Sub>> {
        // «cancelled» until its day, also if nobody has said yet that it came.
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {SUB} FROM subscriptions WHERE account_id = ?1 AND status <> 'ended' AND (status <> 'cancelled' OR ends IS NULL OR ends > ?2) ORDER BY started DESC, id LIMIT 1"
        ))?;
        Ok(st.query_row(params![account.to_string(), now_ms()], sub).optional()?)
    }

    /// Every one, the last first.
    /// What its owner's Folio says of it. One given by hand is not paid.
    pub fn paid_plan(&self, account: Uuid) -> Result<Option<PaidPlan>> {
        Ok(self.paying(account)?.map(|s| PaidPlan { renews_ms: s.renews, ends_ms: (s.status == Status::Cancelled).then_some(s.ends).flatten(), late: s.status == Status::PastDue }))
    }

    /// How many may edit in the team it pays; `None`: the plan does not count them.
    pub fn seats_of(&self, account: Uuid) -> Result<Option<u32>> {
        Ok(self.paying(account)?.and_then(|s| s.seats))
    }

    /// Its subscription, if that is what its plan comes from.
    fn paying(&self, account: Uuid) -> Result<Option<Sub>> {
        let given = self.grant_of(account)?.is_some_and(|(_, until)| until.is_none_or(|u| u > now_ms()));
        if given { Ok(None) } else { self.sub_of(account) }
    }

    pub fn subs(&self) -> Result<Vec<Sub>> {
        let mut st = self.conn.prepare(&format!("SELECT {SUB} FROM subscriptions ORDER BY started DESC, id"))?;
        Ok(st.query_map([], sub)?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_cut(&self, id: &str, why: Option<&str>) -> Result<()> {
        self.conn.execute("UPDATE subscriptions SET cut = ?2 WHERE id = ?1", params![id, why])?;
        Ok(())
    }

    /// Those nobody has asked Stripe about since `at`.
    pub fn subs_seen_before(&self, at: i64) -> Result<Vec<String>> {
        let mut st = self.conn.prepare("SELECT id FROM subscriptions WHERE status <> 'ended' AND (seen_at < ?1 OR renews < ?2) ORDER BY seen_at LIMIT 500")?;
        Ok(st.query_map([at, now_ms()], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    /// Ended at once, and Stripe is told as soon as it answers.
    pub fn end_sub(&self, id: &str) -> Result<()> {
        self.conn.execute("INSERT OR IGNORE INTO billing_ends(subscription) VALUES (?1)", [id])?;
        Ok(())
    }

    pub fn subs_to_end(&self) -> Result<Vec<String>> {
        let mut st = self.conn.prepare("SELECT subscription FROM billing_ends")?;
        Ok(st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn sub_was_ended(&self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM billing_ends WHERE subscription = ?1", [id])?;
        Ok(())
    }

    /// The longest history of the plans `account` had until lately: nothing is pruned the day a plan ends.
    pub fn history_until_lately(&self, account: Uuid) -> Result<u32> {
        let since = now_ms() - GRACE_MS;
        let mut st = self.conn.prepare_cached(
            "SELECT plan FROM subscriptions WHERE account_id = ?1 AND COALESCE(ends, 0) > ?2 UNION SELECT plan FROM plan_grants WHERE account_id = ?1 AND until > ?2",
        )?;
        let had: Vec<String> = st.query_map(params![account.to_string(), since], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let mut days = 0;
        for p in had {
            days = days.max(self.plan(&p)?.map_or(0, |p: Plan| p.history_days));
        }
        Ok(days)
    }

    // -------------------------------------------------------------- payments begun

    #[allow(clippy::too_many_arguments)]
    pub fn put_checkout(&self, account: Uuid, idem: &str, asked: &str, stripe: &str, url: &str, discount: Option<&str>, plan: bool, expires: i64) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO checkouts(stripe, account_id, idem, asked, url, discount, plan, at, expires) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![stripe, account.to_string(), idem, asked, url, discount, plan, now_ms(), expires],
        )?;
        Ok(())
    }

    /// The one already made of the same request.
    pub fn checkout_again(&self, account: Uuid, idem: &str) -> Result<Option<Checkout>> {
        Ok(self
            .conn
            .query_row("SELECT stripe, url, expires, asked FROM checkouts WHERE account_id = ?1 AND idem = ?2", [&account.to_string(), idem], |r| {
                Ok(Checkout { stripe: r.get(0)?, url: r.get(1)?, expires: r.get(2)?, asked: r.get(3)? })
            })
            .optional()?)
    }

    /// Payments of a plan `account` has open: only one may end in a subscription.
    pub fn open_checkouts(&self, account: Option<Uuid>, before: i64) -> Result<Vec<String>> {
        let mut st = self.conn.prepare("SELECT stripe FROM checkouts WHERE done_at IS NULL AND at < ?2 AND (?1 IS NULL OR (account_id = ?1 AND plan = 1)) ORDER BY at LIMIT 200")?;
        Ok(st.query_map(params![account.map(|a| a.to_string()), before], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn checkout_done(&self, stripe: &str) -> Result<()> {
        self.conn.execute("UPDATE checkouts SET done_at = COALESCE(done_at, ?2) WHERE stripe = ?1", params![stripe, now_ms()])?;
        Ok(())
    }

    /// Nobody asks again for one this old.
    pub fn forget_checkouts(&self) -> Result<()> {
        self.conn.execute("DELETE FROM checkouts WHERE done_at IS NOT NULL AND at < ?1", [now_ms() - 7 * DAY_MS])?;
        self.conn.execute("DELETE FROM student_codes WHERE until < ?1", [now_ms()])?;
        Ok(())
    }

    // -------------------------------------------------------------- licences

    /// One was paid. Said twice, it is one.
    pub fn put_license(&self, account: Uuid, plan: &str, major: u32, max_editors: Option<u32>, cents: i64, payment: &str) -> Result<bool> {
        Ok(self.conn.execute(
            "INSERT OR IGNORE INTO licenses(id, account_id, plan, major, max_editors, cents, payment, bought_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![Uuid::new_v4().to_string(), account.to_string(), plan, major, max_editors, cents, payment, now_ms()],
        )? > 0)
    }

    pub fn licenses(&self, account: Option<Uuid>) -> Result<Vec<License>> {
        let mut st = self.conn.prepare("SELECT id, account_id, plan, major, max_editors, cents, bought_at, refunded_at, install, server, active_at, seen_at, fixed_at, released_at, move_asked FROM licenses WHERE ?1 IS NULL OR account_id = ?1 ORDER BY bought_at DESC, id")?;
        let rows = st.query_map([account.map(|a| a.to_string())], |r| {
            Ok(License { id: uuid_of(r.get(0)?)?, account: uuid_of(r.get(1)?)?, plan: r.get(2)?, major: r.get(3)?, max_editors: r.get(4)?, cents: r.get(5)?, bought: r.get(6)?, refunded: r.get(7)?, install: r.get(8)?, server: r.get(9)?, active: r.get(10)?, seen: r.get(11)?, fixed: r.get(12)?, released: r.get(13)?, move_asked: r.get(14)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The payment was given back, whole.
    pub fn refund_license(&self, payment: &str) -> Result<bool> {
        Ok(self.conn.execute("UPDATE licenses SET refunded_at = ?2 WHERE payment = ?1 AND refunded_at IS NULL", params![payment, now_ms()])? > 0)
    }

    /// Another Stripe account: nothing of the last one is in it.
    pub fn forget_stripe(&self) -> Result<()> {
        self.conn.execute_batch("UPDATE prices SET stripe = NULL; DELETE FROM customers; DELETE FROM checkouts; DELETE FROM billing_ends; DELETE FROM settings WHERE key = 'billing_portals';")?;
        Ok(())
    }
}
