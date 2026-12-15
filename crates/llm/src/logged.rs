//! Writes every request to a provider into Folio's log (`provider_for` wraps each provider in [`Logged`]).
//!
//! Only technical facts: provider, model, host (never the URL: it can carry a key), sizes, tool count, duration,
//! tokens when the server counts them, why it ended, and, when it fails, the status and the server's own error
//! text (`LlmError::detail`). Never what was asked or answered.

use std::time::Instant;

use crate::types::*;

/// A provider that logs what it does.
pub(crate) struct Logged {
    inner: Box<dyn ChatProvider>,
    kind: ProviderKind,
    host: String,
}

impl Logged {
    pub fn new(inner: Box<dyn ChatProvider>, kind: ProviderKind, base_url: &str) -> Self {
        Self { inner, kind, host: host_of(base_url) }
    }
}

/// `api.openai.com`, `127.0.0.1:11434`, never the path or the query (a key can travel in them).
pub(crate) fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or("");
    if authority.is_empty() { "-".into() } else { authority.to_string() }
}

/// The host of a model download for the log: `huggingface.co` and `github.com` as they are; any other (a
/// mirror of the user's organisation) only as «réplica»: that name can say who the user works for.
pub(crate) fn download_host(url: &str) -> String {
    let h = host_of(url);
    let bare = h.split(':').next().unwrap_or("");
    if bare == "huggingface.co" || bare.ends_with(".huggingface.co") || bare == "github.com" || bare == "127.0.0.1" || bare == "localhost" { h } else { "réplica".into() }
}

fn why(e: &LlmError) -> folio_log::Value {
    folio_log::text(e.detail.as_deref().unwrap_or(&e.message))
}

impl ChatProvider for Logged {
    fn kind(&self) -> ProviderKind {
        self.inner.kind()
    }
    fn egress(&self) -> Egress {
        self.inner.egress()
    }
    fn model(&self) -> &str {
        self.inner.model()
    }

    fn chat(&self, req: &ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError> {
        let started = Instant::now();
        let chars: usize = req.messages.iter().map(|m| m.content.chars().count() + m.tool_calls.iter().map(|c| c.raw.chars().count()).sum::<usize>()).sum();
        let images: usize = req.messages.iter().map(|m| m.images.len()).sum();
        folio_log::debug(
            "llm: petición",
            &[
                ("proveedor", self.kind.id().into()),
                ("modelo", folio_log::text(self.inner.model())),
                ("host", folio_log::text(&self.host)),
                ("mensajes", req.messages.len().into()),
                ("caracteres", chars.into()),
                ("imágenes", images.into()),
                ("herramientas", req.tools.len().into()),
                ("max_tokens", req.max_tokens.into()),
                ("contexto", req.context_tokens.into()),
                ("streaming", true.into()),
            ],
        );
        let mut answer_chars = 0usize;
        let r = self.inner.chat(req, cancel, &mut |ev| {
            if let ChatEvent::Token(t) = &ev {
                answer_chars += t.chars().count();
            }
            on_event(ev)
        });
        match &r {
            Ok(done) => {
                let reason = if !done.tool_calls.is_empty() {
                    "tool_calls"
                } else if done.truncated {
                    "length"
                } else {
                    "stop"
                };
                folio_log::info(
                    "llm: respuesta completa",
                    &[
                        ("proveedor", self.kind.id().into()),
                        ("modelo", folio_log::text(self.inner.model())),
                        ("motivo", reason.into()),
                        ("tokens_entrada", done.usage.map(|u| u.prompt_tokens).into()),
                        ("tokens_salida", done.usage.map(|u| u.completion_tokens).into()),
                        ("caracteres_respuesta", answer_chars.into()),
                        ("llamadas", done.tool_calls.len().into()),
                        ("primer_token_ms", done.ttft_ms.into()),
                        ("duración_ms", folio_log::since(started)),
                    ],
                );
            }
            Err(e) if e.kind == ErrorKind::Cancelled => {
                folio_log::info("llm: petición cancelada", &[("proveedor", self.kind.id().into()), ("modelo", folio_log::text(self.inner.model())), ("caracteres_respuesta", answer_chars.into()), ("duración_ms", folio_log::since(started))]);
            }
            Err(e) => {
                folio_log::warn(
                    "llm: petición fallida",
                    &[
                        ("proveedor", self.kind.id().into()),
                        ("modelo", folio_log::text(self.inner.model())),
                        ("host", folio_log::text(&self.host)),
                        ("tipo", crate::engine::kind_word(e.kind).into()),
                        ("detalle", why(e)),
                        ("mensajes", req.messages.len().into()),
                        ("caracteres", chars.into()),
                        ("herramientas", req.tools.len().into()),
                        ("caracteres_respuesta", answer_chars.into()),
                        ("duración_ms", folio_log::since(started)),
                    ],
                );
            }
        }
        r
    }

    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        let started = Instant::now();
        let r = self.inner.list_models();
        match &r {
            Ok(v) => folio_log::debug("llm: lista de modelos", &[("proveedor", self.kind.id().into()), ("host", folio_log::text(&self.host)), ("modelos", v.len().into()), ("duración_ms", folio_log::since(started))]),
            Err(e) => folio_log::warn("llm: no se pudo pedir la lista de modelos", &[("proveedor", self.kind.id().into()), ("host", folio_log::text(&self.host)), ("tipo", crate::engine::kind_word(e.kind).into()), ("detalle", why(e)), ("duración_ms", folio_log::since(started))]),
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_never_carries_a_path_or_a_key() {
        assert_eq!(host_of("https://api.openai.com/v1"), "api.openai.com");
        assert_eq!(host_of("http://user:pw@127.0.0.1:11434/api?key=abc"), "127.0.0.1:11434");
        assert_eq!(host_of(""), "-");
    }
}
