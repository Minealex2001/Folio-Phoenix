//! Stripe, as far as Folio uses it: hosted pages for paying and for managing, and reading back what happened. Nothing of a
//! card ever comes here. https://docs.stripe.com/api
//!
//! With `managed`, Stripe is the seller (Managed Payments: taxes, refunds and disputes are theirs); without it, the seller
//! is whoever owns the account, and Stripe Tax works out the taxes. Every call blocks: never with the database held.

use anyhow::{Result, bail};
use hmac::{KeyInit as _, Mac as _};
use serde_json::Value;
use sha2::Sha256;

use folio_cloud_proto::crypto::{ct_eq, hex};

pub const BASE: &str = "https://api.stripe.com";
/// The shapes read below are of this version. https://docs.stripe.com/api/versioning
pub const VERSION: &str = "2026-12-16.endive";
/// How old a signed notice may be, in seconds: what Stripe's own libraries allow.
const TOLERANCE: i64 = 300;

/// The notices Folio wants.
pub const EVENTS: &[&str] = &[
    "checkout.session.completed",
    "checkout.session.async_payment_succeeded",
    "customer.subscription.created",
    "customer.subscription.updated",
    "customer.subscription.deleted",
    "charge.refunded",
    "charge.dispute.closed",
];

#[derive(Clone)]
pub enum Stripe {
    Real { base: String, key: String },
    Fake(std::sync::Arc<super::fake::Fake>),
}

/// What Stripe refused.
#[derive(Debug)]
pub struct Refused {
    pub status: u16,
    pub code: String,
    pub kind: String,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Stripe refused: HTTP {} {} {}", self.status, self.kind, self.code)
    }
}

impl std::error::Error for Refused {}

pub fn refused(e: &anyhow::Error) -> Option<&Refused> {
    e.downcast_ref()
}

/// A form with Stripe's nested names (`a[b][0]`).
#[derive(Default)]
pub struct Form(Vec<(String, String)>);

impl Form {
    pub fn set(mut self, k: impl Into<String>, v: impl ToString) -> Form {
        self.0.push((k.into(), v.to_string()));
        self
    }

    pub fn maybe(self, k: impl Into<String>, v: Option<impl ToString>) -> Form {
        match v {
            Some(v) => self.set(k, v),
            None => self,
        }
    }

    pub fn get(&self, k: &str) -> Option<&str> {
        self.0.iter().find(|p| p.0 == k).map(|p| p.1.as_str())
    }

    /// What is under `k`, as Stripe gives it back.
    pub fn under(&self, k: &str) -> Value {
        self.0.iter().filter_map(|(n, v)| Some((n.strip_prefix(k)?.strip_prefix('[')?.strip_suffix(']')?.to_string(), Value::from(v.as_str())))).collect::<serde_json::Map<_, _>>().into()
    }
}

impl Stripe {
    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(25))).http_status_as_error(false).user_agent("folio-cloud").build().into()
    }

    fn read(mut r: ureq::http::Response<ureq::Body>) -> Result<Value> {
        let status = r.status().as_u16();
        let v: Value = r.body_mut().with_config().limit(4 << 20).read_to_vec().ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if (200..300).contains(&status) && v.is_object() {
            return Ok(v);
        }
        let e = &v["error"];
        // Its message may name an address of mail: only the codes are kept.
        let s = |k: &str| e[k].as_str().unwrap_or_default().chars().take(80).collect::<String>();
        bail!(Refused { status, code: s("code"), kind: s("type") })
    }

    pub fn get(&self, path: &str) -> Result<Value> {
        match self {
            Stripe::Fake(f) => f.get(path),
            Stripe::Real { base, key } => Self::read(Self::agent().get(format!("{base}{path}")).header("Authorization", format!("Bearer {key}")).header("Stripe-Version", VERSION).call()?),
        }
    }

    /// `once`: the same one twice is done once.
    pub fn post(&self, path: &str, form: Form, once: Option<&str>) -> Result<Value> {
        match self {
            Stripe::Fake(f) => f.post(path, &form),
            Stripe::Real { base, key } => {
                let mut r = Self::agent().post(format!("{base}{path}")).header("Authorization", format!("Bearer {key}")).header("Stripe-Version", VERSION);
                if let Some(k) = once {
                    r = r.header("Idempotency-Key", k);
                }
                Self::read(r.send_form(form.0)?)
            }
        }
    }

    pub fn delete(&self, path: &str) -> Result<Value> {
        match self {
            Stripe::Fake(f) => f.delete(path),
            Stripe::Real { base, key } => Self::read(Self::agent().delete(format!("{base}{path}")).header("Authorization", format!("Bearer {key}")).header("Stripe-Version", VERSION).call()?),
        }
    }

    /// Make something whose id is ours; that it is there already is as good.
    pub fn make(&self, path: &str, form: Form) -> Result<()> {
        match self.post(path, form, None) {
            Err(e) if refused(&e).is_some_and(|r| r.code == "resource_already_exists") => Ok(()),
            r => r.map(|_| ()),
        }
    }
}

/// An id of Stripe's goes in an address: nothing else may.
pub fn is_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 255 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn signature(secret: &str, t: i64, body: &[u8]) -> String {
    let mut m = <hmac::Hmac<Sha256>>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key length");
    m.update(format!("{t}.").as_bytes());
    m.update(body);
    hex(&m.finalize().into_bytes())
}

/// Is it Stripe who says it, and now? https://docs.stripe.com/webhooks (the signature by hand). `now`: in seconds.
pub fn signed(secret: &str, header: &str, body: &[u8], now: i64) -> bool {
    let parts = || header.split(',').filter_map(|p| p.trim().split_once('='));
    let Some(t) = parts().find(|p| p.0 == "t").and_then(|p| p.1.parse::<i64>().ok()) else { return false };
    if secret.is_empty() || (now - t).abs() > TOLERANCE {
        return false;
    }
    let mine = signature(secret, t, body);
    parts().filter(|p| p.0 == "v1").any(|p| ct_eq(p.1.as_bytes(), mine.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_its_own_notices() {
        let (secret, body, now) = (hex(&folio_cloud_proto::crypto::random::<16>()[..]), br#"{"id":"evt"}"#, 1_800_000_000);
        let ok = signature(&secret, now, body);
        assert!(signed(&secret, &format!("t={now},v0=aa,v1={ok}"), body, now + 200));
        assert!(signed(&secret, &format!("t={now},v1=00,v1={ok}"), body, now));
        assert!(!signed(&secret, &format!("t={now},v1={ok}"), body, now + 301));
        assert!(!signed(&secret, &format!("t={now},v0={ok}"), body, now));
        assert!(!signed(&secret, &format!("t={},v1={ok}", now + 1), body, now));
        assert!(!signed(&secret, &format!("t={now},v1={ok}"), b"{}", now));
        assert!(!signed("", &format!("t={now},v1={}", signature("", now, body)), body, now));
        assert!(is_id("sub_1-A") && !is_id("a/b") && !is_id("") && !is_id("a?b"));
    }
}
