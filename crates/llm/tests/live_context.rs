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

/// The official model pages of OpenAI and Meta (no key needed): only with `FOLIO_TEST_DOCS=1`.
#[test]
fn openai_and_meta_pages_say_the_context() {
    if std::env::var("FOLIO_TEST_DOCS").is_err() {
        eprintln!("FOLIO_TEST_DOCS not set: docs skipped");
        return;
    }
    let cfg = |kind: ProviderKind, model: &str| ProviderConfig { kind, base_url: kind.default_base_url().to_string(), model: model.to_string(), api_key: None, timeout: Duration::from_secs(20) };
    for m in ["gpt-6.3-astra", "gpt-6-luna"] {
        let n = folio_llm::model_docs::openai_context(&cfg(ProviderKind::OpenAi, m)).expect("openai page");
        println!("openai {m}: {n:?}");
        assert!(n.is_some(), "{m}");
    }
    for m in ["muse-wonder-1.0", "muse-spark-1.3"] {
        let n = folio_llm::model_docs::meta_context(&cfg(ProviderKind::Meta, m)).expect("meta page");
        println!("meta {m}: {n:?}");
        assert!(n.is_some(), "{m}");
    }
}
