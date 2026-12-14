//! `OpenAiCompat`: OpenAI's Chat Completions with streaming, and every server that speaks it — Folio's own engine
//! (llama-server), Ollama (`/v1`), LM Studio (`/v1`), OpenAI itself and Mistral AI.
//!
//! Official references read for this module (2026-12-14):
//! - Chat Completions, create and streaming chunks: <https://developers.openai.com/api/reference/resources/chat>
//!   (formerly <https://platform.openai.com/docs/api-reference/chat-streaming>). Each SSE `data:` line is a
//!   `chat.completion.chunk` whose `choices[0].delta.content` carries text and whose last choice carries
//!   `finish_reason` (`stop`, `length`, `tool_calls`, `content_filter`…). With `stream_options.include_usage`
//!   one more chunk with `choices: []` and the totals in `usage` arrives just before `data: [DONE]`; other chunks
//!   have `usage: null`, and «if the stream is interrupted, you may not receive the final usage chunk».
//! - Models: `GET /models` → `{"data": [{"id": …}]}` (same page family).
//!
//! Tolerances for local servers: `stream_options` may be ignored (no usage then); thinking models stream
//! `delta.reasoning_content` (llama-server, DeepSeek) or `delta.reasoning` (Ollama, LM Studio) — both become
//! [`ChatEvent::Reasoning`]; a server that closes the stream after `finish_reason` without `[DONE]` is accepted;
//! `data: {"error": …}` inside a 200 stream becomes an error.
//!
//! For OpenAI itself the body uses `max_completion_tokens` (`max_tokens` is deprecated there and rejected by
//! reasoning models); the others get `max_tokens`. If OpenAI answers 400 about `temperature` (reasoning models
//! only accept the default), the request is retried once without it.
//!
//! Mistral AI, official references read (2026-12-14):
//! - Chat completion endpoint: <https://docs.mistral.ai/api/endpoint/chat> (`POST https://api.mistral.ai/v1/chat/completions`,
//!   `Authorization: Bearer …`; body `model`, `messages`, `temperature`, `max_tokens`, `stream`, `random_seed`…;
//!   no `stream_options` in the schema; streamed `CompletionChunk` with top-level `usage`, `choices[].delta`,
//!   `finish_reason` `stop` / `length` / `model_length` / `error` / `tool_calls`; `delta.content` is a string
//!   *or an array of chunks*: `{"type":"text","text":…}` and `{"type":"thinking","thinking":[{"type":"text",…}]}`
//!   for reasoning models).
//! - Chat completion guide: <https://docs.mistral.ai/inference/conversations/chat-completion> (usage only in the
//!   final chunk, the one with `finish_reason`; «A missing or invalid API key returns HTTP 401 with a
//!   {"detail": "..."} body»; 500 may also come as `{"detail": …}`).
//! - Models: <https://docs.mistral.ai/api/endpoint/models> (`GET /v1/models` → `{"object":"list","data":[…]}` with
//!   `id` and `capabilities.completion_chat`).
//! Differences handled: `stream_options` is not sent (not in the documented schema, so it could be rejected with
//! a 422 validation error); `model_length` also counts as truncated; array `content` is unpacked; `list_models`
//! keeps only models with `capabilities.completion_chat` (when the field is present). Egress is `Cloud{Mistral}`.

use serde_json::{Value, json};

use crate::sse::{self, Flow, HttpPost, SseEvent, StreamParser, Who};
use crate::types::*;

/// A Chat Completions client. `Debug` shows the config without the key.
#[derive(Debug, Clone)]
pub struct OpenAiCompat {
    cfg: ProviderConfig,
}

impl OpenAiCompat {
    /// Any of `Embedded`, `Ollama`, `LmStudio`, `OpenAi` (others work too and are treated as a local server).
    /// An empty `base_url` falls back to the kind's default.
    pub fn new(mut cfg: ProviderConfig) -> Self {
        if cfg.base_url.trim().is_empty() {
            cfg.base_url = cfg.kind.default_base_url().to_string();
        }
        cfg.base_url = sse::base(&cfg.base_url).to_string();
        Self { cfg }
    }

    fn who(&self) -> Who {
        Who { label: self.cfg.kind.label(), model: self.cfg.model.clone() }
    }

    fn auth_headers(&self) -> Vec<(&'static str, String)> {
        match &self.cfg.api_key {
            Some(k) if !k.is_empty() => vec![("authorization", format!("Bearer {}", k.as_str()))],
            _ => Vec::new(),
        }
    }

    fn body(&self, req: &ChatRequest, with_temperature: bool) -> Vec<u8> {
        let messages: Vec<Value> = req
            .messages
            .iter()
            .map(|m| {
                let role = match m.role {
                    Role::System => "system",
                    Role::User => "user",
                    Role::Assistant => "assistant",
                    Role::Tool => "tool",
                };
                json!({ "role": role, "content": m.content })
            })
            .collect();
        let mut body = json!({
            "model": self.cfg.model,
            "messages": messages,
            "stream": true,
        });
        if self.cfg.kind != ProviderKind::Mistral {
            body["stream_options"] = json!({ "include_usage": true });
        }
        let tokens_field = if self.cfg.kind == ProviderKind::OpenAi { "max_completion_tokens" } else { "max_tokens" };
        body[tokens_field] = json!(req.max_tokens);
        if with_temperature {
            body["temperature"] = json!(req.temperature);
        }
        serde_json::to_vec(&body).unwrap_or_default()
    }
}

impl ChatProvider for OpenAiCompat {
    fn kind(&self) -> ProviderKind {
        self.cfg.kind
    }

    fn egress(&self) -> Egress {
        match self.cfg.kind {
            ProviderKind::OpenAi => Egress::Cloud { provider: ProviderKind::OpenAi },
            ProviderKind::Mistral => Egress::Cloud { provider: ProviderKind::Mistral },
            _ => Egress::of_url(&self.cfg.base_url),
        }
    }

    fn model(&self) -> &str {
        &self.cfg.model
    }

    fn chat(&self, req: &ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError> {
        let post = HttpPost {
            url: format!("{}/chat/completions", self.cfg.base_url),
            headers: self.auth_headers(),
            body: self.body(req, true),
        };
        let retry: Option<sse::Retry> = if self.cfg.kind == ProviderKind::OpenAi {
            let without = self.body(req, false);
            Some(Box::new(move |status, body: &str| {
                let b = body.to_lowercase();
                (status == 400 && b.contains("temperature") && (b.contains("unsupported") || b.contains("not support")))
                    .then(|| without.clone())
            }))
        } else {
            None
        };
        let parser = Box::new(OpenAiParser { who: self.who(), usage: None, finish: None });
        sse::run_stream(self.who(), self.cfg.timeout, post, retry, parser, cancel, on_event)
    }

    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        let v = sse::get_json(&self.who(), self.cfg.timeout, &format!("{}/models", self.cfg.base_url), &self.auth_headers())?;
        let data = v.get("data").and_then(|d| d.as_array()).ok_or_else(|| self.who().garbled())?;
        Ok(data
            .iter()
            // Mistral lists embedding/OCR models too: keep the chat ones (field absent elsewhere → keep).
            .filter(|m| m.pointer("/capabilities/completion_chat").and_then(|c| c.as_bool()) != Some(false))
            .filter_map(|m| m.get("id").and_then(|i| i.as_str()).map(str::to_string))
            .collect())
    }
}

struct OpenAiParser {
    who: Who,
    usage: Option<Usage>,
    finish: Option<String>,
}

impl StreamParser for OpenAiParser {
    fn on_event(&mut self, ev: SseEvent, emit: &mut dyn FnMut(ChatEvent)) -> Result<Flow, LlmError> {
        let data = ev.data.trim();
        if data == "[DONE]" {
            return Ok(Flow::Stop);
        }
        if data.is_empty() {
            return Ok(Flow::Continue);
        }
        let v: Value = serde_json::from_str(data).map_err(|_| self.who.garbled())?;
        if let Some(err) = v.get("error") {
            let err = if err.is_string() { json!({ "message": err }) } else { err.clone() };
            return Err(self.who.stream_error(&err));
        }
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            self.usage = Some(Usage {
                prompt_tokens: sse::as_u32(u.get("prompt_tokens")).unwrap_or(0),
                completion_tokens: sse::as_u32(u.get("completion_tokens")).unwrap_or(0),
            });
        }
        if let Some(choice) = v.get("choices").and_then(|c| c.as_array()).and_then(|c| c.first()) {
            if let Some(delta) = choice.get("delta") {
                for key in ["reasoning_content", "reasoning"] {
                    if let Some(r) = delta.get(key).and_then(|r| r.as_str()).filter(|r| !r.is_empty()) {
                        emit(ChatEvent::Reasoning(r.to_string()));
                        break;
                    }
                }
                match delta.get("content") {
                    Some(Value::String(t)) if !t.is_empty() => emit(ChatEvent::Token(t.clone())),
                    // Mistral: an array of typed chunks (text, thinking…).
                    Some(Value::Array(chunks)) => emit_chunks(chunks, false, emit),
                    _ => {}
                }
            }
            if let Some(f) = choice.get("finish_reason").and_then(|f| f.as_str()) {
                self.finish = Some(f.to_string());
            }
        }
        Ok(Flow::Continue)
    }

    fn finish(self: Box<Self>, eof_without_stop: bool) -> Result<(Option<Usage>, bool), LlmError> {
        if eof_without_stop && self.finish.is_none() {
            return Err(self.who.cut());
        }
        Ok((self.usage, matches!(self.finish.as_deref(), Some("length") | Some("model_length"))))
    }
}

/// Mistral's content chunks: `text` → Token (Reasoning inside a `thinking` chunk), `thinking` → its inner chunks
/// as Reasoning; other kinds (references, images…) are skipped.
fn emit_chunks(chunks: &[Value], thinking: bool, emit: &mut dyn FnMut(ChatEvent)) {
    for c in chunks {
        match c.get("type").and_then(|t| t.as_str()).unwrap_or("text") {
            "text" => {
                if let Some(t) = c.get("text").and_then(|t| t.as_str()).filter(|t| !t.is_empty()) {
                    emit(if thinking { ChatEvent::Reasoning(t.to_string()) } else { ChatEvent::Token(t.to_string()) });
                }
            }
            "thinking" => match c.get("thinking") {
                Some(Value::Array(inner)) => emit_chunks(inner, true, emit),
                Some(Value::String(t)) if !t.is_empty() => emit(ChatEvent::Reasoning(t.clone())),
                _ => {}
            },
            _ => {}
        }
    }
}
