//! A pretend Stripe for `--dev`: what [`super::stripe`] asks, answered here, and a page with «Pagar», «Cancelar» and
//! «Que falle» in place of the real one. No money, no network. It lives in `dev-stripe.json`, so a restart keeps it.

use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::{Result, bail};
use folio_cloud_proto::crypto::{hex, random};
use serde_json::{Value, json};

use super::stripe::{Form, Refused};
use crate::db::now_ms;

pub struct Fake {
    file: PathBuf,
    /// The kind of thing (`subscriptions`…) → id → thing.
    all: Mutex<Value>,
    /// Where its pages are.
    pub origin: String,
}

fn missing() -> anyhow::Error {
    Refused { status: 404, code: "resource_missing".into(), kind: "invalid_request_error".into() }.into()
}

fn now() -> i64 {
    now_ms() / 1000
}

fn list(items: Vec<Value>) -> Value {
    json!({ "object": "list", "data": items })
}

/// The end of a period that begins at `t`.
fn after(t: i64, every: &str) -> i64 {
    t + if every == "year" { 365 } else { 30 } * 86400
}

impl Fake {
    pub fn new(file: PathBuf, origin: String) -> Fake {
        let all = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| json!({}));
        Fake { file, all: Mutex::new(all), origin }
    }

    fn with<T>(&self, f: impl FnOnce(&mut Value) -> T) -> T {
        let mut a = self.all.lock().unwrap_or_else(|e| e.into_inner());
        let r = f(&mut a);
        let _ = std::fs::write(&self.file, a.to_string());
        r
    }

    fn one(&self, kind: &str, id: &str) -> Result<Value> {
        self.with(|a| a[kind].get(id).cloned()).ok_or_else(missing)
    }

    fn put(&self, kind: &str, id: &str, v: Value) -> Value {
        self.with(|a| {
            if a[kind].is_null() {
                a[kind] = json!({});
            }
            a[kind][id] = v.clone();
        });
        v
    }

    pub fn get(&self, path: &str) -> Result<Value> {
        let path = path.split('?').next().unwrap_or_default();
        match path.trim_start_matches("/v1/").split('/').collect::<Vec<_>>()[..] {
            ["account"] => Ok(json!({ "id": "acct_dev" })),
            ["checkout", "sessions", id] => self.one("sessions", id),
            [kind @ ("subscriptions" | "charges"), id] => self.one(kind, id),
            _ => bail!("the pretend Stripe does not know {path}"),
        }
    }

    pub fn delete(&self, path: &str) -> Result<Value> {
        match path.trim_start_matches("/v1/").split('/').collect::<Vec<_>>()[..] {
            ["subscriptions", id] => {
                let mut s = self.one("subscriptions", id)?;
                (s["status"], s["ended_at"]) = (json!("canceled"), json!(now()));
                Ok(self.put("subscriptions", id, s))
            }
            ["webhook_endpoints", id] => Ok(json!({ "id": id, "deleted": true })),
            _ => bail!("the pretend Stripe does not know {path}"),
        }
    }

    pub fn post(&self, path: &str, f: &Form) -> Result<Value> {
        let id = |p: &str| format!("{p}_{}", hex(&random::<12>()[..]));
        let g = |k: &str| f.get(k).map_or(Value::Null, |v| json!(v));
        let n = |k: &str| f.get(k).and_then(|v| v.parse::<i64>().ok());
        let named = |kind: &str| {
            let i = f.get("id").unwrap_or_default().to_string();
            if self.one(kind, &i).is_ok() {
                return Err(Refused { status: 400, code: "resource_already_exists".into(), kind: "invalid_request_error".into() }.into());
            }
            Ok(self.put(kind, &i, json!({ "id": i, "name": f.get("name"), "percent_off": n("percent_off"), "amount_off": n("amount_off"), "duration": f.get("duration"), "months": n("duration_in_months") })))
        };
        match path.trim_start_matches("/v1/").split('/').collect::<Vec<_>>()[..] {
            ["products"] => named("products"),
            ["coupons"] => named("coupons"),
            ["products", _] => Ok(json!({})),
            ["prices"] => {
                let i = id("price");
                Ok(self.put("prices", &i, json!({ "id": i, "product": g("product"), "unit_amount": n("unit_amount"), "interval": g("recurring[interval]") })))
            }
            ["customers"] => Ok(json!({ "id": id("cus") })),
            ["webhook_endpoints"] => Ok(json!({ "id": id("we"), "secret": id("whsec") })),
            ["checkout", "sessions"] => {
                let i = id("cs_dev");
                let price = self.one("prices", f.get("line_items[0][price]").unwrap_or_default())?;
                Ok(self.put(
                    "sessions",
                    &i,
                    json!({
                        "id": i, "status": "open", "payment_status": "unpaid", "mode": g("mode"), "customer": g("customer"), "url": format!("{}/dev/stripe/{i}", self.origin),
                        "metadata": f.under("metadata"), "price": price, "quantity": n("line_items[0][quantity]").unwrap_or(1), "coupon": g("discounts[0][coupon]"),
                        "success_url": g("success_url"), "cancel_url": g("cancel_url"), "expires_at": n("expires_at"), "sub_metadata": f.under("subscription_data[metadata]"),
                        "subscription": null, "payment_intent": null, "amount_total": 0,
                    }),
                ))
            }
            ["checkout", "sessions", i, "expire"] => {
                let mut s = self.one("sessions", i)?;
                if s["status"] != "open" {
                    bail!(Refused { status: 400, code: "".into(), kind: "invalid_request_error".into() });
                }
                s["status"] = json!("expired");
                Ok(self.put("sessions", i, s))
            }
            ["subscriptions", i] => {
                let mut s = self.one("subscriptions", i)?;
                if let Some(c) = f.get("cancel_at_period_end") {
                    s["cancel_at_period_end"] = json!(c == "true");
                }
                Ok(self.put("subscriptions", i, s))
            }
            ["billing_portal", "configurations"] => {
                let i = id("bpc");
                Ok(self.put("portals", &i, json!({ "id": i })))
            }
            ["billing_portal", "sessions"] => {
                let i = id("bps");
                Ok(self.put("portals", &i, json!({ "id": i, "customer": g("customer"), "back": g("return_url"), "url": format!("{}/dev/stripe/{i}", self.origin) })))
            }
            _ => bail!("the pretend Stripe does not know {path}"),
        }
    }

    // -------------------------------------------------------------- its page

    fn cost(&self, s: &Value) -> i64 {
        let all = s["price"]["unit_amount"].as_i64().unwrap_or(0) * s["quantity"].as_i64().unwrap_or(1);
        match s["coupon"].as_str().and_then(|c| self.one("coupons", c).ok()) {
            Some(c) => match (c["percent_off"].as_i64(), c["amount_off"].as_i64()) {
                (Some(p), _) => (all * (100 - p) + 50) / 100,
                (_, Some(a)) => (all - a).max(0),
                _ => all,
            },
            None => all,
        }
    }

    /// The page at `id`: of paying, or of what one pays.
    pub fn page(&self, id: &str) -> Option<String> {
        let button = |what: &str, text: &str| format!("<form method=post><button name=do value=\"{what}\">{text}</button></form>");
        let money = |c: i64| format!("{},{:02} €", c / 100, c % 100);
        let body = if let Ok(s) = self.one("sessions", id) {
            if s["status"] != "open" {
                "<p>Este pago ya no está abierto.</p>".to_string()
            } else {
                format!("<h1>{}</h1>{}{}{}", money(self.cost(&s)), button("pay", "Pagar"), button("cancel", "Cancelar"), button("fail", "Que falle"))
            }
        } else {
            let p = self.one("portals", id).ok()?;
            let mut out = String::from("<h1>Tu plan</h1>");
            for s in self.subs_of(&p["customer"]) {
                let i = s["id"].as_str().unwrap_or_default();
                let item = &s["items"]["data"][0];
                let state = if s["cancel_at_period_end"] == true { "cancelado, activo hasta el final" } else { s["status"].as_str().unwrap_or_default() };
                out += &format!("<h2>{} · {} · {state}</h2>", money(item["price"]["unit_amount"].as_i64().unwrap_or(0)), item["quantity"]);
                for (what, text) in [("stop", "Cancelar el plan"), ("resume", "Recuperarlo"), ("late", "Que falle un cobro"), ("renew", "Que llegue la renovación"), ("over", "Que acabe ya"), ("more", "Un editor más")] {
                    out += &button(&format!("{what}:{i}"), text);
                }
                for (pid, pr) in self.with(|a| a["prices"].as_object().cloned()).unwrap_or_default() {
                    if !pr["interval"].is_null() && pid != item["price"]["id"] {
                        out += &button(&format!("price={pid}:{i}"), &format!("Cambiar a {} / {}", money(pr["unit_amount"].as_i64().unwrap_or(0)), pr["interval"].as_str().unwrap_or_default()));
                    }
                }
            }
            out + &button("back", "Volver")
        };
        Some(format!(
            "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><title>Stripe de mentira</title><style>body{{font:16px system-ui;max-width:26rem;margin:3rem auto;padding:0 1rem}}button{{font:inherit;width:100%;padding:.7rem;margin:.3rem 0}}h2{{font-size:1rem}}</style><p>Stripe de mentira: no se cobra nada.</p>{body}"
        ))
    }

    fn subs_of(&self, customer: &Value) -> Vec<Value> {
        self.with(|a| a["subscriptions"].as_object().map(|o| o.values().filter(|s| s["customer"] == *customer && s["status"] != "canceled").cloned().collect())).unwrap_or_default()
    }

    /// A button of its page: where to go, and what Stripe would tell (a kind of notice and its object).
    pub fn press(&self, id: &str, what: &str) -> Option<(String, Vec<(&'static str, Value)>)> {
        let here = format!("/dev/stripe/{id}");
        if let Ok(mut s) = self.one("sessions", id) {
            let to = |k: &str| s[k].as_str().unwrap_or_default().to_string();
            return Some(match what {
                "cancel" => (to("cancel_url"), Vec::new()),
                "pay" if s["status"] == "open" => {
                    let back = to("success_url");
                    let total = self.cost(&s);
                    (s["status"], s["payment_status"], s["amount_total"]) = (json!("complete"), json!("paid"), json!(total));
                    if s["mode"] == "subscription" {
                        s["subscription"] = json!(self.subscribe(&s));
                    } else {
                        let pi = format!("pi_{}", hex(&random::<12>()[..]));
                        s["payment_intent"] = json!(pi);
                        let ch = format!("ch_{pi}");
                        self.put("charges", &ch, json!({ "id": ch, "payment_intent": pi, "refunded": false }));
                    }
                    self.put("sessions", id, s.clone());
                    (back, vec![("checkout.session.completed", s)])
                }
                _ => (here, Vec::new()),
            });
        }
        let p = self.one("portals", id).ok()?;
        if what == "back" {
            return Some((p["back"].as_str()?.to_string(), Vec::new()));
        }
        let (act, sub) = what.split_once(':')?;
        let mut s = self.subs_of(&p["customer"]).into_iter().find(|s| s["id"] == sub)?;
        let every = s["items"]["data"][0]["price"]["recurring"]["interval"].as_str().unwrap_or("year").to_string();
        match act {
            "stop" => s["cancel_at_period_end"] = json!(true),
            "resume" => (s["cancel_at_period_end"], s["status"]) = (json!(false), json!("active")),
            "late" => s["status"] = json!("past_due"),
            "over" => (s["status"], s["ended_at"]) = (json!("canceled"), json!(now())),
            "renew" if s["cancel_at_period_end"] == true => (s["status"], s["ended_at"]) = (json!("canceled"), json!(now())),
            "renew" => {
                let it = &mut s["items"]["data"][0];
                it["current_period_end"] = json!(after(it["current_period_end"].as_i64()?, &every));
                let end = it["current_period_end"].as_i64()?;
                // One for a single payment is spent.
                if s["discounts"][0]["end"].as_i64().is_none_or(|e| e < end) && s["once"] == true {
                    s["discounts"] = json!([]);
                }
            }
            "more" => s["items"]["data"][0]["quantity"] = json!(s["items"]["data"][0]["quantity"].as_i64()? + 1),
            a => {
                let pr = self.one("prices", a.strip_prefix("price=")?).ok()?;
                s["items"]["data"][0]["price"] = json!({ "id": pr["id"], "unit_amount": pr["unit_amount"], "recurring": { "interval": pr["interval"] } });
            }
        }
        self.put("subscriptions", sub, s.clone());
        Some((here, vec![("customer.subscription.updated", s)]))
    }

    fn subscribe(&self, s: &Value) -> String {
        let id = format!("sub_{}", hex(&random::<12>()[..]));
        let every = s["price"]["interval"].as_str().unwrap_or("year");
        let coupon = s["coupon"].as_str().and_then(|c| self.one("coupons", c).ok());
        let once = coupon.as_ref().is_some_and(|c| c["duration"] == "once");
        // A real one of a single payment is gone once that is paid.
        let discounts: Vec<Value> = coupon
            .filter(|_| !once)
            .map(|c| json!({ "id": "di_dev", "end": c["months"].as_i64().map(|m| now() + m * 30 * 86400 + 5 * 86400 * (m / 12)), "source": { "type": "coupon", "coupon": c["id"] } }))
            .into_iter()
            .collect();
        let v = json!({
            "id": id, "customer": s["customer"], "status": "active", "cancel_at_period_end": false, "cancel_at": null, "ended_at": null, "start_date": now(), "once": once,
            "metadata": s["sub_metadata"], "discounts": discounts,
            "items": list(vec![json!({ "quantity": s["quantity"], "current_period_end": after(now(), every), "price": { "id": s["price"]["id"], "unit_amount": s["price"]["unit_amount"], "recurring": { "interval": every } } })]),
        });
        self.put("subscriptions", &id, v);
        id
    }

    /// The money of a payment goes back.
    pub fn refund(&self, payment: &str) -> Option<Value> {
        let id = format!("ch_{payment}");
        let mut c = self.one("charges", &id).ok()?;
        c["refunded"] = json!(true);
        Some(self.put("charges", &id, c))
    }
}
