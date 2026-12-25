//! What a request with the user's own key cost, estimated: tokens counted by Folio × the price the provider publishes
//! for the model (`folio_llm::pricing`, read from its official page), in US dollars, and in euros with the European
//! Central Bank's daily rate. Nothing is hard-coded: when a page cannot be read or no longer says the price, there is
//! no estimate (never a guess).
//!
//! Pages are read at most once a day per model (once an hour after a failure), in the background, while the answer
//! is still coming: [`warm`] before the request, [`estimate`] after it.

use std::collections::HashMap;
use std::sync::{Condvar, Mutex};
use web_time::{Duration, Instant};

use folio_llm::ProviderKind;
use folio_llm::pricing::Price;

const FRESH: Duration = Duration::from_secs(24 * 3600);
const RETRY: Duration = Duration::from_secs(3600);
/// How long [`estimate`] waits for a page still being read.
const WAIT: Duration = Duration::from_secs(4);

#[derive(Clone)]
enum Entry {
    Reading,
    Got(Instant, Option<Price>),
}

#[derive(Default)]
struct Cache {
    prices: HashMap<(ProviderKind, String), Entry>,
    eur: Option<(Instant, Option<f64>)>,
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);
static READ: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

fn with<R>(f: impl FnOnce(&mut Cache) -> R) -> R {
    let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Cache::default))
}

/// The providers that publish a price per token for the models Folio talks to with the user's key.
/// Not in a browser: their pages with the prices cannot be read from another's.
pub fn priced(kind: ProviderKind) -> bool {
    cfg!(not(target_arch = "wasm32")) && matches!(kind, ProviderKind::OpenAi | ProviderKind::Anthropic | ProviderKind::Gemini | ProviderKind::Mistral | ProviderKind::DeepSeek)
}

fn now_unix() -> i64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Starts reading the model's price (and the euro rate) if it is not known or is old. Returns at once.
pub fn warm(kind: ProviderKind, model: &str, base_url: &str) {
    if !priced(kind) {
        return;
    }
    if super::service::fake_mode() {
        // debug: `FOLIO_QUILL_FAKE_PRICE=<input>,<output>` (USD per million) and `FOLIO_QUILL_FAKE_EUR=<USD per EUR>`
        let p = super::service::debug_env("FOLIO_QUILL_FAKE_PRICE").and_then(|v| {
            let (i, o) = v.split_once(',')?;
            Some(Price { input: i.trim().parse().ok()?, output: o.trim().parse().ok()?, long: None, currency: "USD".into(), source: "test" })
        });
        let eur = super::service::debug_env("FOLIO_QUILL_FAKE_EUR").and_then(|v| v.parse().ok());
        with(|c| {
            c.prices.insert((kind, model.to_string()), Entry::Got(Instant::now(), p));
            c.eur = Some((Instant::now(), eur));
        });
        return;
    }
    let key = (kind, model.to_string());
    let start = with(|c| {
        let stale = match c.prices.get(&key) {
            None => true,
            Some(Entry::Reading) => false,
            Some(Entry::Got(at, p)) => at.elapsed() > if p.is_some() { FRESH } else { RETRY },
        };
        if stale {
            c.prices.insert(key.clone(), Entry::Reading);
        }
        stale
    });
    if start {
        let base = base_url.to_string();
        crate::threads::Builder::new()
            .name("quill-price".into())
            .spawn(move || {
                let p = match folio_llm::pricing::price_for(key.0, &key.1, &base, now_unix()) {
                    Ok(p) => p,
                    Err(e) => {
                        crate::diag::info("quill: price not read", &[("provider", key.0.id().into()), ("why", crate::diag::text(e.detail.as_deref().unwrap_or(&e.message)))]);
                        None
                    }
                };
                crate::diag::debug("quill: price", &[("provider", key.0.id().into()), ("found", p.is_some().into())]);
                with(|c| c.prices.insert(key, Entry::Got(Instant::now(), p)));
                READ.1.notify_all();
            })
            .ok();
    }
    let eur_stale = with(|c| match c.eur {
        None => true,
        Some((at, r)) => at.elapsed() > if r.is_some() { FRESH } else { RETRY },
    });
    if eur_stale {
        with(|c| c.eur = Some((Instant::now(), c.eur.and_then(|e| e.1))));
        crate::threads::Builder::new()
            .name("quill-eur".into())
            .spawn(|| {
                let r = folio_llm::pricing::usd_per_eur().ok().flatten();
                crate::diag::debug("quill: euro rate", &[("found", r.is_some().into())]);
                with(|c| c.eur = Some((Instant::now(), r)));
            })
            .ok();
    }
}

/// What `sent` and `received` tokens cost with this model, in US dollars, when its price is known. Waits a little
/// for a page being read ([`warm`]).
pub fn estimate(kind: ProviderKind, model: &str, sent: u64, received: u64) -> Option<f64> {
    if !priced(kind) {
        return None;
    }
    let key = (kind, model.to_string());
    let until = Instant::now() + WAIT;
    loop {
        match with(|c| c.prices.get(&key).cloned()) {
            Some(Entry::Got(_, p)) => return p.map(|p| p.cost(sent, received)),
            Some(Entry::Reading) => {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return None;
                }
                let g = READ.0.lock().unwrap_or_else(|e| e.into_inner());
                let _ = READ.1.wait_timeout(g, left.min(Duration::from_millis(250)));
            }
            None => return None,
        }
    }
}

/// US dollars per euro (ECB reference rate), when read today.
pub fn usd_per_eur() -> Option<f64> {
    with(|c| c.eur.and_then(|e| e.1))
}

/// For tests: a known price without reading any page.
#[cfg(test)]
pub fn set_for_test(kind: ProviderKind, model: &str, p: Option<Price>, eur: Option<f64>) {
    with(|c| {
        c.prices.insert((kind, model.to_string()), Entry::Got(Instant::now(), p));
        c.eur = Some((Instant::now(), eur));
    });
}
