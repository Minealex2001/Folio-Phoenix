//! What Folio's website asks about buying (docs/FOLIO_CLOUD_WEB.md, 5 and 6). Nobody buys from the app.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use folio_cloud_proto::Uuid;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use webauthn_rs::prelude::Url;
use zeroize::Zeroizing;

use super::offers::{self, Discount, Every, Price};
use super::store::Status;
use super::stripe::{Form, is_id};
use super::student::School;
use super::{OPEN_MS, Till, coupon_there, customer_there, lock, price_there, read_checkout, till};
use crate::App;
use crate::account::{code_hash, may_send_code, new_code, normalize_email, under_limit};
use crate::db::{Db, now_ms};
use crate::mail::{Lang, Mail};
use crate::oauth::private;
use crate::oauth::token::{ApiErr, caller};
use crate::plans::{FREE, Plan};

type Api = Result<Response, ApiErr>;
type Asked<T> = Result<Json<T>, JsonRejection>;

/// Who edits in one team, at most.
const SEATS: std::ops::RangeInclusive<u32> = 1..=1000;
const PER_HOUR: u32 = 60;

fn no(code: &'static str, why: &'static str) -> ApiErr {
    ApiErr(StatusCode::CONFLICT, code, why)
}

fn bad(why: &'static str) -> ApiErr {
    ApiErr(StatusCode::BAD_REQUEST, "bad_request", why)
}

fn asked<T>(b: Asked<T>) -> Result<T, ApiErr> {
    b.map(|b| b.0).map_err(|_| bad("not what this takes"))
}

/// `f` on a thread that may wait for Stripe.
async fn waiting<T: Send + 'static>(app: &Arc<App>, f: impl FnOnce(&App) -> anyhow::Result<Result<T, ApiErr>> + Send + 'static) -> Result<T, ApiErr> {
    let app = app.clone();
    tokio::task::spawn_blocking(move || f(&app)).await.map_err(anyhow::Error::from)??
}

fn few(app: &App, what: &str, account: Uuid) -> Result<(), ApiErr> {
    if under_limit(app, format!("{what}:{account}"), PER_HOUR) { Ok(()) } else { Err(ApiErr(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "too many requests")) }
}

// ------------------------------------------------------------------ what there is

fn catalog_of(app: &App, db: &Db) -> anyhow::Result<Value> {
    let now = now_ms();
    let on = till(app, db)?.is_some_and(|t| t.on);
    let (past, all) = (db.prices()?, db.discounts_for(None, now)?);
    let default = db.default_limit(app.cfg.quota_bytes)?;
    let mut out = Vec::new();
    for r in db.plans()? {
        let Some(p) = r.published else { continue };
        let prices: Vec<Value> = [Every::Year, Every::Month, Every::Once]
            .into_iter()
            .filter_map(|e| past.iter().find(|x| x.until.is_none() && x.plan == r.id && x.every == e))
            .map(|x| json!({ "id": x.id, "interval": (x.every != Every::Once).then(|| x.every.text()), "amount_cents": x.cents, "tax_included": true, "offer": offers::offer(&all, &past, x, now) }))
            .collect();
        // One that is no longer sold is only of who has it.
        if r.id != FREE && prices.is_empty() {
            continue;
        }
        let mut v = json!({ "id": r.id, "name": p.name, "about": p.about, "prices": prices });
        let more = match (&p.license, p.pack) {
            (_, Some(n)) => json!({ "kind": "ink", "drops": n }),
            (Some(l), _) => json!({ "kind": "license", "major": l.major, "max_editors": l.max_editors }),
            (None, None) => json!({
                "kind": "plan", "ink_drops": p.drops, "quota_bytes": p.space.unwrap_or(default), "history_days": p.history_days, "backups": p.policy(),
                "publish": p.publish, "team": p.team, "student": p.student, "per_seat": p.team,
            }),
        };
        for (k, x) in more.as_object().into_iter().flatten() {
            v[k] = x.clone();
        }
        out.push(v);
    }
    // The free one is always the first.
    out.sort_by_key(|v| v["id"] != FREE);
    Ok(json!({ "on": on, "currency": "EUR", "products": out }))
}

pub async fn catalog(State(app): State<Arc<App>>) -> Api {
    let v = waiting(&app, |app| Ok(Ok(catalog_of(app, &lock(app))?))).await?;
    Ok(private(Json(v)))
}

/// What `GET /web/v1/account` says of paying.
pub(crate) fn account_plan(app: &App, db: &Db, account: Uuid) -> anyhow::Result<Value> {
    let (id, plan) = db.plan_of(account)?;
    let given = db.grant_of(account)?.filter(|g| g.1.is_none_or(|u| u > now_ms()));
    let sub = db.sub_of(account)?.filter(|_| given.is_none());
    let mut p = json!({ "id": id, "name": plan.name, "status": "none", "given": given.is_some(), "renews_ms": null, "ends_ms": given.and_then(|g| g.1), "seats": null, "price": null });
    if let Some(s) = sub {
        p["status"] = json!(s.status);
        p["seats"] = json!(s.seats);
        if s.status == Status::Cancelled {
            p["ends_ms"] = json!(s.ends);
        } else {
            p["renews_ms"] = json!(s.renews);
            p["price"] = json!({ "amount_cents": s.next_cents, "currency": "EUR", "interval": s.every });
        }
    }
    let student = db.student(account)?.map(|s| json!({ "email": s.email, "until_ms": s.until, "pending": s.until.is_none() }));
    Ok(json!({ "plan": p, "student": student, "billing": db.customer(account)?.is_some() && till(app, db)?.is_some() }))
}

// ------------------------------------------------------------------ how much

struct Deal {
    till: Till,
    price: Price,
    plan: Plan,
    seats: u32,
    discount: Option<(String, Discount)>,
}

impl Deal {
    /// Today, and without the discount.
    fn cents(&self) -> (i64, i64) {
        let n = i64::from(self.seats);
        let all = self.price.cents * n;
        let today = match &self.discount {
            Some((_, d)) if d.percent.is_some() => d.cut(all),
            Some((_, d)) => d.cut(self.price.cents) * n,
            None => all,
        };
        (today, all)
    }
}

fn deal(app: &App, account: Uuid, price: &str, seats: Option<u32>, code: Option<&str>) -> anyhow::Result<Result<Deal, ApiErr>> {
    let now = now_ms();
    let db = lock(app);
    let Some(till) = till(app, &db)?.filter(|t| t.on) else { return Ok(Err(no("billing_off", "nothing is for sale yet"))) };
    let Some(price) = db.price(price)?.filter(|p| p.until.is_none()) else { return Ok(Err(no("not_for_sale", "that price is no longer on sale"))) };
    let Some(plan) = db.plan(&price.plan)? else { return Ok(Err(no("not_for_sale", "that plan is no longer on sale"))) };
    let seats = seats.unwrap_or(1);
    if !SEATS.contains(&seats) || (seats > 1 && !plan.team) {
        return Ok(Err(bad("seats")));
    }
    let all = db.discounts_for(Some(account), now)?;
    let code: Option<String> = code.map(|c| c.trim().to_uppercase()).filter(|c| !c.is_empty());
    if let Some(c) = &code
        && !all.iter().any(|(_, d)| d.code.as_ref() == Some(c) && d.state(now) == offers::State::On && d.covers(&price.plan, price.every))
    {
        return Ok(Err(no("code_invalid", "that code is of no use here")));
    }
    let discount = offers::best(&all, &price, code.as_deref(), now).cloned();
    Ok(Ok(Deal { till, price, plan, seats, discount }))
}

#[derive(Deserialize)]
pub struct Quote {
    price_id: String,
    seats: Option<u32>,
    code: Option<String>,
}

pub async fn quote(State(app): State<Arc<App>>, headers: HeaderMap, b: Asked<Quote>) -> Api {
    let who = caller(&app, &headers, "billing").await?.account;
    let q = asked(b)?;
    // Nobody finds a code by trying.
    few(&app, "quote", who)?;
    let d = waiting(&app, move |app| deal(app, who, &q.price_id, q.seats, q.code.as_deref())).await?;
    let (today, normal) = d.cents();
    let payments = d.discount.as_ref().and_then(|(_, x)| x.lasts(d.price.every));
    Ok(private(Json(json!({ "amount_cents": today, "normal_cents": normal, "payments": payments, "seats": d.plan.team.then_some(d.seats), "currency": "EUR", "tax_included": true }))))
}

// ------------------------------------------------------------------ paying

fn origin(s: &str) -> Option<String> {
    let u = Url::parse(s).ok().filter(|u| matches!(u.scheme(), "https" | "http") && u.username().is_empty() && u.password().is_none())?;
    Some(u.origin().ascii_serialization())
}

/// Is `to` a page of the website whose session this is?
async fn ours(app: &Arc<App>, session: Uuid, to: Vec<String>) -> Result<(), ApiErr> {
    let good = app
        .db(move |db| {
            let client = db.web_session_client(session)?;
            let mine: Vec<String> = client.map(|c| db.web_client(&c)).transpose()?.flatten().map(|c| c.redirects.iter().filter_map(|r| origin(r)).collect()).unwrap_or_default();
            Ok(to.iter().all(|t| t.len() <= 2000 && origin(t).is_some_and(|o| mine.contains(&o))))
        })
        .await?;
    if good { Ok(()) } else { Err(bad("an address that is not the website's")) }
}

fn lang(s: Option<&str>) -> &'static str {
    if s == Some("en") { "en" } else { "es" }
}

#[derive(Deserialize)]
pub struct Checkout {
    price_id: String,
    seats: Option<u32>,
    code: Option<String>,
    lang: Option<String>,
    return_url: String,
    cancel_url: String,
}

pub async fn checkout(State(app): State<Arc<App>>, headers: HeaderMap, b: Asked<Checkout>) -> Api {
    let s = caller(&app, &headers, "billing").await?;
    let q = asked(b)?;
    let idem = headers.get("idempotency-key").and_then(|h| h.to_str().ok()).filter(|k| (8..=100).contains(&k.len())).ok_or_else(|| bad("Idempotency-Key is missing"))?.to_string();
    ours(&app, s.id, vec![q.return_url.clone(), q.cancel_url.clone()]).await?;
    few(&app, "checkout", s.account)?;
    let (url, expires) = waiting(&app, move |app| pay(app, s.account, &idem, &q)).await?;
    Ok(private(Json(json!({ "url": url, "expires_ms": expires }))))
}

fn pay(app: &App, who: Uuid, idem: &str, q: &Checkout) -> anyhow::Result<Result<(String, i64), ApiErr>> {
    // One at a time: two clicks are one payment.
    let _one = app.paying.lock().unwrap_or_else(|e| e.into_inner());
    let same = folio_cloud_proto::crypto::hex(&Sha256::digest(format!("{}\0{:?}\0{:?}\0{}\0{}", q.price_id, q.seats, q.code, q.return_url, q.cancel_url).as_bytes()));
    if let Some(c) = lock(app).checkout_again(who, idem)? {
        return Ok(if c.asked != same {
            Err(bad("that Idempotency-Key was of something else"))
        } else {
            Ok((c.url, c.expires))
        });
    }
    let d = match deal(app, who, &q.price_id, q.seats, q.code.as_deref())? {
        Ok(d) => d,
        Err(e) => return Ok(Err(e)),
    };
    let t = &d.till;
    // A licence or ink: paid once.
    let license = d.plan.thing();
    let taken = |app: &App| -> anyhow::Result<bool> { Ok(lock(app).sub_of(who)?.is_some()) };
    {
        let db = lock(app);
        if db.leaving_at(who)?.is_some() {
            return Ok(Err(no("deleting", "the account is being deleted")));
        }
        if d.plan.student && db.student(who)?.is_none_or(|s| s.until.is_none()) {
            return Ok(Err(no("student_required", "that plan is for students")));
        }
    }
    let subscribed = || Ok(Err(no("already_subscribed", "This account already has an active plan")));
    if !license {
        if taken(app)? {
            return subscribed();
        }
        // Another tab was paying: that one is closed, or it was paid.
        let open = lock(app).open_checkouts(Some(who), i64::MAX)?;
        for id in open.iter().filter(|i| is_id(i)) {
            let _ = t.stripe.post(&format!("/v1/checkout/sessions/{id}/expire"), Form::default(), None);
            read_checkout(app, t, id)?;
        }
        if taken(app)? {
            return subscribed();
        }
    }
    let customer = customer_there(app, t, who)?;
    let price = price_there(app, t, &d.price)?;
    let expires = now_ms() + OPEN_MS;
    let discount = d.discount.as_ref().map(|(id, _)| id.as_str());
    let mut f = Form::default()
        .set("mode", if license { "payment" } else { "subscription" })
        .set("customer", customer)
        .set("client_reference_id", who)
        .set("line_items[0][price]", price)
        .set("line_items[0][quantity]", d.seats)
        .set("success_url", &q.return_url)
        .set("cancel_url", &q.cancel_url)
        .set("locale", lang(q.lang.as_deref()))
        .set("expires_at", expires / 1000);
    let on = if license { "payment_intent_data" } else { "subscription_data" };
    for (k, v) in [("account", who.to_string()), ("price", d.price.id.clone()), ("discount", discount.unwrap_or_default().to_string())] {
        if !v.is_empty() {
            f = f.set(format!("metadata[{k}]"), &v).set(format!("{on}[metadata][{k}]"), v);
        }
    }
    if let Some((id, x)) = &d.discount {
        f = f.set("discounts[0][coupon]", coupon_there(t, id, x, &d.price, d.seats)?);
    }
    // https://docs.stripe.com/payments/managed-payments/update-checkout : with Stripe as the seller, taxes and invoices are
    // not to be asked for.
    f = if t.managed {
        f.set("managed_payments[enabled]", true)
    } else {
        let f = f.set("automatic_tax[enabled]", true).set("tax_id_collection[enabled]", true).set("customer_update[address]", "auto").set("customer_update[name]", "auto").set("billing_address_collection", "required");
        if license { f.set("invoice_creation[enabled]", true) } else { f }
    };
    let v = t.stripe.post("/v1/checkout/sessions", f, Some(&format!("folio-{who}-{idem}")))?;
    let (Some(id), Some(url)) = (v["id"].as_str().filter(|i| is_id(i)), v["url"].as_str()) else { anyhow::bail!("Stripe gave a payment without its page") };
    lock(app).put_checkout(who, idem, &same, id, url, discount, !license, expires)?;
    Ok(Ok((url.to_string(), expires)))
}

// ------------------------------------------------------------------ what one pays

#[derive(Deserialize)]
pub struct Portal {
    return_url: String,
    lang: Option<String>,
    to: Option<String>,
}

pub async fn portal(State(app): State<Arc<App>>, headers: HeaderMap, b: Asked<Portal>) -> Api {
    let s = caller(&app, &headers, "billing").await?;
    let q = asked(b)?;
    if !matches!(q.to.as_deref(), None | Some("plan" | "card" | "cancel")) {
        return Err(bad("to"));
    }
    ours(&app, s.id, vec![q.return_url.clone()]).await?;
    few(&app, "portal", s.account)?;
    let url = waiting(&app, move |app| manage(app, s.account, &q)).await?;
    Ok(private(Json(json!({ "url": url }))))
}

fn manage(app: &App, who: Uuid, q: &Portal) -> anyhow::Result<Result<String, ApiErr>> {
    let nothing = || Ok(Err(no("nothing_to_manage", "there are no payments of this account")));
    let (t, customer, sub, student) = {
        let db = lock(app);
        let (Some(t), Some(c)) = (till(app, &db)?, db.customer(who)?) else { return nothing() };
        (t, c, db.sub_of(who)?, db.student(who)?.is_some_and(|s| s.until.is_some()))
    };
    let f = Form::default().set("customer", customer).set("return_url", &q.return_url).set("locale", lang(q.lang.as_deref())).set("configuration", settings_there(app, &t, student)?);
    // To get back one that was cancelled there is no way in but the front page.
    let live = sub.filter(|s| s.status != Status::Cancelled);
    let f = match (q.to.as_deref(), &live) {
        (Some("card"), _) => f.set("flow_data[type]", "payment_method_update"),
        (Some("plan"), Some(s)) => f.set("flow_data[type]", "subscription_update").set("flow_data[subscription_update][subscription]", &s.id),
        (Some("cancel"), Some(s)) => f.set("flow_data[type]", "subscription_cancel").set("flow_data[subscription_cancel][subscription]", &s.id),
        _ => f,
    };
    let v = t.stripe.post("/v1/billing_portal/sessions", f, None)?;
    Ok(Ok(v["url"].as_str().map(str::to_string).ok_or_else(|| anyhow::anyhow!("Stripe gave no page"))?))
}

/// What Stripe's page of one's plan lets change: the plans on sale (a student's, only to students). Made once for each set.
fn settings_there(app: &App, t: &Till, student: bool) -> anyhow::Result<String> {
    let mut of: Vec<(String, bool, Vec<Price>)> = Vec::new();
    {
        let db = lock(app);
        let prices = db.prices()?;
        for r in db.plans()? {
            let Some(p) = r.published.filter(|p| !p.thing() && (student || !p.student)) else { continue };
            let mine: Vec<Price> = prices.iter().filter(|x| x.until.is_none() && x.plan == r.id).cloned().collect();
            if !mine.is_empty() {
                of.push((r.id, p.team, mine));
            }
        }
    }
    // As many as it takes.
    of.truncate(10);
    let mut f = Form::default()
        .set("features[payment_method_update][enabled]", true)
        .set("features[invoice_history][enabled]", true)
        .set("features[subscription_cancel][enabled]", true)
        .set("features[subscription_cancel][mode]", "at_period_end")
        .set("features[subscription_update][enabled]", !of.is_empty());
    if !of.is_empty() {
        // More is paid now and counts now; less, when what is paid ends.
        f = f
            .set("features[subscription_update][default_allowed_updates][0]", "price")
            .set("features[subscription_update][default_allowed_updates][1]", "quantity")
            .set("features[subscription_update][proration_behavior]", "always_invoice")
            .set("features[subscription_update][schedule_at_period_end][conditions][0][type]", "decreasing_item_amount")
            .set("features[subscription_update][schedule_at_period_end][conditions][1][type]", "shortening_interval");
    }
    let mut what = String::from("1");
    for (i, (plan, team, prices)) in of.iter().enumerate() {
        let k = format!("features[subscription_update][products][{i}]");
        f = f.set(format!("{k}[product]"), format!("folio_{plan}")).set(format!("{k}[adjustable_quantity][enabled]"), team);
        what += &format!("|{plan}:{team}");
        if *team {
            f = f.set(format!("{k}[adjustable_quantity][minimum]"), 1).set(format!("{k}[adjustable_quantity][maximum]"), SEATS.end());
        }
        for (n, p) in prices.iter().enumerate() {
            let there = price_there(app, t, p)?;
            what += &format!(",{there}");
            f = f.set(format!("{k}[prices][{n}]"), there);
        }
    }
    let mut kept: Value = lock(app).setting(super::PORTALS)?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(|| json!({}));
    let slot = if student { "student" } else { "all" };
    if kept[slot]["of"] == what.as_str()
        && let Some(id) = kept[slot]["id"].as_str()
    {
        return Ok(id.to_string());
    }
    let v = t.stripe.post("/v1/billing_portal/configurations", f, None)?;
    let id = v["id"].as_str().filter(|i| is_id(i)).ok_or_else(|| anyhow::anyhow!("Stripe gave settings without an id"))?.to_string();
    kept[slot] = json!({ "of": what, "id": id });
    lock(app).set_setting(super::PORTALS, &kept.to_string())?;
    Ok(id)
}

pub async fn licenses(State(app): State<Arc<App>>, headers: HeaderMap) -> Api {
    let who = caller(&app, &headers, "licenses").await?.account;
    let list = app
        .db(move |db| {
            let mut out = Vec::new();
            for l in db.licenses(Some(who))? {
                let name = db.plan(&l.plan)?.unwrap_or_default().name;
                let status = l.status();
                let server = l.active.filter(|_| status == "active").map(|at| json!({ "name": l.server, "since_ms": at }));
                out.push(json!({ "id": l.id, "product": l.plan, "name": name, "major": l.major, "max_editors": l.max_editors, "status": status, "bought_ms": l.bought, "server": server, "move_asked": l.move_asked.is_some() }));
            }
            Ok(out)
        })
        .await?;
    Ok(private(Json(json!({ "licenses": list }))))
}

// ------------------------------------------------------------------ students

#[derive(Deserialize)]
pub struct StudentStart {
    email: String,
    lang: Option<String>,
}

pub async fn student_start(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, b: Asked<StudentStart>) -> Api {
    let who = caller(&app, &headers, "billing").await?.account;
    let q = asked(b)?;
    let email = normalize_email(&q.email).ok_or_else(|| bad("email"))?;
    let e2 = email.clone();
    let (school, elsewhere) = app.db(move |db| Ok((db.school(e2.rsplit('@').next().unwrap_or_default())?, db.student_elsewhere(who, &e2)?))).await?;
    if school == School::No {
        return Err(no("not_academic", "that address is not a school's"));
    }
    if elsewhere {
        return Err(no("student_used", "that address made another account a student's"));
    }
    few(&app, "student", who)?;
    may_send_code(&app, peer, &email).map_err(|_| ApiErr(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "too many codes"))?;
    let code = Zeroizing::new(new_code());
    let (e2, h, ttl) = (email.clone(), student_hash(&app, who, &email, &code), app.cfg.code_ttl.as_millis() as i64);
    app.db(move |db| db.put_student_code(who, &e2, &h, ttl)).await?;
    if app.mail(&email, Mail::StudentCode { code }, Lang::parse(lang(q.lang.as_deref()))).await.is_err() {
        return Err(ApiErr(StatusCode::BAD_GATEWAY, "unavailable", "the code could not be sent"));
    }
    Ok(private(Json(json!({}))))
}

/// Of no use to sign in, nor to another account.
fn student_hash(app: &App, who: Uuid, email: &str, code: &str) -> Vec<u8> {
    code_hash(app, &format!("student:{who}:{email}"), code).to_vec()
}

#[derive(Deserialize)]
pub struct StudentVerify {
    code: String,
}

pub async fn student_verify(State(app): State<Arc<App>>, headers: HeaderMap, b: Asked<StudentVerify>) -> Api {
    let who = caller(&app, &headers, "billing").await?.account;
    let code: String = asked(b)?.code.chars().filter(char::is_ascii_digit).collect();
    let a = app.clone();
    let got = app
        .db(move |db| {
            let Some(email) = db.spend_student_code(who, |e| student_hash(&a, who, e, &code))? else { return Ok(Err(no("wrong_code", "that code is wrong, or its time is over"))) };
            if db.student_elsewhere(who, &email)? {
                return Ok(Err(no("student_used", "that address made another account a student's")));
            }
            Ok(Ok(db.put_student(who, &email)?))
        })
        .await??;
    // A plan that was going to end for want of this goes on.
    let a = app.clone();
    tokio::task::spawn_blocking(move || super::tick(&a));
    Ok(private(Json(json!({ "until_ms": got, "pending": got.is_none() }))))
}
