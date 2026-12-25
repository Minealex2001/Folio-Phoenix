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
//!
//! # Tools
//!
//! References read (2026-12-14):
//! - Define tools: <https://platform.claude.com/docs/en/agents-and-tools/tool-use/define-tools> — `tools: [{name,
//!   description, input_schema}]`; `tool_choice` is `auto` by default when tools are given (not sent; some models
//!   reject forced tool use).
//! - Handle tool calls: <https://platform.claude.com/docs/en/agents-and-tools/tool-use/handle-tool-calls> — the
//!   response has `stop_reason: "tool_use"` and `tool_use` blocks `{id, name, input}`; the next request repeats the
//!   assistant content and adds *one* `user` message with a `tool_result` block `{tool_use_id, content}` per call,
//!   results first («Any text must come AFTER all tool results»), immediately after the assistant turn.
//! - Streaming (link above): `content_block_start` with `{"type":"tool_use","id","name","input":{}}`, then
//!   `input_json_delta` deltas whose `partial_json` pieces join into the input JSON (the first may be empty; an
//!   empty total means `{}`), then `content_block_stop`. Calls are kept in block order.
//!
//! # Web search ([`ChatRequest::native_web_search`])
//!
//! References read (2026-12-16):
//! - <https://platform.claude.com/docs/en/agents-and-tools/tool-use/web-search-tool>: server tool
//!   `{"type":"web_search_20250305","name":"web_search","max_uses":N}` next to client tools. The basic version is
//!   used: the later ones (`_20260209`, `_20260318`) add dynamic filtering through code execution, which is not
//!   ZDR-eligible by default and not on every model. The API runs the searches; the stream has a
//!   `server_tool_use` block (`name: "web_search"`) and a `web_search_tool_result` block (results, or an error
//!   object: the search failing is still a 200); text cites with `web_search_result_location` citations
//!   (`url`, `title`, `cited_text`); `usage.server_tool_use.web_search_requests` counts the searches.
//!   «When displaying API outputs directly to end users, citations must be included to the original source.»
//!   An organization admin can disable it: the request then fails with a 400 `invalid_request_error`.
//! - Streaming of citations: <https://platform.claude.com/docs/en/build-with-claude/citations> («Streaming
//!   support»): `content_block_delta` with `{"type":"citations_delta","citation":{…}}`.
//! - `pause_turn`: a long search turn can stop with it and continue only by sending the paused assistant content
//!   back unchanged. Folio's history does not keep server blocks (`server_tool_use`, `web_search_tool_result` with
//!   `encrypted_content`), so they are dropped from later requests (the model then no longer sees those results,
//!   no error) and `pause_turn` is reported as `truncated`, which the agent continues like a cut answer.

use serde_json::{Value, json};

use crate::sse::{self, Finished, Flow, HttpPost, SseEvent, StreamParser, Who};
use crate::types::*;

const API_VERSION: &str = "2023-06-01";
/// Searches allowed per request (`max_uses`): single facts take 1–3 according to the docs.
const WEB_SEARCH_MAX_USES: u32 = 3;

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
        Who { label: ProviderKind::Anthropic.label(), model: self.cfg.model.clone(), tools: false }
    }

    fn headers(&self) -> Vec<(&'static str, String)> {
        let mut h = vec![("anthropic-version", API_VERSION.to_string())];
        // Without it Anthropic does not answer to a page (https://platform.claude.com/docs/en/api/overview).
        if cfg!(target_arch = "wasm32") {
            h.push(("anthropic-dangerous-direct-browser-access", "true".to_string()));
        }
        if let Some(k) = self.cfg.api_key.as_ref().filter(|k| !k.is_empty()) {
            h.push(("x-api-key", k.as_str().to_string()));
        }
        h
    }

    fn body(&self, req: &ChatRequest) -> Vec<u8> {
        let system: Vec<&str> = req.messages.iter().filter(|m| m.role == Role::System).map(|m| m.content.as_str()).collect();
        let messages = history(&req.messages);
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
        if !req.tools.is_empty() {
            let tools: Vec<Value> = req
                .tools
                .iter()
                .map(|t| json!({ "name": t.name, "description": t.description, "input_schema": t.parameters }))
                .collect();
            body["tools"] = json!(tools);
        }
        if req.native_web_search {
            let tool = json!({ "type": "web_search_20250305", "name": "web_search", "max_uses": WEB_SEARCH_MAX_USES });
            match body.get_mut("tools").and_then(Value::as_array_mut) {
                Some(tools) => tools.push(tool),
                None => body["tools"] = json!([tool]),
            }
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
        now(self.chat_later(req, cancel, on_event))
    }

    fn chat_later<'a>(&'a self, req: &'a ChatRequest, cancel: &'a CancelToken, on_event: &'a mut dyn FnMut(ChatEvent)) -> Later<'a, ChatDone> {
        Box::pin(async move {
            let post = HttpPost { url: format!("{}/messages", self.cfg.base_url), headers: self.headers(), body: self.body(req) };
            let who = Who { tools: !req.tools.is_empty(), ..self.who() };
            let parser = Box::new(AnthropicParser { who: who.clone(), input: None, output: None, stop_reason: None, calls: Vec::new(), citations: Vec::new(), searches: None, search_blocks: 0 });
            sse::run_stream_later(who, self.cfg.timeout, post, None, parser, cancel, on_event).await
        })
    }

    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        now(self.list_models_later())
    }

    fn list_models_later(&self) -> Later<'_, Vec<String>> {
        Box::pin(async move {
            let mut out = Vec::new();
            let mut after: Option<String> = None;
            // A few pages at most: the list is short, and a misbehaving server must not loop forever.
            for _ in 0..10 {
                let mut url = format!("{}/models?limit=1000", self.cfg.base_url);
                if let Some(a) = &after {
                    url.push_str("&after_id=");
                    url.push_str(&encode(a));
                }
                let v = sse::get_json_later(&self.who(), self.cfg.timeout, &url, &self.headers()).await?;
                let data = v.get("data").and_then(|d| d.as_array()).ok_or_else(|| self.who().garbled())?;
                out.extend(data.iter().filter_map(|m| m.get("id").and_then(|i| i.as_str()).map(str::to_string)));
                let more = v.get("has_more").and_then(|h| h.as_bool()).unwrap_or(false);
                after = v.get("last_id").and_then(|l| l.as_str()).map(str::to_string);
                if !more || after.is_none() {
                    break;
                }
            }
            Ok(out)
        })
    }

    /// `GET /v1/models/{id}` → `max_input_tokens` (https://platform.claude.com/docs/en/api/models-list).
    fn model_context_max(&self) -> Result<Option<u32>, LlmError> {
        now(self.model_context_max_later())
    }

    fn model_context_max_later(&self) -> Later<'_, Option<u32>> {
        Box::pin(async move {
            if self.cfg.model.trim().is_empty() {
                return Ok(None);
            }
            let url = format!("{}/models/{}", self.cfg.base_url, encode(self.cfg.model.trim()));
            let v = sse::get_json_later(&self.who(), self.cfg.timeout, &url, &self.headers()).await?;
            Ok(crate::types::positive_u32(v.get("max_input_tokens")))
        })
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

/// The conversation in Messages API form: plain turns as strings; an assistant turn with calls as `text` +
/// `tool_use` blocks; consecutive tool results merged into one `user` message of `tool_result` blocks, with a user
/// text that follows them appended after the results (the API wants them in one message, results first).
/// The pictures of a user message as `image` blocks, before its text as the docs advise:
/// <https://platform.claude.com/docs/en/build-with-claude/vision> —
/// `{"type":"image","source":{"type":"base64","media_type":"image/jpeg","data":"…"}}` (JPEG, PNG, GIF, WebP;
/// 10 MB per image, 8000×8000 px at most).
fn image_blocks(m: &Message) -> Vec<Value> {
    m.images.iter().map(|i| json!({ "type": "image", "source": { "type": "base64", "media_type": i.mime, "data": i.base64() } })).collect()
}

fn history(messages: &[Message]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    // Whether the last entry of `out` is a user message of tool results that can take more blocks.
    let mut open_results = false;
    for m in messages.iter().filter(|m| m.role != Role::System) {
        match m.role {
            Role::Tool => {
                let mut block = json!({ "type": "tool_result", "tool_use_id": m.tool_call_id.as_deref().unwrap_or_default() });
                if !m.content.is_empty() {
                    block["content"] = json!(m.content);
                }
                if open_results {
                    if let Some(Value::Array(blocks)) = out.last_mut().and_then(|v| v.get_mut("content")) {
                        blocks.push(block);
                    }
                } else {
                    out.push(json!({ "role": "user", "content": [block] }));
                    open_results = true;
                }
            }
            Role::User if open_results => {
                if let Some(Value::Array(blocks)) = out.last_mut().and_then(|v| v.get_mut("content")) {
                    blocks.extend(image_blocks(m));
                    blocks.push(json!({ "type": "text", "text": m.content }));
                }
                open_results = false;
            }
            Role::User if !m.images.is_empty() => {
                let mut blocks = image_blocks(m);
                blocks.push(json!({ "type": "text", "text": m.content }));
                out.push(json!({ "role": "user", "content": blocks }));
                open_results = false;
            }
            Role::Assistant if !m.tool_calls.is_empty() => {
                let mut blocks = Vec::new();
                if !m.content.trim().is_empty() {
                    blocks.push(json!({ "type": "text", "text": m.content }));
                }
                for c in &m.tool_calls {
                    blocks.push(json!({ "type": "tool_use", "id": c.id, "name": c.name, "input": sse::arguments_object(c) }));
                }
                out.push(json!({ "role": "assistant", "content": blocks }));
                open_results = false;
            }
            _ => {
                let role = if m.role == Role::Assistant { "assistant" } else { "user" };
                out.push(json!({ "role": role, "content": m.content }));
                open_results = false;
            }
        }
    }
    out
}

struct AnthropicParser {
    who: Who,
    input: Option<u32>,
    output: Option<u32>,
    stop_reason: Option<String>,
    /// `tool_use` blocks being streamed: (block index, id, name, input JSON so far).
    calls: Vec<(u64, String, String, String)>,
    citations: Vec<WebCitation>,
    /// `usage.server_tool_use.web_search_requests`.
    searches: Option<u32>,
    /// `server_tool_use` blocks of `web_search` (the count when usage does not say).
    search_blocks: u32,
}

impl AnthropicParser {
    fn cite(&mut self, c: &Value) {
        if c.get("type").and_then(|t| t.as_str()) == Some("web_search_result_location") {
            let s = |k: &str| c.get(k).and_then(|v| v.as_str()).unwrap_or_default();
            push_citation(&mut self.citations, s("url"), s("title"));
        }
    }
    fn usage(&mut self, u: &Value) {
        self.output = sse::as_u32(u.get("output_tokens")).or(self.output);
        self.input = sse::as_u32(u.get("input_tokens")).or(self.input);
        if let Some(n) = u.pointer("/server_tool_use/web_search_requests").and_then(|n| n.as_u64()) {
            self.searches = Some(n.min(u32::MAX as u64) as u32);
        }
    }
}

impl StreamParser for AnthropicParser {
    fn on_event(&mut self, ev: SseEvent, emit: &mut dyn FnMut(ChatEvent)) -> Result<Flow, LlmError> {
        let v: Value = serde_json::from_str(&ev.data).map_err(|e| self.who.garbled_by(&e))?;
        let ty = v.get("type").and_then(|t| t.as_str()).or(ev.event.as_deref()).unwrap_or("");
        match ty {
            "message_start" => {
                if let Some(u) = v.pointer("/message/usage").cloned() {
                    self.usage(&u);
                }
            }
            "content_block_start" => {
                let block = v.get("content_block").cloned().unwrap_or(Value::Null);
                let kind = block.get("type").and_then(|t| t.as_str());
                if kind == Some("server_tool_use") && block.get("name").and_then(|n| n.as_str()) == Some("web_search") {
                    self.search_blocks += 1;
                }
                for c in block.get("citations").and_then(|c| c.as_array()).into_iter().flatten() {
                    self.cite(c);
                }
                if kind == Some("tool_use") {
                    let index = v.get("index").and_then(|i| i.as_u64()).unwrap_or(self.calls.len() as u64);
                    let id = block.get("id").and_then(|i| i.as_str()).unwrap_or_default().to_string();
                    let name = block.get("name").and_then(|n| n.as_str()).unwrap_or_default().to_string();
                    // `input` starts as `{}` and fills through `input_json_delta`; a non-empty one is kept as is.
                    let input = block.get("input").filter(|i| i.as_object().is_some_and(|o| !o.is_empty())).map(|i| i.to_string());
                    self.calls.push((index, id, name, input.unwrap_or_default()));
                }
            }
            "content_block_delta" => {
                let delta = v.get("delta").cloned().unwrap_or(Value::Null);
                match delta.get("type").and_then(|t| t.as_str()) {
                    Some("input_json_delta") => {
                        let index = v.get("index").and_then(|i| i.as_u64());
                        let piece = delta.get("partial_json").and_then(|p| p.as_str()).unwrap_or_default();
                        let call = match index {
                            Some(ix) => self.calls.iter_mut().rev().find(|c| c.0 == ix),
                            None => self.calls.last_mut(),
                        };
                        if let Some(call) = call {
                            call.3.push_str(piece);
                        }
                    }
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
                    Some("citations_delta") => {
                        if let Some(c) = delta.get("citation") {
                            self.cite(c);
                        }
                    }
                    _ => {} // signature_delta, future ones
                }
            }
            "message_delta" => {
                if let Some(r) = v.pointer("/delta/stop_reason").and_then(|r| r.as_str()) {
                    self.stop_reason = Some(r.to_string());
                }
                if let Some(u) = v.get("usage").cloned() {
                    // Cumulative counts (streaming docs).
                    self.usage(&u);
                }
            }
            "message_stop" => return Ok(Flow::Stop),
            "error" => {
                let err = v.get("error").cloned().unwrap_or(Value::Null);
                return Err(self.who.stream_error(&err));
            }
            _ => {} // ping, content_block_stop, unknown new events
        }
        Ok(Flow::Continue)
    }

    fn finish(self: Box<Self>, eof_without_stop: bool) -> Result<Finished, LlmError> {
        if eof_without_stop {
            return Err(self.who.cut_by(&"the stream ended without the end event"));
        }
        let usage = (self.input.is_some() || self.output.is_some())
            .then(|| Usage { prompt_tokens: self.input.unwrap_or(0), completion_tokens: self.output.unwrap_or(0), ..Default::default() });
        let tool_calls = self
            .calls
            .into_iter()
            .filter(|c| !c.2.is_empty())
            .map(|(_, id, name, input)| sse::tool_call(if id.is_empty() { sse::generated_call_id() } else { id }, name, input))
            .collect();
        let searches = self.searches.or((self.search_blocks > 0).then_some(self.search_blocks));
        Ok(Finished {
            usage,
            // ponytail: `pause_turn` counted as a cut (the agent continues); resending the paused content as is needs the server blocks in the history.
            truncated: matches!(self.stop_reason.as_deref(), Some("max_tokens") | Some("pause_turn")),
            tool_calls,
            web_citations: self.citations,
            web_searches: searches,
            search_entry_point_html: None,
        })
    }
}
