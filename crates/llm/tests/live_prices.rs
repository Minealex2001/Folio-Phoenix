//! Live check of the price readers against the providers' official public pricing pages (no key needed). Only with
//! `FOLIO_TEST_DOCS=1`, never in CI. Prints prices only. `RUST_TEST_NOCAPTURE=1`.

use folio_llm::pricing::*;
use folio_llm::ProviderKind;

#[test]
fn official_pages_give_prices() {
    if std::env::var("FOLIO_TEST_DOCS").is_err() {
        eprintln!("FOLIO_TEST_DOCS not set: docs skipped");
        return;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let cases = [
        (ProviderKind::OpenAi, "gpt-6.3-astra"),
        (ProviderKind::Anthropic, "claude-opus-5-5"),
        (ProviderKind::Anthropic, "claude-haiku-5-5"),
        (ProviderKind::Gemini, "gemini-4-neon"),
        (ProviderKind::Mistral, "mistral-small-latest"),
        (ProviderKind::DeepSeek, "deepseek-flash"),
    ];
    for (kind, model) in cases {
        let p = price_for(kind, model, kind.default_base_url(), now).expect("page");
        println!("{} {model}: {p:?}", kind.id());
        assert!(p.is_some(), "{model}");
    }
    let r = usd_per_eur().expect("ecb");
    println!("ecb USD per EUR: {r:?}");
    assert!(r.is_some());
}
