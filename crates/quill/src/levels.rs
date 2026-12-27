//! How much of a cloud model's context Quill uses: Ahorro / Normal / Amplio / Máximo (owner, 2026-12-15: «que sea dinámico,
//! no hardcodeado»): 1/8, 1/4, 1/2 and all of what the model takes, as its provider says it. What is chosen is the
//! level's number, 1 to 4, so it follows the model. The same on a computer (`quill/context.rs`) and on the phone.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use folio_i18n::tr_static;
use web_time::Instant;

pub const IDS: [u32; 4] = [1, 2, 3, 4];
/// The level used when none was chosen: Normal (a quarter of the model; 32K for a 128K model).
pub const DEFAULT: u32 = 2;
/// The smallest level offered: below it Quill's own instructions and tools leave little room.
pub const MIN: u32 = 16_384;
/// What a model is assumed to take when its provider does not say.
pub const UNKNOWN_MAX: u32 = 131_072;

/// The four levels of a model that takes `max` tokens, rounded down (to a multiple of 1024 when the model's figure is
/// one, else of 1000) and never under [`MIN`] (nor over `max`).
pub fn tokens(max: u32) -> [u32; 4] {
    let unit = if max % 1024 == 0 { 1024 } else { 1000 };
    let at = |div: u32| {
        let v = max / div;
        let v = if v >= unit { v / unit * unit } else { v };
        v.max(MIN).min(max)
    };
    [at(8), at(4), at(2), max]
}

/// The position (0-3) of a chosen level; Normal when none (or a value of another kind).
pub fn index(chosen: Option<u32>) -> usize {
    (chosen.filter(|t| IDS.contains(t)).unwrap_or(DEFAULT) - 1) as usize
}

/// What each level is called and what fits in it.
pub fn texts() -> [(&'static str, &'static str); 4] {
    [
        (tr_static!("quillui-ctx-cl-saver"), tr_static!("quillui-ctx-cl-saver-fits")),
        (tr_static!("quillui-ctx-cl-normal"), tr_static!("quillui-ctx-cl-normal-fits")),
        (tr_static!("quillui-ctx-cl-wide"), tr_static!("quillui-ctx-cl-wide-fits")),
        (tr_static!("quillui-ctx-cl-max"), tr_static!("quillui-ctx-cl-max-fits")),
    ]
}

/// A token count as people read it: 32K, 200K, 1M.
pub fn label(t: u32) -> String {
    if t >= 1_000_000 {
        let m = format!("{:.1}", t as f64 / 1_000_000.);
        let m = m.trim_end_matches(".0");
        format!("{}M", folio_i18n::pick(m.replace('.', ","), m.to_string()))
    } else if t >= 1024 && t % 1024 == 0 {
        format!("{}K", t / 1024)
    } else if t >= 1000 {
        format!("{}K", (t as f64 / 1000.).round() as u32)
    } else {
        t.to_string()
    }
}

/// The new limit after a model refused a question within `used` tokens: three quarters of it, or a little under the
/// figure its error states. `None`: it cannot go lower.
pub fn cut(used: usize, stated: Option<u32>) -> Option<u32> {
    /// A model that refuses even this much has another problem.
    const FLOOR: u32 = 4096;
    let cap = match stated.filter(|n| (*n as usize) < used) {
        Some(n) => (n as u64 * 9 / 10) as u32,
        None => (used as u64 * 3 / 4).min(u32::MAX as u64) as u32,
    };
    (cap >= FLOOR).then_some(cap)
}

/// What the models of the phone take, as they said and as they refused, while Folio runs.
#[derive(Default)]
struct Known {
    /// When it was asked and what it said.
    said: HashMap<String, (Instant, Option<u32>)>,
    cap: HashMap<String, u32>,
}

static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
/// A model's limit does not change: asked again once an hour.
const TTL: Duration = Duration::from_secs(3600);

fn with<T>(f: impl FnOnce(&mut Known) -> T) -> T {
    f(KNOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default))
}

fn key(c: &folio_llm::ProviderConfig) -> String {
    format!("{}|{}|{}", c.kind.id(), c.base_url, c.model)
}

/// What the model takes, if it was said.
pub fn max_of(c: &folio_llm::ProviderConfig) -> Option<u32> {
    with(|k| k.said.get(&key(c)).and_then(|s| s.1))
}

/// Ask its provider, unless it said it within the hour (blocking). What it takes.
pub fn ask(c: folio_llm::ProviderConfig) -> Option<u32> {
    let name = key(&c);
    if let Some(m) = with(|k| k.said.get(&name).filter(|s| s.0.elapsed() < TTL).map(|s| s.1)) {
        return m;
    }
    let kind = c.kind;
    let max = folio_llm::at_once(folio_llm::provider_for(c).model_context_max_later()).and_then(|r| match r {
        Ok(m) => m,
        Err(e) => {
            folio_log::info("quill: model context not read", &[("provider", kind.id().into()), ("why", folio_log::text(e.detail.as_deref().unwrap_or(&e.message)))]);
            None
        }
    });
    with(|k| k.said.insert(name, (Instant::now(), max)));
    max
}

/// The tokens the model is used with at the chosen level, no more than it was seen to take.
pub fn in_use(c: &folio_llm::ProviderConfig, chosen: Option<u32>) -> usize {
    let n = tokens(max_of(c).unwrap_or(UNKNOWN_MAX))[index(chosen)];
    with(|k| k.cap.get(&key(c)).copied()).map_or(n, |cap| n.min(cap)) as usize
}

/// It refused `used` tokens. Whether it is worth asking again with fewer.
pub fn refused(c: &folio_llm::ProviderConfig, used: usize, stated: Option<u32>) -> bool {
    let Some(cap) = cut(used, stated) else { return false };
    with(|k| {
        let name = key(c);
        if k.cap.get(&name).is_some_and(|was| *was <= cap) {
            return false;
        }
        k.cap.insert(name, cap);
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_follows_its_model() {
        assert_eq!(tokens(131_072), [16_384, 32_768, 65_536, 131_072]);
        assert_eq!(tokens(1_000_000), [125_000, 250_000, 500_000, 1_000_000]);
        assert_eq!(tokens(8_000), [8_000; 4]);
        assert_eq!((index(None), index(Some(4)), index(Some(16_384))), (1, 3, 1));
        assert_eq!((label(32_768), label(1_048_576), label(200_000)), ("32K".into(), "1M".into(), "200K".into()));
    }

    #[test]
    fn a_refusal_is_learnt_once() {
        let c = folio_llm::ProviderConfig { kind: folio_llm::ProviderKind::Mistral, base_url: "http://test".into(), model: "refuses".into(), api_key: None, timeout: Duration::from_secs(1) };
        assert_eq!(in_use(&c, None), 32_768);
        assert!(refused(&c, 32_768, None));
        assert_eq!(in_use(&c, None), 24_576);
        assert!(!refused(&c, 32_768, None), "nothing new");
        assert!(refused(&c, 24_576, Some(10_000)));
        assert_eq!(in_use(&c, Some(4)), 9_000);
        assert!(!refused(&c, 4_096, None));
    }
}
