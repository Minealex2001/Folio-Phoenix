//! LM Studio: the context a model is loaded with, from its own REST API (not the OpenAI-compatible `/v1`, which says
//! nothing about it).
//!
//! Official references read (2026-12-14):
//! - List models: <https://lmstudio.ai/docs/developer/rest/list> — `GET /api/v1/models` →
//!   `{"models":[{"type","key","display_name","loaded_instances":[{"id","config":{"context_length",…}}],
//!   "max_context_length",…}]}`; `loaded_instances` is empty when the model is not loaded.
//! - Endpoints (v0, older): <https://lmstudio.ai/docs/developer/rest/endpoints> — `GET /api/v0/models/{model}` with
//!   `state` and `max_context_length`. The page documents no loaded-context field there, so the fallback reads
//!   `loaded_context_length` when a version sends it (it does in practice) and otherwise only the maximum.
//!
//! The base URL kept by the app is `http://127.0.0.1:1234/v1`; the REST API hangs from the root without `/v1`.

use serde_json::Value;

use crate::sse::{self, Who};
use crate::types::*;

/// What LM Studio says about the context of a model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LmContext {
    /// The context (tokens) the model is loaded with right now; `None` if it is not loaded.
    pub loaded: Option<u32>,
    /// The most the model supports, if LM Studio says.
    pub max: Option<u32>,
}

fn root(url: &str) -> String {
    let u = sse::base(if url.trim().is_empty() { ProviderKind::LmStudio.default_base_url() } else { url });
    sse::base(u.strip_suffix("/v1").unwrap_or(u)).to_string()
}

/// The context of `cfg.model` in LM Studio. Tries `GET /api/v1/models`; if the server has no such endpoint (404), the
/// older `GET /api/v0/models/{model}`. A model missing from the answer gives `LmContext::default()`.
pub fn loaded_context(cfg: &ProviderConfig) -> Result<LmContext, LlmError> {
    let who = Who { label: ProviderKind::LmStudio.label(), model: cfg.model.clone(), tools: false };
    let root = root(&cfg.base_url);
    match sse::get_json(&who, cfg.timeout, &format!("{root}/api/v1/models"), &[]) {
        Ok(v) => Ok(parse_v1(&v, &cfg.model)),
        Err(e) if e.kind == ErrorKind::ModelNotFound => {
            // Old LM Studio: no v1 endpoint (404 is read as «model missing» by the shared classifier).
            let v = sse::get_json(&who, cfg.timeout, &format!("{root}/api/v0/models/{}", cfg.model), &[])?;
            Ok(parse_v0(&v))
        }
        Err(e) => Err(e),
    }
}

fn parse_v1(v: &Value, model: &str) -> LmContext {
    let Some(m) = v.get("models").and_then(|m| m.as_array()).and_then(|ms| {
        ms.iter().find(|m| {
            m.get("key").and_then(|k| k.as_str()) == Some(model)
                || m.get("loaded_instances").and_then(|l| l.as_array()).is_some_and(|l| l.iter().any(|i| i.get("id").and_then(|i| i.as_str()) == Some(model)))
        })
    }) else {
        return LmContext::default();
    };
    let loaded = m
        .get("loaded_instances")
        .and_then(|l| l.as_array())
        .and_then(|l| l.iter().find(|i| i.get("id").and_then(|i| i.as_str()) == Some(model)).or_else(|| l.first()))
        .and_then(|i| sse::as_u32(i.pointer("/config/context_length")));
    LmContext { loaded, max: sse::as_u32(m.get("max_context_length")) }
}

fn parse_v0(v: &Value) -> LmContext {
    let loaded = if v.get("state").and_then(|s| s.as_str()) == Some("loaded") { sse::as_u32(v.get("loaded_context_length")) } else { None };
    LmContext { loaded, max: sse::as_u32(v.get("max_context_length")) }
}
