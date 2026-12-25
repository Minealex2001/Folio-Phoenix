//! `OpenAiCompat`: OpenAI's Chat Completions with streaming, and every server that speaks it — Folio's own engine
//! (llama-server), LM Studio (`/v1`), OpenAI itself and Mistral AI (Ollama has its own client now, `ollama.rs`).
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
//! - Regional endpoints: <https://docs.mistral.ai/studio-api/regional-inference> — Folio uses
//!   `https://api.eu.mistral.ai/v1` by default (see [`Region`]); same API and key, function calling supported.
//! Differences handled: `stream_options` is not sent (not in the documented schema, so it could be rejected with
//! a 422 validation error); `model_length` also counts as truncated; array `content` is unpacked; `list_models`
//! keeps only models with `capabilities.completion_chat` (when the field is present). Egress is `Cloud{Mistral}`.
//!
//! Meta Model API (Muse models), official references read (2026-12-14):
//! - Overview: <https://dev.meta.ai/docs> (formerly developer.meta.com/ai) — base URL `https://api.meta.ai/v1`,
//!   «Bearer token (`MODEL_API_KEY`)»; Chat Completions is «the OpenAI-compatible messages-array endpoint»; model ids
//!   `muse-spark-1.3`, `muse-spark-1.2`, `muse-spark-1.1`, `muse-ember-1.1`, `muse-ember-1.0`, `muse-wonder-1.0`
//!   (preview), plus non-chat `muse-image-1.0`, `muse-voice-transcribe-1.0`, `sam-3.1`.
//! - Chat Completions: <https://dev.meta.ai/docs/protocols/chat-completions> and schemas
//!   <https://dev.meta.ai/docs/api-reference/chat-completions/schemas> — `POST /v1/chat/completions`;
//!   `max_completion_tokens` (`max_tokens` a deprecated alias); `temperature` 0–2; `stream_options.include_usage`
//!   gives `usage` on the final chunk; deltas carry `content`, `reasoning_content` and `tool_calls` (by `index`);
//!   `finish_reason` `stop`/`length`/`tool_calls`/`content_filter`; `stop`, `n>1`, `logit_bias`… answer HTTP 400;
//!   «Unpaired `tool_calls` replay is a common cause of HTTP 400».
//! - Tool calling: <https://dev.meta.ai/docs/tool-calling> — OpenAI's nested `tools`; only `tool_choice: "auto"`
//!   (the default; others are HTTP 400, so it is never sent); `parallel_tool_calls` default true; every `tool`
//!   message carries its `tool_call_id` after the full assistant message with its `tool_calls`.
//! - Errors: <https://dev.meta.ai/docs/error-handling> — `{"error":{message,type,param,code}}`; 401
//!   `authentication_error`, 402 `billing_error`, 404 `model_not_found`, 429 `rate_limit_error`, 503/504
//!   `server_error`; context overflow is a 400 whose message says the context length is «only» N tokens.
//! - Models: <https://dev.meta.ai/docs/api-reference/models/list-models> — `GET /v1/models` → `{object:"list",
//!   data:[{id, object, created, owned_by}]}` (no capability field: image, voice and SAM models are dropped by id).
//! - Where it can be used: <https://dev.meta.ai/help/accounts-and-login/supported-countries> («available in most
//!   countries and territories where Meta AI is available and billing is supported») and
//!   <https://dev.meta.ai/legal/geographic-use-policy> (no list of enabled countries; a list of restricted ones).
//! Egress is `Cloud{Meta}`. 402 (no billing set up) is reported as a rejected request.
//!
//! DeepSeek, official references read (2026-12-14):
//! - Overview: <https://api-docs.deepseek.com/> — OpenAI format at `https://api.deepseek.com` (`/chat/completions`
//!   directly under it), Bearer key; model ids `deepseek-flash` (DeepSeek-V4.1-Flash) and `deepseek-v4-pro`.
//! - Chat completion: <https://api-docs.deepseek.com/api/create-chat-completion> — `thinking: {type:
//!   enabled|disabled}` (enabled when omitted), `max_tokens`, `tools` (functions), `stream_options.include_usage`
//!   (usage on the last content chunk), `delta.reasoning_content` in thinking mode; `finish_reason` also
//!   `insufficient_system_resource` («interrupted because the inference system lacked resources») and `aborted`.
//! - Thinking mode: <https://api-docs.deepseek.com/guides/thinking_mode> — with `tools`, «the `reasoning_content`
//!   of all previous turns» must be sent back in every later request or the API answers 400. Folio does not keep
//!   reasoning in the history, so it sends `thinking: {type: "disabled"}`: plain answers, no 400, and cheaper.
//! - Models: <https://api-docs.deepseek.com/api/list-models> (`GET /models` → `{object:"list", data:[{id…}]}`).
//! - Errors: <https://api-docs.deepseek.com/quick_start/error_codes> — 401 wrong key, 402 «Insufficient
//!   Balance», 422 invalid parameters, 429 rate limit, 500, 503 overloaded.
//! Egress is `Cloud{DeepSeek}`.
//!
//! # Tools (function calling)
//!
//! References read (2026-12-14):
//! - OpenAI Chat Completions: <https://developers.openai.com/api/reference/resources/chat> — request `tools`:
//!   `[{"type":"function","function":{name, description, parameters}}]`; `tool_choice` is `auto` by default when
//!   tools are present (not sent); `parallel_tool_calls` defaults to true. History: the assistant message carries
//!   `tool_calls: [{id, type:"function", function:{name, arguments}}]` (`arguments` a JSON *string*, «may be
//!   invalid»; content may be empty), then one `{"role":"tool", content, tool_call_id}` per call. Streaming: each
//!   chunk's `delta.tool_calls[]` has `index`, optional `id`, `type`, `function.name`, `function.arguments` (a
//!   fragment); `finish_reason` is `tool_calls`. Pieces are joined by `index`.
//! - Mistral function calling: <https://docs.mistral.ai/capabilities/function_calling> and the endpoint schema
//!   <https://docs.mistral.ai/api/endpoint/chat>: same `tools`; `tool_choice` `auto` (default) / `any` / `none` /
//!   `required`; `parallel_tool_calls` default true; the tool message also carries `name`; `function.arguments` is
//!   a string *or an object*; `tool_call_id` mandatory
//!   (<https://docs.mistral.ai/resources/release-notes/2024-05-23-mandatory-tool-call-id-in-function-calling>). The
//!   API rejects ids that are not 9 characters `a-zA-Z0-9` («Tool call id was … but must be a-z, A-Z, 0-9, with a
//!   length of 9», not in the docs; seen by SDK authors, e.g. LangChain's `TOOL_CALL_ID_PATTERN`): ids from
//!   another provider in the history are mapped to 9 base62 characters of their SHA-256, the same on both sides.
//! - Ollama: <https://docs.ollama.com/capabilities/tool-calling> and <https://docs.ollama.com/api/openai-compatibility>
//!   (`/v1/chat/completions` supports `tools`, not `tool_choice`). A model without tools answers HTTP 400
//!   «<model> does not support tools» → [`ErrorKind::ToolsUnsupported`].
//! - LM Studio: <https://lmstudio.ai/docs/developer/openai-compat/tools> — same `tools`; streamed `delta.tool_calls`
//!   whose first chunk has index, id and name and later chunks argument pieces; models without native support
//!   get a default prompt format (no error).
//! - llama.cpp server (Folio's engine): <https://github.com/ggml-org/llama.cpp/blob/master/docs/function-calling.md>
//!   — needs `--jinja` (the engine runs with it; without it the server answers «tools param requires --jinja
//!   flag»); parallel calls are *off by default* and need `"parallel_tool_calls": true`, so the engine gets it.
//!
//! Tolerated: several calls in one delta, a call whose `index` is missing or repeated with a new `id` (a new call),
//! `arguments` sent whole as an object, a missing `id` (one is generated).

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::sse::{self, Finished, Flow, HttpPost, SseEvent, StreamParser, Who};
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
        Who { label: self.cfg.kind.label(), model: self.cfg.model.clone(), tools: false }
    }

    fn auth_headers(&self) -> Vec<(&'static str, String)> {
        match &self.cfg.api_key {
            Some(k) if !k.is_empty() => vec![("authorization", format!("Bearer {}", k.as_str()))],
            _ => Vec::new(),
        }
    }

    /// A call id as this server accepts it (Mistral: 9 alphanumerics; everyone else unchanged).
    fn wire_id(&self, id: &str) -> String {
        if self.cfg.kind == ProviderKind::Mistral { mistral_id(id) } else { id.to_string() }
    }

    /// A user message with pictures as content parts, pictures first:
    /// - OpenAI (<https://developers.openai.com/api/docs/guides/images-vision>), Meta
    ///   (<https://dev.meta.ai/docs/media-understanding>), LM Studio and llama-server
    ///   (<https://github.com/ggml-org/llama.cpp/blob/master/docs/multimodal.md>, OpenAI-compatible):
    ///   `{"type":"image_url","image_url":{"url":"data:image/jpeg;base64,…"}}`.
    /// - Mistral (<https://docs.mistral.ai/capabilities/vision/>) and Ollama
    ///   (<https://docs.ollama.com/api/openai-compatibility>): `image_url` is the data URL itself, a string.
    fn user_parts(&self, m: &Message) -> Vec<Value> {
        let plain = matches!(self.cfg.kind, ProviderKind::Mistral | ProviderKind::Ollama);
        let mut parts: Vec<Value> = m
            .images
            .iter()
            .map(|i| if plain { json!({ "type": "image_url", "image_url": i.data_url() }) } else { json!({ "type": "image_url", "image_url": { "url": i.data_url() } }) })
            .collect();
        parts.push(json!({ "type": "text", "text": m.content }));
        parts
    }

    fn body(&self, req: &ChatRequest, with_temperature: bool) -> Vec<u8> {
        let messages: Vec<Value> = req
            .messages
            .iter()
            .map(|m| match m.role {
                Role::System => json!({ "role": "system", "content": m.content }),
                Role::User if !m.images.is_empty() => json!({ "role": "user", "content": self.user_parts(m) }),
                Role::User => json!({ "role": "user", "content": m.content }),
                Role::Assistant if m.tool_calls.is_empty() => json!({ "role": "assistant", "content": m.content }),
                Role::Assistant => {
                    let calls: Vec<Value> = m
                        .tool_calls
                        .iter()
                        .map(|c| {
                            json!({
                                "id": self.wire_id(&c.id),
                                "type": "function",
                                "function": { "name": c.name, "arguments": sse::arguments_text(c) },
                            })
                        })
                        .collect();
                    json!({ "role": "assistant", "content": m.content, "tool_calls": calls })
                }
                Role::Tool => {
                    let id = m.tool_call_id.as_deref().unwrap_or_default();
                    let mut v = json!({ "role": "tool", "content": m.content, "tool_call_id": self.wire_id(id) });
                    if self.cfg.kind == ProviderKind::Mistral {
                        if let Some(name) = sse::call_name(&req.messages, id) {
                            v["name"] = json!(name);
                        }
                    }
                    v
                }
            })
            .collect();
        let mut body = json!({
            "model": self.cfg.model,
            "messages": messages,
            "stream": true,
        });
        if !req.tools.is_empty() {
            let tools: Vec<Value> = req
                .tools
                .iter()
                .map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.parameters } }))
                .collect();
            body["tools"] = json!(tools);
            // llama-server keeps parallel calls off unless asked; the others default to on (not sent: some OpenAI
            // reasoning models reject the parameter).
            if self.cfg.kind == ProviderKind::Embedded {
                body["parallel_tool_calls"] = json!(true);
            }
        }
        if self.cfg.kind == ProviderKind::DeepSeek {
            // See the module docs: reasoning would have to be replayed in every later request with tools.
            body["thinking"] = json!({ "type": "disabled" });
        }
        if self.cfg.kind != ProviderKind::Mistral {
            body["stream_options"] = json!({ "include_usage": true });
        }
        if let Some(k) = req.cache_key.as_ref().filter(|_| matches!(self.cfg.kind, ProviderKind::Mistral | ProviderKind::OpenAi)) {
            body["prompt_cache_key"] = json!(k);
        }
        let tokens_field =
            if matches!(self.cfg.kind, ProviderKind::OpenAi | ProviderKind::Meta) { "max_completion_tokens" } else { "max_tokens" };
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
            ProviderKind::Meta => Egress::Cloud { provider: ProviderKind::Meta },
            ProviderKind::DeepSeek => Egress::Cloud { provider: ProviderKind::DeepSeek },
            _ => Egress::of_url(&self.cfg.base_url),
        }
    }

    fn model(&self) -> &str {
        &self.cfg.model
    }

    fn chat(&self, req: &ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError> {
        now(self.chat_later(req, cancel, on_event))
    }

    fn chat_later<'a>(&'a self, req: &'a ChatRequest, cancel: &'a CancelToken, on_event: &'a mut dyn FnMut(ChatEvent)) -> Later<'a, ChatDone> {
        Box::pin(async move {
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
            let who = Who { tools: !req.tools.is_empty(), ..self.who() };
            let parser = Box::new(OpenAiParser { who: who.clone(), usage: None, finish: None, calls: Vec::new() });
            sse::run_stream_later(who, self.cfg.timeout, post, retry, parser, cancel, on_event).await
        })
    }

    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        now(self.list_models_later())
    }

    fn list_models_later(&self) -> Later<'_, Vec<String>> {
        Box::pin(async move {
            let v = sse::get_json_later(&self.who(), self.cfg.timeout, &format!("{}/models", self.cfg.base_url), &self.auth_headers()).await?;
            let data = v.get("data").and_then(|d| d.as_array()).ok_or_else(|| self.who().garbled())?;
            Ok(data
                .iter()
                // Mistral lists embedding/OCR models too: keep the chat ones (field absent elsewhere → keep).
                .filter(|m| m.pointer("/capabilities/completion_chat").and_then(|c| c.as_bool()) != Some(false))
                .filter_map(|m| m.get("id").and_then(|i| i.as_str()).map(str::to_string))
                // Meta lists image, voice and segmentation models in the same list, without a capability field.
                .filter(|id| self.cfg.kind != ProviderKind::Meta || !["image", "voice", "transcribe", "sam-"].iter().any(|x| id.contains(x)))
                .collect())
        })
    }

    /// What the model takes:
    /// - Mistral: `GET /v1/models/{id}` → `max_context_length` (https://docs.mistral.ai/api/endpoint/models).
    /// - DeepSeek: `GET /models` → the model's `context_window` (https://api-docs.deepseek.com/api/list-models).
    /// - OpenAI and Meta: their model objects carry no such field; their official model pages do
    ///   ([`crate::model_docs`]).
    /// LM Studio and the engine go their own way.
    fn model_context_max(&self) -> Result<Option<u32>, LlmError> {
        now(self.model_context_max_later())
    }

    fn model_context_max_later(&self) -> Later<'_, Option<u32>> {
        Box::pin(async move {
            let model = self.cfg.model.trim();
            if model.is_empty() {
                return Ok(None);
            }
            match self.cfg.kind {
                ProviderKind::Mistral => {
                    let url = format!("{}/models/{}", self.cfg.base_url, crate::anthropic::encode(model));
                    let v = sse::get_json_later(&self.who(), self.cfg.timeout, &url, &self.auth_headers()).await?;
                    Ok(crate::types::positive_u32(v.get("max_context_length")))
                }
                ProviderKind::DeepSeek => {
                    let v = sse::get_json_later(&self.who(), self.cfg.timeout, &format!("{}/models", self.cfg.base_url), &self.auth_headers()).await?;
                    let data = v.get("data").and_then(|d| d.as_array()).ok_or_else(|| self.who().garbled())?;
                    Ok(data.iter().find(|m| m.get("id").and_then(|i| i.as_str()) == Some(model)).and_then(|m| crate::types::positive_u32(m.get("context_window"))))
                }
                ProviderKind::OpenAi => crate::model_docs::openai_context(&self.cfg),
                ProviderKind::Meta => crate::model_docs::meta_context(&self.cfg),
                _ => Ok(None),
            }
        })
    }
}

struct OpenAiParser {
    who: Who,
    usage: Option<Usage>,
    finish: Option<String>,
    /// Calls being streamed, in the order they started.
    calls: Vec<PartialCall>,
}

#[derive(Default)]
struct PartialCall {
    index: Option<u64>,
    id: String,
    name: String,
    arguments: String,
}

impl OpenAiParser {
    /// Folds one `delta.tool_calls[]` item into the calls: same `index` (and no different `id`) continues the
    /// latest call with that index; otherwise a new call starts.
    fn tool_delta(&mut self, item: &Value) {
        let index = item.get("index").and_then(|i| i.as_u64());
        let id = item.get("id").and_then(|i| i.as_str()).filter(|i| !i.is_empty());
        let existing = match index {
            Some(ix) => self.calls.iter().rposition(|c| c.index == Some(ix)),
            // No index at all: a piece of the latest call (unless its id says otherwise).
            None => self.calls.len().checked_sub(1),
        };
        let pos = match existing {
            Some(p) if id.is_none_or(|id| self.calls[p].id.is_empty() || self.calls[p].id == id) => p,
            _ => {
                self.calls.push(PartialCall { index, ..Default::default() });
                self.calls.len() - 1
            }
        };
        let call = &mut self.calls[pos];
        if let Some(id) = id {
            call.id = id.to_string();
        }
        let Some(f) = item.get("function") else { return };
        if let Some(name) = f.get("name").and_then(|n| n.as_str()).filter(|n| !n.is_empty()) {
            // The name normally comes whole in the first piece; a server that repeats it is not doubled.
            if call.name.is_empty() {
                call.name = name.to_string();
            } else if call.name != name {
                call.name.push_str(name);
            }
        }
        match f.get("arguments") {
            Some(Value::String(a)) => call.arguments.push_str(a),
            // Mistral may send the arguments whole, as an object.
            Some(v @ Value::Object(_)) if call.arguments.is_empty() => call.arguments = v.to_string(),
            _ => {}
        }
    }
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
        let v: Value = serde_json::from_str(data).map_err(|e| self.who.garbled_by(&e))?;
        if let Some(err) = v.get("error") {
            let err = if err.is_string() { json!({ "message": err }) } else { err.clone() };
            return Err(self.who.stream_error(&err));
        }
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            self.usage = Some(Usage {
                prompt_tokens: sse::as_u32(u.get("prompt_tokens")).unwrap_or(0),
                completion_tokens: sse::as_u32(u.get("completion_tokens")).unwrap_or(0),
                // DeepSeek has a field of its own for it.
                cached_tokens: sse::as_u32(u.pointer("/prompt_tokens_details/cached_tokens").or_else(|| u.get("prompt_cache_hit_tokens"))).unwrap_or(0),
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
                if let Some(items) = delta.get("tool_calls").and_then(|t| t.as_array()) {
                    for item in items {
                        self.tool_delta(item);
                    }
                }
            }
            if let Some(f) = choice.get("finish_reason").and_then(|f| f.as_str()) {
                self.finish = Some(f.to_string());
            }
        }
        Ok(Flow::Continue)
    }

    fn finish(self: Box<Self>, eof_without_stop: bool) -> Result<Finished, LlmError> {
        if eof_without_stop && self.finish.is_none() {
            return Err(self.who.cut_by(&"the stream ended without the end event"));
        }
        // DeepSeek: «interrupted because the inference system lacked resources».
        if self.finish.as_deref() == Some("insufficient_system_resource") {
            return Err(LlmError::new(ErrorKind::Server, folio_i18n::tr!("net-llm-provider-out-of-resources", label = self.who.label)).with_detail("finish_reason insufficient_system_resource (DeepSeek)"));
        }
        let tool_calls = self
            .calls
            .into_iter()
            .filter(|c| !c.name.is_empty())
            .map(|c| {
                let id = if c.id.is_empty() { sse::generated_call_id() } else { c.id };
                sse::tool_call(id, c.name, c.arguments)
            })
            .collect();
        Ok(Finished {
            usage: self.usage,
            truncated: matches!(self.finish.as_deref(), Some("length") | Some("model_length")),
            tool_calls,
            ..Default::default()
        })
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

/// Mistral accepts only call ids of exactly 9 characters `a-zA-Z0-9`. Such ids (its own) pass unchanged; any other
/// becomes the first 9 base62 digits of its SHA-256, so the assistant call and its tool message still match.
fn mistral_id(id: &str) -> String {
    if id.len() == 9 && id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return id.to_string();
    }
    const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    Sha256::digest(id.as_bytes()).iter().take(9).map(|b| DIGITS[(*b as usize) % 62] as char).collect()
}

#[cfg(test)]
mod tests {
    use super::mistral_id;

    #[test]
    fn mistral_ids() {
        assert_eq!(mistral_id("D681PevKs"), "D681PevKs");
        let a = mistral_id("toolu_01A09q90qw90lq917835lq9");
        assert_eq!(a.len(), 9);
        assert!(a.bytes().all(|b| b.is_ascii_alphanumeric()));
        assert_eq!(a, mistral_id("toolu_01A09q90qw90lq917835lq9"));
        assert_ne!(a, mistral_id("call_2"));
    }
}
