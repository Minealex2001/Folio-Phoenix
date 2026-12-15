//! Live check of `ChatProvider::model_context_max` against the real APIs, with keys of a test project the owner
//! gave for this (no card attached). Runs only when the variables exist: `FOLIO_TEST_GEMINI_KEY`,
//! `FOLIO_TEST_ANTHROPIC_KEY`, `FOLIO_TEST_MISTRAL_KEY`. Never in CI. Prints model ids and token counts only, never
//! the key. `./x.ps1 test -p folio-llm --test live_context -- --nocapture`

use std::time::Duration;

use folio_llm::*;
use zeroize::Zeroizing;

fn check(kind: ProviderKind, var: &str) {
    let Ok(key) = std::env::var(var) else {
        eprintln!("{var} not set: {} skipped", kind.id());
        return;
    };
    let cfg = |model: &str| ProviderConfig { kind, base_url: kind.default_base_url().to_string(), model: model.to_string(), api_key: Some(Zeroizing::new(key.clone())), timeout: Duration::from_secs(20) };
    let models = provider_for(cfg("")).list_models().expect("list models");
    assert!(!models.is_empty(), "{} lists no models", kind.id());
    let mut known = 0;
    for m in models.iter().take(12) {
        let max = provider_for(cfg(m)).model_context_max().expect("model context");
        println!("{} {m}: {:?}", kind.id(), max);
        known += usize::from(max.is_some());
    }
    assert!(known > 0, "{} said the context of no model", kind.id());
}

#[test]
fn gemini_says_each_models_context() {
    check(ProviderKind::Gemini, "FOLIO_TEST_GEMINI_KEY");
}

#[test]
fn anthropic_says_each_models_context() {
    check(ProviderKind::Anthropic, "FOLIO_TEST_ANTHROPIC_KEY");
}

#[test]
fn mistral_says_each_models_context() {
    check(ProviderKind::Mistral, "FOLIO_TEST_MISTRAL_KEY");
}
