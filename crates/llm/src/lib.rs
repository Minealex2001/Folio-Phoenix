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

// `pub fn provider_for(cfg: ProviderConfig) -> Box<dyn ChatProvider>`: added by the providers agent.
