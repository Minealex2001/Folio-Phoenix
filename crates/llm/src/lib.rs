//! Quill's model providers behind one interface (docs/QUILL_ARQUITECTURA.md).
//!
//! Everything here is blocking and plain Rust: the app runs it on background threads. No GPUI, no store.
//! Secrets (API keys) only travel in [`ProviderConfig::api_key`]; they never appear in `Debug`, errors or logs.

pub mod types;
pub use types::*;

// Providers (owner: providers agent).
pub mod acp;
pub mod anthropic;
pub mod fake;
pub mod gemini;
pub mod lmstudio;
pub mod media;
pub mod ollama;
pub mod openai;
mod logged;
pub mod model_docs;
pub mod pricing;
mod sse;

// Embedded engine, model catalogue, download, hardware rule (owner: engine agent).
pub mod catalog;
pub mod download;
pub mod engine;
pub mod hardware;

pub use anthropic::AnthropicProvider;
pub use fake::{FakeCall, FakeProvider, FakeScript};
pub use gemini::GeminiProvider;
pub use ollama::OllamaNative;
pub use openai::OpenAiCompat;

/// Those that somebody else brings: Gemini Nano, the app of a phone; Quill Cloud, `folio_quill::cloud`.
struct NotHere(ProviderKind);

impl NotHere {
    fn error(&self) -> LlmError {
        LlmError::new(ErrorKind::Engine, self.0.label()).with_detail("this provider is made elsewhere")
    }
}

impl ChatProvider for NotHere {
    fn kind(&self) -> ProviderKind {
        self.0
    }
    fn egress(&self) -> Egress {
        Egress::Local
    }
    fn model(&self) -> &str {
        ""
    }
    fn chat(&self, _: &ChatRequest, _: &CancelToken, _: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError> {
        Err(self.error())
    }
    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        Err(self.error())
    }
}

/// The chat provider for a configuration: the embedded engine, LM Studio, OpenAI, Mistral, Meta and DeepSeek speak Chat
/// Completions ([`OpenAiCompat`]); Ollama uses its native API ([`OllamaNative`], the only one that sets the context); Anthropic and Gemini have their own clients; `Fake` is deterministic.
pub fn provider_for(cfg: ProviderConfig) -> Box<dyn ChatProvider> {
    let (kind, base_url) = (cfg.kind, cfg.base_url.clone());
    let inner: Box<dyn ChatProvider> = match cfg.kind {
        ProviderKind::Embedded
        | ProviderKind::LmStudio
        | ProviderKind::OpenAi
        | ProviderKind::Mistral
        | ProviderKind::Meta
        | ProviderKind::DeepSeek => {
            Box::new(OpenAiCompat::new(cfg))
        }
        ProviderKind::Ollama => Box::new(OllamaNative::new(cfg)),
        ProviderKind::Anthropic => Box::new(AnthropicProvider::new(cfg)),
        ProviderKind::Gemini => Box::new(GeminiProvider::new(cfg)),
        ProviderKind::Copilot => Box::new(acp::CopilotAcp::new(cfg)),
        ProviderKind::Nano | ProviderKind::Cloud => return Box::new(NotHere(cfg.kind)),
        ProviderKind::Fake => return Box::new(FakeProvider::from_config(&cfg)),
    };
    Box::new(logged::Logged::new(inner, kind, &base_url))
}
