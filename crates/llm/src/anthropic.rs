//! Claude through Anthropic's Messages API with streaming.
//!
//! Official references read for this module (2026-12-14):
//! - Streaming messages: <https://platform.claude.com/docs/en/build-with-claude/streaming>. Flow:
//!   `message_start` (a `Message` with empty content; `message.usage.input_tokens`), per content block
//!   `content_block_start` / `content_block_delta` / `content_block_stop`, one or more `message_delta`
//!   (`delta.stop_reason`, cumulative `usage.output_tokens`), `message_stop`; `ping` events anywhere; `error`
//!   events (`{"type":"error","error":{"type":"overloaded_error",…}}`) can arrive after the 200. Deltas:
//!   `text_delta` (`text`), `thinking_delta` (`thinking`), `signature_delta`, `input_json_delta`. Unknown event
//!   types must be tolerated.
//! - Errors: <https://platform.claude.com/docs/en/api/errors> (400 `invalid_request_error`, 401
//!   `authentication_error`, 403 `permission_error`, 404 `not_found_error`, 413 `request_too_large`, 429
//!   `rate_limit_error`, 500 `api_error`, 529 `overloaded_error`; body `{"type":"error","error":{…}}`). A
//!   connection that closes mid-stream ends without `message_stop`: that is reported as a cut.
//! - Models: <https://platform.claude.com/docs/en/api/models/list> (`GET /v1/models`, `limit` up to 1000,
//!   `has_more`, `last_id` → `after_id`).
//!
//! Headers: `x-api-key`, `anthropic-version: 2023-06-01`. The system message(s) go to the top-level `system`.

use serde_json::{Value, json};

use crate::sse::{self, Flow, HttpPost, SseEvent, StreamParser, Who};
use crate::types::*;

const API_VERSION: &str = "2023-06-01";

#[derive(Debug, Clone)]
pub struct AnthropicProvider {
    cfg: ProviderConfig,
}

impl AnthropicProvider {
    /// An empty `base_url` means `https://api.anthropic.com/v1`.
    pub fn new(mut cfg: ProviderConfig) -> Self {
        if cfg.base_url.trim().is_empty() {
            cfg.base_url = ProviderKind::Anthropic.default_base_url().to_string();
        }
        cfg.base_url = sse::base(&cfg.base_url).to_string();
        Self { cfg }
    }

    fn who(&self) -> Who {
        Who { label: ProviderKind::Anthropic.label(), model: self.cfg.model.clone() }
    }

    fn headers(&self) -> Vec<(&'static str, String)> {
        let mut h = vec![("anthropic-version", API_VERSION.to_string())];
        if let Some(k) = self.cfg.api_key.as_ref().filter(|k| !k.is_empty()) {
            h.push(("x-api-key", k.as_str().to_string()));
        }
        h
    }

    fn body(&self, req: &ChatRequest) -> Vec<u8> {
        let system: Vec<&str> = req.messages.iter().filter(|m| m.role == Role::System).map(|m| m.content.as_str()).collect();
        let messages: Vec<Value> = req
            .messages
            .iter()
            .filter(|m| m.role != Role::System)
            .map(|m| {
                let role = if m.role == Role::Assistant { "assistant" } else { "user" };
                json!({ "role": role, "content": m.content })
            })
            .collect();
        let mut body = json!({
            "model": self.cfg.model,
            "max_tokens": req.max_tokens,
            "messages": messages,
            "temperature": req.temperature.clamp(0.0, 1.0),
            "stream": true,
        });
        if !system.is_empty() {
            body["system"] = json!(system.join("\n\n"));
        }
        serde_json::to_vec(&body).unwrap_or_default()
    }
}

impl ChatProvider for AnthropicProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Anthropic
    }

    fn egress(&self) -> Egress {
        Egress::Cloud { provider: ProviderKind::Anthropic }
    }

    fn model(&self) -> &str {
        &self.cfg.model
    }

    fn chat(&self, req: &ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError> {
        let post = HttpPost { url: format!("{}/messages", self.cfg.base_url), headers: self.headers(), body: self.body(req) };
        let parser = Box::new(AnthropicParser { who: self.who(), input: None, output: None, stop_reason: None });
        sse::run_stream(self.who(), self.cfg.timeout, post, None, parser, cancel, on_event)
    }

    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        let mut out = Vec::new();
        let mut after: Option<String> = None;
        // A few pages at most: the list is short, and a misbehaving server must not loop forever.
        for _ in 0..10 {
            let mut url = format!("{}/models?limit=1000", self.cfg.base_url);
            if let Some(a) = &after {
                url.push_str("&after_id=");
                url.push_str(&encode(a));
            }
            let v = sse::get_json(&self.who(), self.cfg.timeout, &url, &self.headers())?;
            let data = v.get("data").and_then(|d| d.as_array()).ok_or_else(|| self.who().garbled())?;
            out.extend(data.iter().filter_map(|m| m.get("id").and_then(|i| i.as_str()).map(str::to_string)));
            let more = v.get("has_more").and_then(|h| h.as_bool()).unwrap_or(false);
            after = v.get("last_id").and_then(|l| l.as_str()).map(str::to_string);
            if !more || after.is_none() {
                break;
            }
        }
        Ok(out)
    }
}

/// Percent-encodes a query value.
pub(crate) fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

struct AnthropicParser {
    who: Who,
    input: Option<u32>,
    output: Option<u32>,
    stop_reason: Option<String>,
}

impl StreamParser for AnthropicParser {
    fn on_event(&mut self, ev: SseEvent, emit: &mut dyn FnMut(ChatEvent)) -> Result<Flow, LlmError> {
        let v: Value = serde_json::from_str(&ev.data).map_err(|_| self.who.garbled())?;
        let ty = v.get("type").and_then(|t| t.as_str()).or(ev.event.as_deref()).unwrap_or("");
        match ty {
            "message_start" => {
                if let Some(u) = v.pointer("/message/usage") {
                    self.input = sse::as_u32(u.get("input_tokens")).or(self.input);
                    self.output = sse::as_u32(u.get("output_tokens")).or(self.output);
                }
            }
            "content_block_delta" => {
                let delta = v.get("delta").cloned().unwrap_or(Value::Null);
                match delta.get("type").and_then(|t| t.as_str()) {
                    Some("text_delta") => {
                        if let Some(t) = delta.get("text").and_then(|t| t.as_str()).filter(|t| !t.is_empty()) {
                            emit(ChatEvent::Token(t.to_string()));
                        }
                    }
                    Some("thinking_delta") => {
                        if let Some(t) = delta.get("thinking").and_then(|t| t.as_str()).filter(|t| !t.is_empty()) {
                            emit(ChatEvent::Reasoning(t.to_string()));
                        }
                    }
                    _ => {} // signature_delta, input_json_delta, future ones
                }
            }
            "message_delta" => {
                if let Some(r) = v.pointer("/delta/stop_reason").and_then(|r| r.as_str()) {
                    self.stop_reason = Some(r.to_string());
                }
                if let Some(u) = v.get("usage") {
                    // Cumulative counts (streaming docs).
                    self.output = sse::as_u32(u.get("output_tokens")).or(self.output);
                    self.input = sse::as_u32(u.get("input_tokens")).or(self.input);
                }
            }
            "message_stop" => return Ok(Flow::Stop),
            "error" => {
                let err = v.get("error").cloned().unwrap_or(Value::Null);
                return Err(self.who.stream_error(&err));
            }
            _ => {} // ping, content_block_start/stop, unknown new events
        }
        Ok(Flow::Continue)
    }

    fn finish(self: Box<Self>, eof_without_stop: bool) -> Result<(Option<Usage>, bool), LlmError> {
        if eof_without_stop {
            return Err(self.who.cut());
        }
        let usage = (self.input.is_some() || self.output.is_some())
            .then(|| Usage { prompt_tokens: self.input.unwrap_or(0), completion_tokens: self.output.unwrap_or(0) });
        Ok((usage, self.stop_reason.as_deref() == Some("max_tokens")))
    }
}
