//! Gemini through the Gemini API's `streamGenerateContent` with `alt=sse`.
//!
//! Official references read for this module (2026-12-14):
//! - Generating content: <https://ai.google.dev/api/generate-content> (now served at
//!   <https://aistudio.google.com/api-reference/generate-content>): `POST /v1beta/models/{model}:streamGenerateContent`;
//!   body `contents[]` of `Content` (`role` `user` or `model`, `parts[].text`), `systemInstruction` (a `Content`,
//!   text only), `generationConfig.maxOutputTokens` and `.temperature`. Each streamed `GenerateContentResponse` has
//!   `candidates[].content.parts[].text`, `parts[].thought` (true for thinking), `candidates[].finishReason`
//!   (`STOP`, `MAX_TOKENS` «the maximum number of tokens as specified in the request was reached», `SAFETY`…),
//!   `usageMetadata` (`promptTokenCount`, `candidatesTokenCount`, `thoughtsTokenCount`, `totalTokenCount`) and
//!   `promptFeedback.blockReason`.
//! - Models: <https://ai.google.dev/api/models> (now <https://aistudio.google.com/api-reference/models>):
//!   `GET /v1beta/models`; each `Model` has `name` (`models/{model}`) and `supportedGenerationMethods`
//!   (e.g. `generateContent`); pages through `pageSize` / `pageToken` / `nextPageToken`.
//! - Authentication with the `x-goog-api-key` header (as in the official REST examples). The key is never put in
//!   the URL (`?key=`): URLs end up in errors and logs.
//!
//! With `alt=sse` each event is one JSON response; the stream simply ends (no `[DONE]`), so a stream that ends
//! without any `finishReason` is reported as a cut.
//!
//! # Tools (function calling)
//!
//! References read (2026-12-14):
//! - Function calling with generateContent: <https://aistudio.google.com/docs/function-calling.md?generate-content=true>
//!   (formerly <https://ai.google.dev/gemini-api/docs/function-calling>): `tools: [{"functionDeclarations":
//!   [{name, description, parameters}]}]`; mode `AUTO` is the default with only function declarations (no
//!   `toolConfig` sent); the model answers `functionCall` parts `{name, args, id}`; results go back in a `user`
//!   content as `functionResponse` parts `{name, response, id}` (`response` a JSON object, the docs use
//!   `{"result": …}`), the model turn repeated as it came. Several calls in one turn are allowed.
//! - Part / FunctionCall / FunctionResponse schema: <https://aistudio.google.com/api-reference/generate-content.md>
//!   (`FunctionCall.id` and `FunctionResponse.id` optional; `parameters` is the OpenAPI subset, exclusive with
//!   `parametersJsonSchema`; `finishReason` `MALFORMED_FUNCTION_CALL`, `UNEXPECTED_TOOL_CALL`, `TOO_MANY_TOOL_CALLS`).
//! - Thought signatures: <https://aistudio.google.com/docs/thought-signatures.md?generate-content=true> — Gemini 3
//!   (and later) put a `thoughtSignature` on the first `functionCall` part of a step; it must go back «in the exact
//!   part where it was received» or the request fails with 400; with parallel calls only the first part has one.
//!   In a stream it may also arrive on a text part with no text (those are not needed for function calling and are
//!   not kept).
//!
//! [`ToolCall`] has no field for the signature, so it travels inside the call's id: `<id>` + [`SIG_SEP`] +
//! `<signature>`. When the model gave no id (Gemini 2.x and older), a generated one (prefix
//! `folio_call_`) is used and never sent to Gemini (calls and responses are then matched by order and name, as
//! those models do). Function calls arrive whole in one part (arguments are not streamed unless asked for).
//!
//! # Grounding with Google Search ([`ChatRequest::native_web_search`])
//!
//! References read (2026-12-16):
//! - <https://ai.google.dev/gemini-api/docs/google-search> (now <https://aistudio.google.com/docs/google-search.md?generate-content=true>):
//!   `tools: [{"google_search": {}}]`; the candidate carries `groundingMetadata` with `webSearchQueries[]`,
//!   `searchEntryPoint.renderedContent` (HTML + CSS of the Search Suggestions), `groundingChunks[].web.{uri,title}`
//!   and `groundingSupports[]`. `webSearchQueries` «isn't a billing count» but it is the count Google gives.
//! - Combining it with function calling: <https://aistudio.google.com/docs/tool-combination.md?generate-content=true>
//!   — Preview, Gemini 3 and later only, needs `toolConfig.includeServerSideToolInvocations` and the `VALIDATED`
//!   mode, and every returned part (`toolCall`, `toolResponse`, each with its `thoughtSignature`) must go back
//!   unchanged on every later turn or the model errors out. Folio's history can't carry those parts, so **when the
//!   request has function tools `google_search` is not sent** (logged at debug): the caller searches in a request
//!   of its own without tools (the terms allow reusing a grounded result in a function-call refinement).
//! - Terms: <https://ai.google.dev/gemini-api/terms> («Grounding with Google Search»): a grounded answer may only be
//!   shown with its Search Suggestions, unmodified, to the user who asked → [`ChatDone::search_entry_point_html`].

use serde_json::{Value, json};

use crate::anthropic::encode;
use crate::sse::{self, Finished, Flow, HttpPost, SseEvent, StreamParser, Who};
use crate::types::*;

#[derive(Debug, Clone)]
pub struct GeminiProvider {
    cfg: ProviderConfig,
}

impl GeminiProvider {
    /// An empty `base_url` means `https://generativelanguage.googleapis.com/v1beta`. A model given as
    /// `models/xyz` is accepted.
    pub fn new(mut cfg: ProviderConfig) -> Self {
        if cfg.base_url.trim().is_empty() {
            cfg.base_url = ProviderKind::Gemini.default_base_url().to_string();
        }
        cfg.base_url = sse::base(&cfg.base_url).to_string();
        if let Some(m) = cfg.model.strip_prefix("models/") {
            cfg.model = m.to_string();
        }
        Self { cfg }
    }

    fn who(&self) -> Who {
        Who { label: ProviderKind::Gemini.label(), model: self.cfg.model.clone(), tools: false }
    }

    fn headers(&self) -> Vec<(&'static str, String)> {
        match self.cfg.api_key.as_ref().filter(|k| !k.is_empty()) {
            Some(k) => vec![("x-goog-api-key", k.as_str().to_string())],
            None => Vec::new(),
        }
    }

    fn body(&self, req: &ChatRequest) -> Vec<u8> {
        let system: Vec<&str> = req.messages.iter().filter(|m| m.role == Role::System).map(|m| m.content.as_str()).collect();
        let contents = history(&req.messages);
        let mut body = json!({
            "contents": contents,
            "generationConfig": { "maxOutputTokens": req.max_tokens, "temperature": req.temperature },
        });
        if !req.tools.is_empty() {
            let decls: Vec<Value> = req
                .tools
                .iter()
                .map(|t| json!({ "name": t.name, "description": t.description, "parameters": t.parameters }))
                .collect();
            body["tools"] = json!([{ "functionDeclarations": decls }]);
            if req.native_web_search {
                folio_log::debug("gemini: google_search not sent, the request has function tools", &[("tools", req.tools.len().into())]);
            }
        } else if req.native_web_search {
            body["tools"] = json!([{ "google_search": {} }]);
        }
        if !system.is_empty() {
            body["systemInstruction"] = json!({ "parts": [{ "text": system.join("\n\n") }] });
        }
        serde_json::to_vec(&body).unwrap_or_default()
    }
}

impl ChatProvider for GeminiProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Gemini
    }

    fn egress(&self) -> Egress {
        Egress::Cloud { provider: ProviderKind::Gemini }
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
                url: format!("{}/models/{}:streamGenerateContent?alt=sse", self.cfg.base_url, encode(&self.cfg.model)),
                headers: self.headers(),
                body: self.body(req),
            };
            let who = Who { tools: !req.tools.is_empty(), ..self.who() };
            let parser = Box::new(GeminiParser { who: who.clone(), usage: None, finish: None, any_text: false, calls: Vec::new(), web: Grounding::default() });
            sse::run_stream_later(who, self.cfg.timeout, post, None, parser, cancel, on_event).await
        })
    }

    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        now(self.list_models_later())
    }

    fn list_models_later(&self) -> Later<'_, Vec<String>> {
        Box::pin(async move {
            let mut out = Vec::new();
            let mut token: Option<String> = None;
            for _ in 0..10 {
                let mut url = format!("{}/models?pageSize=1000", self.cfg.base_url);
                if let Some(t) = &token {
                    url.push_str("&pageToken=");
                    url.push_str(&encode(t));
                }
                let v = sse::get_json_later(&self.who(), self.cfg.timeout, &url, &self.headers()).await?;
                let models = v.get("models").and_then(|d| d.as_array()).cloned().unwrap_or_default();
                for m in &models {
                    let generates = m
                        .get("supportedGenerationMethods")
                        .and_then(|s| s.as_array())
                        .is_some_and(|s| s.iter().any(|x| x.as_str() == Some("generateContent")));
                    if let (true, Some(name)) = (generates, m.get("name").and_then(|n| n.as_str())) {
                        out.push(name.strip_prefix("models/").unwrap_or(name).to_string());
                    }
                }
                token = v.get("nextPageToken").and_then(|t| t.as_str()).filter(|t| !t.is_empty()).map(str::to_string);
                if token.is_none() {
                    break;
                }
            }
            Ok(out)
        })
    }

    /// `GET /v1beta/models/{model}` → `inputTokenLimit` (https://ai.google.dev/api/models).
    fn model_context_max(&self) -> Result<Option<u32>, LlmError> {
        now(self.model_context_max_later())
    }

    fn model_context_max_later(&self) -> Later<'_, Option<u32>> {
        Box::pin(async move {
            let model = self.cfg.model.trim();
            let model = model.strip_prefix("models/").unwrap_or(model);
            if model.is_empty() {
                return Ok(None);
            }
            let url = format!("{}/models/{}", self.cfg.base_url, encode(model));
            let v = sse::get_json_later(&self.who(), self.cfg.timeout, &url, &self.headers()).await?;
            Ok(crate::types::positive_u32(v.get("inputTokenLimit")))
        })
    }
}

/// Separates the call id from Gemini's thought signature inside [`ToolCall::id`] (base64 has no `#`).
pub const SIG_SEP: &str = "#sig=";

/// `(id to send to Gemini or None, signature)` of a call id built by the parser.
fn split_id(id: &str) -> (Option<&str>, Option<&str>) {
    let (base, sig) = match id.split_once(SIG_SEP) {
        Some((b, s)) => (b, Some(s).filter(|s| !s.is_empty())),
        None => (id, None),
    };
    let base = Some(base).filter(|b| !b.is_empty() && !b.starts_with(sse::GENERATED_ID_PREFIX));
    (base, sig)
}

/// `{"result": …}` for a tool result: the parsed JSON when the text is JSON, else the text.
fn response_object(content: &str) -> Value {
    let value = serde_json::from_str::<Value>(content.trim()).unwrap_or_else(|_| json!(content));
    json!({ "result": value })
}

/// The conversation as `contents`: a model turn with calls as text + `functionCall` parts (each with its id and
/// thought signature back where they came), consecutive tool results as one `user` content of `functionResponse`
/// parts, and a user text right after them added to that content.
/// The pictures of a user message as `inlineData` parts: <https://aistudio.google.com/api-reference/generate-content>
/// (`Part.inlineData` = `Blob {mimeType, data}`, base64); the whole request inline stays under 20 MB
/// (<https://aistudio.google.com/docs/image-understanding>), which the app's limits keep.
fn image_parts(m: &Message) -> Vec<Value> {
    m.images.iter().map(|i| json!({ "inlineData": { "mimeType": i.mime, "data": i.base64() } })).collect()
}

fn history(messages: &[Message]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut open_results = false;
    for m in messages.iter().filter(|m| m.role != Role::System) {
        match m.role {
            Role::Tool => {
                let id = m.tool_call_id.as_deref().unwrap_or_default();
                let name = sse::call_name(messages, id).unwrap_or_default();
                let mut fr = json!({ "name": name, "response": response_object(&m.content) });
                if let (Some(base), _) = split_id(id) {
                    fr["id"] = json!(base);
                }
                let part = json!({ "functionResponse": fr });
                if open_results {
                    if let Some(Value::Array(parts)) = out.last_mut().and_then(|v| v.get_mut("parts")) {
                        parts.push(part);
                    }
                } else {
                    out.push(json!({ "role": "user", "parts": [part] }));
                    open_results = true;
                }
            }
            Role::User if open_results => {
                if let Some(Value::Array(parts)) = out.last_mut().and_then(|v| v.get_mut("parts")) {
                    parts.extend(image_parts(m));
                    parts.push(json!({ "text": m.content }));
                }
                open_results = false;
            }
            Role::User if !m.images.is_empty() => {
                let mut parts = image_parts(m);
                parts.push(json!({ "text": m.content }));
                out.push(json!({ "role": "user", "parts": parts }));
                open_results = false;
            }
            Role::Assistant if !m.tool_calls.is_empty() => {
                let mut parts = Vec::new();
                if !m.content.trim().is_empty() {
                    parts.push(json!({ "text": m.content }));
                }
                for c in &m.tool_calls {
                    let (base, sig) = split_id(&c.id);
                    let mut fc = json!({ "name": c.name, "args": sse::arguments_object(c) });
                    if let Some(base) = base {
                        fc["id"] = json!(base);
                    }
                    let mut part = json!({ "functionCall": fc });
                    if let Some(sig) = sig {
                        part["thoughtSignature"] = json!(sig);
                    }
                    parts.push(part);
                }
                out.push(json!({ "role": "model", "parts": parts }));
                open_results = false;
            }
            _ => {
                let role = if m.role == Role::Assistant { "model" } else { "user" };
                out.push(json!({ "role": role, "parts": [{ "text": m.content }] }));
                open_results = false;
            }
        }
    }
    out
}

struct GeminiParser {
    who: Who,
    usage: Option<Usage>,
    finish: Option<String>,
    any_text: bool,
    calls: Vec<ToolCall>,
    web: Grounding,
}

/// What `groundingMetadata` said over the stream (it may come in several chunks; everything is merged).
#[derive(Default)]
struct Grounding {
    citations: Vec<WebCitation>,
    queries: Vec<String>,
    entry_point: Option<String>,
}

impl Grounding {
    fn add(&mut self, meta: &Value) {
        for chunk in meta.get("groundingChunks").and_then(|c| c.as_array()).into_iter().flatten() {
            if let Some(web) = chunk.get("web") {
                let s = |k: &str| web.get(k).and_then(|v| v.as_str()).unwrap_or_default();
                push_citation(&mut self.citations, s("uri"), s("title"));
            }
        }
        for q in meta.get("webSearchQueries").and_then(|q| q.as_array()).into_iter().flatten().filter_map(|q| q.as_str()) {
            if !q.trim().is_empty() && !self.queries.iter().any(|x| x == q) {
                self.queries.push(q.to_string());
            }
        }
        if let Some(html) = meta.pointer("/searchEntryPoint/renderedContent").and_then(|h| h.as_str()).filter(|h| !h.trim().is_empty()) {
            self.entry_point = Some(html.to_string());
        }
    }
}

impl StreamParser for GeminiParser {
    fn on_event(&mut self, ev: SseEvent, emit: &mut dyn FnMut(ChatEvent)) -> Result<Flow, LlmError> {
        let data = ev.data.trim();
        if data.is_empty() {
            return Ok(Flow::Continue);
        }
        let v: Value = serde_json::from_str(data).map_err(|e| self.who.garbled_by(&e))?;
        if let Some(err) = v.get("error") {
            return Err(self.who.stream_error(err));
        }
        if let Some(reason) = v.pointer("/promptFeedback/blockReason").and_then(|b| b.as_str()) {
            return Err(LlmError::new(ErrorKind::BadRequest, folio_i18n::tr!("net-llm-gemini-blocked")).with_detail(format!("promptFeedback.blockReason: {reason}")));
        }
        if let Some(u) = v.get("usageMetadata") {
            let thoughts = sse::as_u32(u.get("thoughtsTokenCount")).unwrap_or(0);
            self.usage = Some(Usage {
                prompt_tokens: sse::as_u32(u.get("promptTokenCount")).unwrap_or(0),
                completion_tokens: sse::as_u32(u.get("candidatesTokenCount")).unwrap_or(0).saturating_add(thoughts),
                cached_tokens: sse::as_u32(u.get("cachedContentTokenCount")).unwrap_or(0),
            });
        }
        if let Some(cand) = v.get("candidates").and_then(|c| c.as_array()).and_then(|c| c.first()) {
            if let Some(parts) = cand.pointer("/content/parts").and_then(|p| p.as_array()) {
                for part in parts {
                    if let Some(fc) = part.get("functionCall") {
                        let name = fc.get("name").and_then(|n| n.as_str()).unwrap_or_default().to_string();
                        if name.is_empty() {
                            continue;
                        }
                        let base = fc
                            .get("id")
                            .and_then(|i| i.as_str())
                            .filter(|i| !i.is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(sse::generated_call_id);
                        let id = match part.get("thoughtSignature").and_then(|s| s.as_str()).filter(|s| !s.is_empty()) {
                            Some(sig) => format!("{base}{SIG_SEP}{sig}"),
                            None => base,
                        };
                        let raw = fc.get("args").map(|a| a.to_string()).unwrap_or_default();
                        self.calls.push(sse::tool_call(id, name, raw));
                        continue;
                    }
                    let Some(text) = part.get("text").and_then(|t| t.as_str()).filter(|t| !t.is_empty()) else { continue };
                    if part.get("thought").and_then(|t| t.as_bool()) == Some(true) {
                        emit(ChatEvent::Reasoning(text.to_string()));
                    } else {
                        self.any_text = true;
                        emit(ChatEvent::Token(text.to_string()));
                    }
                }
            }
            if let Some(meta) = cand.get("groundingMetadata") {
                self.web.add(meta);
            }
            if let Some(f) = cand.get("finishReason").and_then(|f| f.as_str()) {
                self.finish = Some(f.to_string());
            }
        }
        Ok(Flow::Continue)
    }

    fn finish(self: Box<Self>, _eof_without_stop: bool) -> Result<Finished, LlmError> {
        let web = self.web;
        let searches = (!web.queries.is_empty()).then_some(web.queries.len() as u32);
        let done = |truncated: bool, calls: Vec<ToolCall>, usage: Option<Usage>| {
            Ok(Finished { usage, truncated, tool_calls: calls, web_citations: web.citations, web_searches: searches, search_entry_point_html: web.entry_point })
        };
        match self.finish.as_deref() {
            None => Err(self.who.cut_by(&"the stream ended without a finish reason")),
            Some("STOP") | Some("MAX_TOKENS") | Some("FINISH_REASON_UNSPECIFIED") => {
                done(self.finish.as_deref() == Some("MAX_TOKENS"), self.calls, self.usage)
            }
            Some("MALFORMED_FUNCTION_CALL") if self.calls.is_empty() => {
                Err(LlmError::new(ErrorKind::Server, folio_i18n::tr!("net-llm-gemini-malformed")).with_detail("finishReason MALFORMED_FUNCTION_CALL with no valid calls"))
            }
            // SAFETY, RECITATION, BLOCKLIST, PROHIBITED_CONTENT, SPII, OTHER…
            Some(_) if !self.any_text && self.calls.is_empty() => {
                Err(LlmError::new(ErrorKind::BadRequest, folio_i18n::tr!("net-llm-gemini-refused")).with_detail(format!("finishReason {} with no text or calls", self.finish.as_deref().unwrap_or("-"))))
            }
            Some(_) => done(false, self.calls, self.usage),
        }
    }
}
