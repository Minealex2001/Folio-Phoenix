//! Writes every request to a provider into Folio's log (`provider_for` wraps each provider in [`Logged`]).
//!
//! Only technical facts: provider, model, host (never the URL: it can carry a key), sizes, tool count, duration,
//! tokens when the server counts them, why it ended, and, when it fails, the status and the server's own error
//! text (`LlmError::detail`). Never what was asked or answered.

use web_time::Instant;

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
    if bare == "huggingface.co" || bare.ends_with(".huggingface.co") || bare == "github.com" || bare == "127.0.0.1" || bare == "localhost" { h } else { "mirror".into() }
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
    fn model_context_max(&self) -> Result<Option<u32>, LlmError> {
        now(self.model_context_max_later())
    }

    fn model_context_max_later(&self) -> Later<'_, Option<u32>> {
        Box::pin(async move {
            self.inner.model_context_max_later().await
        })
    }

    fn chat(&self, req: &ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError> {
        now(self.chat_later(req, cancel, on_event))
    }

    fn chat_later<'a>(&'a self, req: &'a ChatRequest, cancel: &'a CancelToken, on_event: &'a mut dyn FnMut(ChatEvent)) -> Later<'a, ChatDone> {
        Box::pin(async move {
            let started = Instant::now();
            let chars: usize = req.messages.iter().map(|m| m.content.chars().count() + m.tool_calls.iter().map(|c| c.raw.chars().count()).sum::<usize>()).sum();
            let images: usize = req.messages.iter().map(|m| m.images.len()).sum();
            folio_log::debug(
                "llm: request",
                &[
                    ("provider", self.kind.id().into()),
                    ("model", folio_log::text(self.inner.model())),
                    ("host", folio_log::text(&self.host)),
                    ("messages", req.messages.len().into()),
                    ("chars", chars.into()),
                    ("images", images.into()),
                    ("tools", req.tools.len().into()),
                    ("max_tokens", req.max_tokens.into()),
                    ("context", req.context_tokens.into()),
                    ("native_web_search", req.native_web_search.into()),
                    ("streaming", true.into()),
                ],
            );
            if req.native_web_search && self.kind.native_web_search().is_none() {
                folio_log::debug("llm: native web search not supported by this provider, ignored", &[("provider", self.kind.id().into())]);
            }
            let mut answer_chars = 0usize;
            let r = self.inner.chat_later(req, cancel, &mut |ev| {
                if let ChatEvent::Token(t) = &ev {
                    answer_chars += t.chars().count();
                }
                on_event(ev)
            }).await;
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
                        "llm: response complete",
                        &[
                            ("provider", self.kind.id().into()),
                            ("model", folio_log::text(self.inner.model())),
                            ("reason", reason.into()),
                            ("tokens_in", done.usage.map(|u| u.prompt_tokens).into()),
                            ("tokens_out", done.usage.map(|u| u.completion_tokens).into()),
                            ("answer_chars", answer_chars.into()),
                            ("calls", done.tool_calls.len().into()),
                            ("web_searches", done.web_searches.into()),
                            ("web_citations", done.web_citations.len().into()),
                            ("first_token_ms", done.ttft_ms.into()),
                            ("ms", folio_log::since(started)),
                        ],
                    );
                }
                Err(e) if e.kind == ErrorKind::Cancelled => {
                    folio_log::info("llm: request cancelled", &[("provider", self.kind.id().into()), ("model", folio_log::text(self.inner.model())), ("answer_chars", answer_chars.into()), ("ms", folio_log::since(started))]);
                }
                Err(e) => {
                    folio_log::warn(
                        "llm: request failed",
                        &[
                            ("provider", self.kind.id().into()),
                            ("model", folio_log::text(self.inner.model())),
                            ("host", folio_log::text(&self.host)),
                            ("kind", crate::engine::kind_word(e.kind).into()),
                            ("detail", why(e)),
                            ("messages", req.messages.len().into()),
                            ("chars", chars.into()),
                            ("tools", req.tools.len().into()),
                            ("answer_chars", answer_chars.into()),
                            ("ms", folio_log::since(started)),
                        ],
                    );
                }
            }
            r
        })
    }

    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        now(self.list_models_later())
    }

    fn list_models_later(&self) -> Later<'_, Vec<String>> {
        Box::pin(async move {
            let started = Instant::now();
            let r = self.inner.list_models_later().await;
            match &r {
                Ok(v) => folio_log::debug("llm: model list", &[("provider", self.kind.id().into()), ("host", folio_log::text(&self.host)), ("models", v.len().into()), ("ms", folio_log::since(started))]),
                Err(e) => folio_log::warn("llm: could not fetch model list", &[("provider", self.kind.id().into()), ("host", folio_log::text(&self.host)), ("kind", crate::engine::kind_word(e.kind).into()), ("detail", why(e)), ("ms", folio_log::since(started))]),
            }
            r
        })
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
