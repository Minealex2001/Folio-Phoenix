//! Quill's model providers behind one interface (docs/QUILL_ARQUITECTURA.md).
//!
//! Everything here is blocking and plain Rust: the app runs it on background threads. No GPUI, no store.
//! Secrets (API keys) only travel in [`ProviderConfig::api_key`]; they never appear in `Debug`, errors or logs.

pub mod types;
pub use types::*;

// Providers (owner: providers agent).
pub mod anthropic;
pub mod fake;
pub mod gemini;
pub mod openai;
mod sse;

// Embedded engine, model catalogue, download, hardware rule (owner: engine agent).
pub mod catalog;
pub mod download;
pub mod engine;
pub mod hardware;

pub use anthropic::AnthropicProvider;
pub use fake::{FakeCall, FakeProvider, FakeScript};
pub use gemini::GeminiProvider;
pub use openai::OpenAiCompat;

/// The chat provider for a configuration: the embedded engine, Ollama, LM Studio, OpenAI, Mistral, Meta and DeepSeek speak Chat
/// Completions ([`OpenAiCompat`]); Anthropic and Gemini have their own clients; `Fake` is deterministic.
pub fn provider_for(cfg: ProviderConfig) -> Box<dyn ChatProvider> {
    match cfg.kind {
        ProviderKind::Embedded
        | ProviderKind::Ollama
        | ProviderKind::LmStudio
        | ProviderKind::OpenAi
        | ProviderKind::Mistral
        | ProviderKind::Meta
        | ProviderKind::DeepSeek => {
            Box::new(OpenAiCompat::new(cfg))
        }
        ProviderKind::Anthropic => Box::new(AnthropicProvider::new(cfg)),
        ProviderKind::Gemini => Box::new(GeminiProvider::new(cfg)),
        ProviderKind::Fake => Box::new(FakeProvider::from_config(&cfg)),
    }
}
