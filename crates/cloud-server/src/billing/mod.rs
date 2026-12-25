//! Plans and licences that are paid (C9; docs/FOLIO_CLOUD_WEB.md, 5 and 6; docs/FOLIO_CLOUD_PANEL.md). Only on Folio's own
//! server: one of somebody's own sells nothing.
//!
//! | | |
//! |---|---|
//! | `offers.rs` | discounts: which one wins and what may be announced |
//! | `store.rs` | what the server keeps |
//! | `stripe.rs`, `fake.rs` | who charges, and a pretend one for `--dev` |
//! | `web.rs` | what the website asks |
//! | `student.rs` | who is a student |
//! | `panel.rs` | what the administrator does |
//!
//! **A notice only says that something changed.** What it is, is read from Stripe again: a notice may come late, twice or in
//! another order. [`tick`] reads what no notice came for.

pub(crate) mod fake;
pub mod offers;
pub(crate) mod panel;
pub(crate) mod store;
pub(crate) mod stripe;
pub(crate) mod student;
pub(crate) mod web;

use std::sync::{Arc, MutexGuard};

use anyhow::{Context as _, Result};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use folio_cloud_proto::Uuid;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::App;
use crate::admin::db::DAY_MS;
use crate::db::{Db, now_ms};
use crate::http::{Res, plain};
use crate::mail::Mail;
use offers::{Discount, Every, Price};
use store::{Status, Sub};
use stripe::{Form, Stripe, is_id, refused};

/// How a payment is set up; one JSON value. Its secrets never leave the server, not even to the panel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    /// Things can be bought.
    pub on: bool,
    pub key: String,
    /// The secret of the notices, and Stripe's id of who sends them.
    pub hook: String,
    pub hook_id: String,
    /// Stripe is the seller (Managed Payments), not whoever owns the account.
    pub managed: bool,
    /// Where Folio sends people to see the plans.
    pub page: String,
    /// Whose Stripe it is, and whether its money is real.
    pub account: String,
}

impl Default for Setup {
    fn default() -> Setup {
        Setup { on: false, key: String::new(), hook: String::new(), hook_id: String::new(), managed: true, page: String::new(), account: String::new() }
    }
}

const KEY: &str = "billing";
/// The settings of Stripe's page of one's plan, by what they offer.
const PORTALS: &str = "billing_portals";
/// How long somebody has to pay. Stripe takes from half an hour to a day.
const OPEN_MS: i64 = 3600 * 1000;
/// Without a notice for this long, Stripe is asked.
const STALE_MS: i64 = DAY_MS;
/// How long before its renewal a student's plan is stopped if nobody proved to be one again.
const STUDENT_MS: i64 = 30 * DAY_MS;

impl Db {
    pub fn billing(&self) -> Result<Setup> {
        Ok(self.setting(KEY)?.map(|s| serde_json::from_str(&s)).transpose()?.unwrap_or_default())
    }

    pub fn set_billing(&self, s: &Setup) -> Result<()> {
        self.set_setting(KEY, &serde_json::to_string(s)?)
    }
}

/// Who charges.
#[derive(Clone)]
pub(crate) struct Till {
    pub stripe: Stripe,
    pub managed: bool,
    /// New things can be bought; what is already paid is looked after anyway.
    pub on: bool,
    pub page: String,
}

pub(crate) fn lock(app: &App) -> MutexGuard<'_, Db> {
    app.db.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn till(app: &App, db: &Db) -> Result<Option<Till>> {
    if app.is_own() {
        return Ok(None);
    }
    let kept = db.setting(KEY)?.is_some();
    let s = db.billing()?;
    let stripe = match (&app.fake, s.key.is_empty()) {
        (_, false) => Stripe::Real { base: stripe::BASE.into(), key: s.key },
        (Some(f), true) => Stripe::Fake(f.clone()),
        (None, true) => return Ok(None),
    };
    Ok(Some(Till { on: s.on || (!kept && app.fake.is_some()), stripe, managed: s.managed, page: s.page }))
}

/// Where Folio sends people to change their plan: nowhere if nothing is for sale.
pub(crate) fn page(app: &App, db: &Db) -> Result<Option<String>> {
    Ok(till(app, db)?.filter(|t| t.on && !t.page.is_empty()).map(|t| t.page))
}

// ------------------------------------------------------------------ what is made in Stripe

/// The price as Stripe has it, made the first time somebody wants it.
fn price_there(app: &App, t: &Till, p: &Price) -> Result<String> {
    if let Some(s) = &p.stripe {
        return Ok(s.clone());
    }
    let plan = lock(app).plan(&p.plan)?.context("a price without its plan")?;
    let product = format!("folio_{}", p.plan);
    // What it is, for the taxes. https://docs.stripe.com/tax/tax-codes : software as a service and downloaded software,
    // each for people or for companies.
    let code = match (&plan.license, plan.team) {
        (Some(_), _) => "txcd_10202003",
        (None, true) => "txcd_10103001",
        (None, false) => "txcd_10103000",
    };
    let name = format!("Folio · {}", plan.name.es);
    t.stripe.make("/v1/products", Form::default().set("id", &product).set("name", &name).set("tax_code", code))?;
    let _ = t.stripe.post(&format!("/v1/products/{product}"), Form::default().set("name", &name), None);
    let f = Form::default().set("product", &product).set("currency", "eur").set("unit_amount", p.cents).set("tax_behavior", "inclusive").set("metadata[price]", &p.id);
    let f = if p.every == Every::Once { f } else { f.set("recurring[interval]", p.every.text()) };
    let v = t.stripe.post("/v1/prices", f, Some(&format!("folio-price-{}", p.id)))?;
    let id = v["id"].as_str().filter(|i| is_id(i)).context("Stripe gave a price without an id")?.to_string();
    lock(app).set_price_stripe(&p.id, &id)?;
    Ok(id)
}

/// The coupon of a discount on `seats` of a price. Its id says what it takes off: a discount edited later is another one.
fn coupon_there(t: &Till, id: &str, d: &Discount, p: &Price, seats: u32) -> Result<String> {
    let lasts = d.lasts(p.every);
    let what = d.percent.map_or_else(|| format!("a{}", (p.cents - d.cut(p.cents)) * i64::from(seats)), |n| format!("p{n}"));
    let coupon = format!("folio_{id}_{}_{what}_{}", p.every.text(), lasts.map_or("all".into(), |n| n.to_string()));
    let f = Form::default().set("id", &coupon).set("name", d.name.chars().take(40).collect::<String>());
    let f = match d.percent {
        Some(n) => f.set("percent_off", n),
        None => f.set("amount_off", (p.cents - d.cut(p.cents)) * i64::from(seats)).set("currency", "eur"),
    };
    let f = match lasts {
        None => f.set("duration", "forever"),
        Some(1) => f.set("duration", "once"),
        // A year's payment falls on its first day: a month less keeps the one after out.
        Some(n) => f.set("duration", "repeating").set("duration_in_months", if p.every == Every::Year { n * 12 - 1 } else { n }),
    };
    t.stripe.make("/v1/coupons", f)?;
    Ok(coupon)
}

fn customer_there(app: &App, t: &Till, account: Uuid) -> Result<String> {
    let (known, email, lang) = {
        let db = lock(app);
        let email = db.email_of(account)?.context("an account that is gone")?;
        let lang = db.lang_of(&email)?;
        (db.customer(account)?, email, lang)
    };
    if let Some(c) = known {
        return Ok(c);
    }
    let f = Form::default().set("email", email).set("metadata[account]", account).maybe("preferred_locales[0]", lang.map(|l| l.code()));
    let v = t.stripe.post("/v1/customers", f, Some(&format!("folio-customer-{account}")))?;
    let id = v["id"].as_str().filter(|i| is_id(i)).context("Stripe gave a customer without an id")?.to_string();
    lock(app).set_customer(account, &id)?;
    Ok(id)
}

// ------------------------------------------------------------------ what is read from Stripe

fn text<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v[k].as_str().filter(|s| !s.is_empty())
}

/// Ask how a subscription is, and keep it. `Ok(false)`: it is not one of Folio's.
pub(crate) fn read_sub(app: &App, t: &Till, id: &str) -> Result<bool> {
    anyhow::ensure!(is_id(id), "not a subscription's id");
    let v = match t.stripe.get(&format!("/v1/subscriptions/{id}?expand[]=discounts")) {
        Ok(v) => v,
        Err(e) if refused(&e).is_some_and(|r| r.code == "resource_missing") => {
            let db = lock(app);
            if let Some(s) = db.sub(id)? {
                db.put_sub(&Sub { status: Status::Ended, ends: s.ends.or(Some(now_ms())), ..s })?;
            }
            return Ok(false);
        }
        Err(e) => return Err(e),
    };
    let item = &v["items"]["data"][0];
    let db = lock(app);
    let known = db.sub(id)?;
    let account = match v["metadata"]["account"].as_str().and_then(|a| a.parse().ok()) {
        Some(a) => Some(a),
        None => text(&v, "customer").map(|c| db.account_of_customer(c)).transpose()?.flatten().or(known.as_ref().map(|s| s.account)),
    };
    let price = item["price"]["id"].as_str().map(|p| db.price_of_stripe(p)).transpose()?.flatten();
    let (Some(account), Some(price)) = (account, price) else { return Ok(false) };
    let end = item["current_period_end"].as_i64().unwrap_or(0) * 1000;
    let stop = v["cancel_at"].as_i64().map(|s| s * 1000);
    let status = match v["status"].as_str().unwrap_or_default() {
        "active" | "trialing" if stop.is_some() || v["cancel_at_period_end"] == true => Status::Cancelled,
        "active" | "trialing" => Status::Active,
        "past_due" => Status::PastDue,
        // Its first payment has not come: nothing was bought yet.
        "incomplete" => return Ok(true),
        "incomplete_expired" if known.is_none() => return Ok(true),
        _ => Status::Ended,
    };
    let team = db.plan(&price.plan)?.is_some_and(|p| p.team);
    let seats = item["quantity"].as_i64().unwrap_or(1).clamp(1, 1_000_000) as u32;
    let d = &v["discounts"][0];
    // A discount that will still be there on the day of the renewal.
    let lasting = (d["end"].as_i64().is_none_or(|e| e * 1000 > end)).then(|| d["source"]["coupon"].as_str()).flatten().and_then(|c| c.strip_prefix("folio_")?.split('_').next().map(str::to_string));
    let next = match &lasting {
        Some(id) => db.discounts()?.iter().find(|(i, _)| i == id).map_or(price.cents, |(_, d)| d.cut(price.cents)),
        None => price.cents,
    };
    let s = Sub {
        id: id.into(),
        account,
        plan: price.plan,
        every: price.every,
        seats: team.then_some(seats),
        status,
        cents: price.cents,
        next_cents: next,
        discount: lasting.or_else(|| v["metadata"]["discount"].as_str().map(str::to_string)),
        started: v["start_date"].as_i64().map_or_else(now_ms, |s| s * 1000),
        renews: end,
        ends: match status {
            Status::Cancelled => stop.or(Some(end)),
            Status::Ended => v["ended_at"].as_i64().map(|s| s * 1000).or(Some(now_ms())),
            _ => None,
        },
        cut: None,
    };
    let changed = known.as_ref().is_none_or(|k| (k.status, &k.plan, k.seats) != (s.status, &s.plan, s.seats));
    db.put_sub(&s)?;
    drop(db);
    if changed {
        folio_log::info("billing: a subscription changed", &[("account", folio_log::text(account.to_string())), ("status", folio_log::text(format!("{status:?}"))), ("seats", seats.into())]);
    }
    Ok(true)
}

/// Ask how a payment begun here went, and keep what was bought.
pub(crate) fn read_checkout(app: &App, t: &Till, id: &str) -> Result<()> {
    anyhow::ensure!(is_id(id), "not a payment's id");
    let v = match t.stripe.get(&format!("/v1/checkout/sessions/{id}")) {
        Ok(v) => v,
        Err(e) if refused(&e).is_some_and(|r| r.code == "resource_missing") => return lock(app).checkout_done(id),
        Err(e) => return Err(e),
    };
    let m = &v["metadata"];
    let Some(account) = m["account"].as_str().and_then(|a| a.parse::<Uuid>().ok()) else { return Ok(()) };
    match v["status"].as_str() {
        Some("complete") => {}
        Some("expired") => return lock(app).checkout_done(id),
        _ => return Ok(()),
    }
    if let Some(sub) = text(&v, "subscription") {
        read_sub(app, t, sub)?;
    } else {
        // A bank transfer or the like is not paid yet: another notice says when.
        if v["payment_status"] == "unpaid" {
            return Ok(());
        }
        let db = lock(app);
        let price = m["price"].as_str().map(|p| db.price(p)).transpose()?.flatten().context("a payment of a price nobody knows")?;
        let plan = db.plan(&price.plan)?.context("a payment of something that is not there")?;
        let cents = v["amount_total"].as_i64().unwrap_or(price.cents);
        // With everything off there is no payment to name: the page itself does.
        let payment = text(&v, "payment_intent").unwrap_or(id);
        let new = match (&plan.license, plan.pack) {
            (Some(l), _) => db.put_license(account, &price.plan, l.major, l.max_editors, cents, payment)?,
            (None, Some(n)) => db.buy_ink(account, &price.plan, n, cents, payment)?,
            _ => anyhow::bail!("a payment that is neither of a licence nor of ink"),
        };
        if new {
            folio_log::info(if plan.pack.is_some() { "billing: ink was bought" } else { "billing: a licence was bought" }, &[("account", folio_log::text(account.to_string()))]);
        }
    }
    let db = lock(app);
    if let Some(d) = m["discount"].as_str().filter(|d| !d.is_empty()) {
        db.use_discount(d, account)?;
    }
    db.checkout_done(id)
}

/// Something changed in Stripe.
pub(crate) fn heard(app: &App, kind: &str, object: &Value) -> Result<()> {
    let Some(t) = till(app, &lock(app))? else { return Ok(()) };
    let id = object["id"].as_str().unwrap_or_default();
    match kind {
        "checkout.session.completed" | "checkout.session.async_payment_succeeded" => read_checkout(app, &t, id),
        "customer.subscription.created" | "customer.subscription.updated" | "customer.subscription.deleted" => read_sub(app, &t, id).map(drop),
        // Only of what is paid once: who is given back a plan's money loses it when the plan ends. In part is not back.
        "charge.refunded" if object["refunded"] == true => returned(app, object),
        "charge.dispute.closed" if object["status"] == "lost" => returned(app, object),
        _ => Ok(()),
    }
}

fn returned(app: &App, object: &Value) -> Result<()> {
    if let Some(p) = text(object, "payment_intent") {
        let db = lock(app);
        if db.refund_license(p)? {
            folio_log::info("billing: a licence was given back", &[]);
        } else if db.refund_ink(p)? {
            folio_log::info("billing: ink was given back", &[]);
        }
    }
    Ok(())
}

/// Stripe's notices (`POST /billing/webhook/stripe`). Anything but a 2xx makes it try again, for three days.
pub async fn webhook(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    let secret = app.db(|db| db.billing()).await?.hook;
    let sign = headers.get("stripe-signature").and_then(|h| h.to_str().ok()).unwrap_or_default();
    if !stripe::signed(&secret, sign, &b, now_ms() / 1000) {
        folio_log::warn("billing: a notice that is not Stripe's", &[]);
        return Err(plain(StatusCode::BAD_REQUEST, "not signed"));
    }
    let v: Value = serde_json::from_slice(&b).map_err(|_| plain(StatusCode::BAD_REQUEST, "not JSON"))?;
    let a = app.clone();
    let done = tokio::task::spawn_blocking(move || heard(&a, v["type"].as_str().unwrap_or_default(), &v["data"]["object"])).await.map_err(anyhow::Error::from)?;
    if let Err(e) = done {
        folio_log::error("billing: a notice could not be followed", &[("error", folio_log::err(&e))]);
        return Err(plain(StatusCode::SERVICE_UNAVAILABLE, "later"));
    }
    Ok(StatusCode::OK.into_response())
}

// ------------------------------------------------------------------ now and then

/// Stop, or not, the renewal of a subscription. `why` is kept: only what this server stopped is taken back.
fn renewal(app: &App, t: &Till, s: &Sub, why: Option<&str>) -> Result<()> {
    t.stripe.post(&format!("/v1/subscriptions/{}", s.id), Form::default().set("cancel_at_period_end", why.is_some()), None)?;
    read_sub(app, t, &s.id)?;
    lock(app).set_cut(&s.id, why)
}

/// What nobody told, and what a day brings. Blocks; each thing by itself, so that one that fails does not stop the rest.
pub(crate) fn tick(app: &App) -> Result<()> {
    let now = now_ms();
    let (t, ending, open, stale) = {
        let db = lock(app);
        let Some(t) = till(app, &db)? else { return Ok(()) };
        db.forget_checkouts()?;
        (t, db.subs_to_end()?, db.open_checkouts(None, now - 5 * 60_000)?, db.subs_seen_before(now - STALE_MS)?)
    };
    let each = |what: &'static str, r: Result<()>| {
        if let Err(e) = r {
            folio_log::warn("billing: something waits for the next time", &[("what", what.into()), ("error", folio_log::err(&e))]);
        }
    };
    for id in ending {
        let end = || match t.stripe.delete(&format!("/v1/subscriptions/{id}")) {
            Err(e) if refused(&e).is_none_or(|r| r.code != "resource_missing") => Err(e),
            _ => {
                read_sub(app, &t, &id)?;
                lock(app).sub_was_ended(&id)
            }
        };
        each("ending", end());
    }
    for id in open {
        each("a payment", read_checkout(app, &t, &id));
    }
    for id in stale {
        each("a subscription", read_sub(app, &t, &id).map(drop));
    }
    let subs = lock(app).subs()?;
    for s in subs.iter().filter(|s| s.status != Status::Ended) {
        each("a renewal", look(app, &t, s, now));
    }
    Ok(())
}

/// Should this one renew?
fn look(app: &App, t: &Till, s: &Sub, now: i64) -> Result<()> {
    let (leaving, student, until, email) = {
        let db = lock(app);
        let student = db.plan(&s.plan)?.is_some_and(|p| p.student);
        (db.leaving_at(s.account)?.is_some(), student, if student { db.student(s.account)?.and_then(|x| x.until) } else { None }, db.email_of(s.account)?)
    };
    let lapsed = student && s.renews - now < STUDENT_MS && until.is_none_or(|u| u < s.renews);
    match (s.status, s.cut.as_deref()) {
        (Status::Active | Status::PastDue, _) if leaving => renewal(app, t, s, Some("leaving")),
        (Status::Active, _) if lapsed => {
            renewal(app, t, s, Some("student"))?;
            if let Some(e) = email {
                let _ = app.mail_now(&e, &Mail::StudentAgain { at_ms: s.renews });
            }
            Ok(())
        }
        (Status::Cancelled, Some("leaving")) if !leaving => renewal(app, t, s, None),
        (Status::Cancelled, Some("student")) if !lapsed && !leaving => renewal(app, t, s, None),
        _ => Ok(()),
    }
}

/// Every hour, and once at the start.
pub(crate) async fn watch(app: Arc<App>) {
    let mut t = tokio::time::interval(std::time::Duration::from_secs(3600));
    loop {
        t.tick().await;
        let a = app.clone();
        match tokio::task::spawn_blocking(move || tick(&a)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => folio_log::error("billing: the hourly look failed", &[("error", folio_log::err(&e))]),
            Err(e) => folio_log::error("billing: the hourly look failed", &[("error", folio_log::err(&e))]),
        }
    }
}

// ------------------------------------------------------------------ the pretend Stripe's page (`--dev`)

pub async fn dev_page(State(app): State<Arc<App>>, Path(id): Path<String>) -> Response {
    match app.fake.as_ref().and_then(|f| f.page(&id)) {
        Some(p) => ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], p).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
pub struct Press {
    #[serde(rename = "do")]
    what: String,
}

pub async fn dev_press(State(app): State<Arc<App>>, Path(id): Path<String>, axum::extract::Form(p): axum::extract::Form<Press>) -> Res {
    let to = tokio::task::spawn_blocking(move || -> Result<Option<String>> {
        let Some(f) = &app.fake else { return Ok(None) };
        // For tests, and to see what the website says: the money of a licence goes back.
        if p.what == "refund" {
            return Ok(f.refund(&id).map(|c| heard(&app, "charge.refunded", &c)).transpose()?.map(|()| "/".into()));
        }
        let Some((to, notices)) = f.press(&id, &p.what) else { return Ok(None) };
        for (kind, o) in notices {
            heard(&app, kind, &o)?;
        }
        Ok(Some(to))
    })
    .await
    .map_err(anyhow::Error::from)??;
    match to {
        Some(t) => Ok((StatusCode::SEE_OTHER, [(header::LOCATION, t)]).into_response()),
        None => Err(plain(StatusCode::NOT_FOUND, "no such page")),
    }
}

/// `POST /dev/stripe`: the hourly look, now.
pub async fn dev_tick(State(app): State<Arc<App>>) -> Res {
    tokio::task::spawn_blocking(move || tick(&app)).await.map_err(anyhow::Error::from)??;
    Ok(StatusCode::OK.into_response())
}
