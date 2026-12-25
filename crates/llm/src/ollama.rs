//! `OllamaNative`: Ollama through its own API (`POST /api/chat`, NDJSON stream) instead of the OpenAI-compatible
//! `/v1/chat/completions`, because only the native one lets a request choose the context size.
//!
//! Official references read (2026-12-14):
//! - OpenAI compatibility: <https://docs.ollama.com/api/openai-compatibility> — «The OpenAI API does not have a way
//!   of setting the context size for a model»; that is why Ollama no longer goes through [`crate::OpenAiCompat`].
//! - Chat: <https://docs.ollama.com/api/chat> — `POST /api/chat` with `model`, `messages` (`role`, `content`,
//!   `images`: base64 strings, `tool_calls`), `tools` (`{"type":"function","function":{name,description,parameters}}`),
//!   `think`, `stream` (default true) and `options` (`temperature`, `num_ctx`, `num_predict`…). The stream is
//!   `application/x-ndjson`, one JSON object per line: `message.content`, `message.thinking`, `message.tool_calls`,
//!   and a final `done: true` line with `done_reason` (`stop`, `length`…), `prompt_eval_count` and `eval_count`.
//! - Tool calling: <https://docs.ollama.com/capabilities/tool-calling> — the assistant message carries
//!   `tool_calls: [{"function":{"name","arguments": <JSON object>}}]` (no ids, `arguments` an object, not a string);
//!   each result goes back as `{"role":"tool","tool_name": <function name>,"content"}`. A model without tools answers
//!   HTTP 400 «<model> does not support tools» → [`ErrorKind::ToolsUnsupported`].
//! - Thinking: <https://docs.ollama.com/capabilities/thinking> — `think` omitted (or null) uses the model's default;
//!   reasoning arrives in `message.thinking`, before the answer in `message.content`. Like the `/v1` path did, Folio
//!   does not send `think`: the model decides, and the thinking becomes [`ChatEvent::Reasoning`].
//! - Show: <https://docs.ollama.com/api/show> — `POST /api/show {"model"}` → `model_info` with
//!   `general.architecture` and `<arch>.context_length` (used by [`model_context_max`]).
//!
//! Differences with the old `/v1` path: Ollama gives tool calls no id, so Folio makes `call_<n>` ids (unique in the
//! process) and finds the function name of a result by the id in the previous assistant turns; images go in
//! `images` (bare base64, no `data:` prefix); `num_ctx` is set only when the request has `context_tokens`; the model
//! list comes from `GET /api/tags`. A prompt longer than `num_ctx` is silently truncated by Ollama (no error), so
//! `ContextTooLong` only appears if a server error says so. The base URL kept by the app is the `/v1` one; the
//! native API hangs from the same host without `/v1`.

use std::io::{self, BufRead};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use web_time::Instant;

use serde_json::{Value, json};

use crate::sse::{self, Finished, HttpPost, Who};
use crate::types::*;

/// Ollama's native chat client. `Debug` shows the config without a key (there is none).
#[derive(Debug, Clone)]
pub struct OllamaNative {
    cfg: ProviderConfig,
}

/// The native API root of a stored base URL: no trailing slash and no `/v1`.
fn native_base(url: &str) -> String {
    let u = sse::base(url);
    let u = u.strip_suffix("/v1").unwrap_or(u);
    sse::base(u).to_string()
}

impl OllamaNative {
    /// An empty `base_url` falls back to the kind's default (`http://127.0.0.1:11434/v1`).
    pub fn new(mut cfg: ProviderConfig) -> Self {
        if cfg.base_url.trim().is_empty() {
            cfg.base_url = ProviderKind::Ollama.default_base_url().to_string();
        }
        cfg.base_url = native_base(&cfg.base_url);
        Self { cfg }
    }

    fn who(&self) -> Who {
        Who { label: ProviderKind::Ollama.label(), model: self.cfg.model.clone(), tools: false }
    }

    fn body(&self, req: &ChatRequest) -> Vec<u8> {
        let messages: Vec<Value> = req
            .messages
            .iter()
            .enumerate()
            .map(|(i, m)| match m.role {
                Role::System => json!({ "role": "system", "content": m.content }),
                Role::User if !m.images.is_empty() => {
                    let images: Vec<String> = m.images.iter().map(|i| i.base64()).collect();
                    json!({ "role": "user", "content": m.content, "images": images })
                }
                Role::User => json!({ "role": "user", "content": m.content }),
                Role::Assistant if m.tool_calls.is_empty() => json!({ "role": "assistant", "content": m.content }),
                Role::Assistant => {
                    let calls: Vec<Value> = m
                        .tool_calls
                        .iter()
                        .map(|c| json!({ "function": { "name": c.name, "arguments": sse::arguments_object(c) } }))
                        .collect();
                    json!({ "role": "assistant", "content": m.content, "tool_calls": calls })
                }
                Role::Tool => {
                    let mut v = json!({ "role": "tool", "content": m.content });
                    // The nearest earlier call with that id (ids are unique per process, but a restored chat may repeat).
                    let id = m.tool_call_id.as_deref().unwrap_or_default();
                    let name = req.messages[..i].iter().rev().flat_map(|a| a.tool_calls.iter()).find(|c| c.id == id).map(|c| c.name.clone());
                    if let Some(name) = name {
                        v["tool_name"] = json!(name);
                    }
                    v
                }
            })
            .collect();
        let mut options = json!({ "temperature": req.temperature, "num_predict": req.max_tokens });
        if let Some(ctx) = req.context_tokens {
            options["num_ctx"] = json!(ctx);
        }
        let mut body = json!({ "model": self.cfg.model, "messages": messages, "stream": true, "options": options });
        if !req.tools.is_empty() {
            let tools: Vec<Value> = req
                .tools
                .iter()
                .map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.parameters } }))
                .collect();
            body["tools"] = json!(tools);
        }
        serde_json::to_vec(&body).unwrap_or_default()
    }
}

enum Msg {
    Event(ChatEvent),
    Done(Result<Finished, LlmError>),
}

/// Folds NDJSON lines into events, tool calls, usage and the end reason.
struct NdjsonParser {
    who: Who,
    calls: Vec<ToolCall>,
    usage: Option<Usage>,
    truncated: bool,
    done: bool,
}

static NEXT_CALL: AtomicU64 = AtomicU64::new(1);

impl NdjsonParser {
    fn line(&mut self, line: &str, emit: &mut dyn FnMut(ChatEvent)) -> Result<(), LlmError> {
        let line = line.trim();
        if line.is_empty() {
            return Ok(());
        }
        let v: Value = serde_json::from_str(line).map_err(|e| self.who.garbled_by(&e))?;
        if let Some(err) = v.get("error") {
            let err = if err.is_string() { json!({ "message": err }) } else { err.clone() };
            // No status in a stream line: judge it by its text (context, tools, model...); anything else is the server's.
            let e = self.who.http_error(400, &err.to_string());
            return Err(if e.kind == ErrorKind::BadRequest { self.who.http_error(500, &err.to_string()) } else { e });
        }
        if let Some(m) = v.get("message") {
            if let Some(t) = m.get("thinking").and_then(|t| t.as_str()).filter(|t| !t.is_empty()) {
                emit(ChatEvent::Reasoning(t.to_string()));
            }
            if let Some(t) = m.get("content").and_then(|t| t.as_str()).filter(|t| !t.is_empty()) {
                emit(ChatEvent::Token(t.to_string()));
            }
            if let Some(items) = m.get("tool_calls").and_then(|t| t.as_array()) {
                for item in items {
                    let Some(f) = item.get("function") else { continue };
                    let Some(name) = f.get("name").and_then(|n| n.as_str()).filter(|n| !n.is_empty()) else { continue };
                    let args = match f.get("arguments") {
                        Some(Value::String(s)) => s.clone(),
                        Some(Value::Null) | None => "{}".to_string(),
                        Some(other) => other.to_string(),
                    };
                    let id = format!("call_{}", NEXT_CALL.fetch_add(1, Ordering::Relaxed));
                    self.calls.push(sse::tool_call(id, name.to_string(), args));
                }
            }
        }
        if v.get("done").and_then(|d| d.as_bool()) == Some(true) {
            self.done = true;
            self.truncated = v.get("done_reason").and_then(|r| r.as_str()) == Some("length");
            if v.get("prompt_eval_count").is_some() || v.get("eval_count").is_some() {
                self.usage = Some(Usage {
                    prompt_tokens: sse::as_u32(v.get("prompt_eval_count")).unwrap_or(0),
                    completion_tokens: sse::as_u32(v.get("eval_count")).unwrap_or(0),
                    ..Default::default()
                });
            }
        }
        Ok(())
    }
}

fn stream_on_helper(
    agent: &ureq::Agent,
    who: &Who,
    post: HttpPost,
    cancel: &CancelToken,
    emit: &mut dyn FnMut(ChatEvent),
) -> Result<Finished, LlmError> {
    let resp = agent
        .post(&post.url)
        .header("content-type", "application/json")
        .header("accept", "application/x-ndjson")
        .send(&post.body[..])
        .map_err(|e| who.transport(&e))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(who.http_error(status, &sse::read_error_body(resp)));
    }
    let mut reader = io::BufReader::with_capacity(16 * 1024, resp.into_body().into_reader());
    let mut parser = NdjsonParser { who: who.clone(), calls: Vec::new(), usage: None, truncated: false, done: false };
    let mut buf = Vec::new();
    while !parser.done {
        if cancel.is_cancelled() {
            return Err(LlmError::cancelled());
        }
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) => return Err(who.cut_by(&"the server closed the stream without an end marker")),
            Ok(_) => parser.line(&String::from_utf8_lossy(&buf), emit)?,
            Err(e) => {
                if cancel.is_cancelled() {
                    return Err(LlmError::cancelled());
                }
                let timeout = e.kind() == io::ErrorKind::TimedOut
                    || e.get_ref().and_then(|i| i.downcast_ref::<ureq::Error>()).is_some_and(|u| matches!(u, ureq::Error::Timeout(_)));
                return Err(if timeout { who.timed_out_by(&e) } else { who.cut_by(&e) });
            }
        }
    }
    Ok(Finished { usage: parser.usage, truncated: parser.truncated, tool_calls: parser.calls, ..Default::default() })
}

impl ChatProvider for OllamaNative {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Ollama
    }

    fn egress(&self) -> Egress {
        Egress::of_url(&self.cfg.base_url)
    }

    fn model(&self) -> &str {
        &self.cfg.model
    }

    /// Same shape as the other providers: the request runs on a helper thread that owns a private agent; the
    /// calling thread relays events and, on cancel, shuts the socket down (what makes Ollama stop generating).
    fn chat(&self, req: &ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError> {
        if cancel.is_cancelled() {
            return Err(LlmError::cancelled());
        }
        let post = HttpPost { url: format!("{}/api/chat", self.cfg.base_url), headers: Vec::new(), body: self.body(req) };
        let who = Who { tools: !req.tools.is_empty(), ..self.who() };
        let started = Instant::now();
        let agent = sse::agent(self.cfg.timeout, &post.url);
        let (tx, rx) = mpsc::channel::<Msg>();
        let (helper_agent, helper_cancel) = (agent.clone(), cancel.clone());
        let spawned = std::thread::Builder::new().name("folio-llm-ollama".into()).spawn(move || {
            let tx_events = tx.clone();
            let result = stream_on_helper(&helper_agent, &who, post, &helper_cancel, &mut |ev| {
                let _ = tx_events.send(Msg::Event(ev));
            });
            let _ = tx.send(Msg::Done(result));
        });
        if spawned.is_err() {
            return Err(LlmError::new(ErrorKind::Server, folio_i18n::tr!("net-llm-provider-request-failed")).with_detail("could not create the request thread"));
        }
        let mut ttft_ms = None;
        loop {
            if cancel.is_cancelled() {
                agent.shutdown();
                return Err(LlmError::cancelled());
            }
            match rx.recv_timeout(sse::POLL) {
                Ok(Msg::Event(ev)) => {
                    if ttft_ms.is_none() && matches!(ev, ChatEvent::Token(_)) {
                        ttft_ms = Some(started.elapsed().as_millis() as u64);
                    }
                    on_event(ev);
                }
                Ok(Msg::Done(result)) => {
                    agent.shutdown();
                    if cancel.is_cancelled() {
                        return Err(LlmError::cancelled());
                    }
                    let f = result?;
                    return Ok(f.into_done(ttft_ms));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    agent.shutdown();
                    return Err(LlmError::new(ErrorKind::Server, folio_i18n::tr!("net-llm-provider-request-ended")).with_detail("the request thread ended without a result (panic?)"));
                }
            }
        }
    }

    /// `GET /api/tags` → `models[].name` (Ollama's own list; `/v1/models` gives the same names).
    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        let v = sse::get_json(&self.who(), self.cfg.timeout, &format!("{}/api/tags", self.cfg.base_url), &[])?;
        let models = v.get("models").and_then(|d| d.as_array()).ok_or_else(|| self.who().garbled())?;
        Ok(models.iter().filter_map(|m| m.get("name").and_then(|n| n.as_str()).map(str::to_string)).collect())
    }
}

/// The largest context (tokens) `cfg.model` supports: `POST /api/show` → `model_info["<arch>.context_length"]`.
/// `Ok(None)` when the answer has no such number.
pub fn model_context_max(cfg: &ProviderConfig) -> Result<Option<u32>, LlmError> {
    let who = Who { label: ProviderKind::Ollama.label(), model: cfg.model.clone(), tools: false };
    let url = format!("{}/api/show", native_base(if cfg.base_url.trim().is_empty() { ProviderKind::Ollama.default_base_url() } else { &cfg.base_url }));
    let agent = sse::agent(cfg.timeout, &url);
    let body = serde_json::to_vec(&json!({ "model": cfg.model })).unwrap_or_default();
    let resp = agent.post(&url).header("content-type", "application/json").send(&body[..]).map_err(|e| who.transport(&e))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(who.http_error(status, &sse::read_error_body(resp)));
    }
    let text = resp
        .into_body()
        .with_config()
        .limit(16 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| if matches!(e, ureq::Error::Timeout(_)) { who.timed_out_by(&e) } else { who.cut_by(&e) })?;
    let v: Value = serde_json::from_str(&text).map_err(|e| who.garbled_by(&e))?;
    let info = v.get("model_info");
    let arch = info.and_then(|i| i.get("general.architecture")).and_then(|a| a.as_str());
    Ok(arch.and_then(|a| sse::as_u32(info.and_then(|i| i.get(format!("{a}.context_length"))))))
}

#[cfg(test)]
mod tests {
    use super::native_base;

    #[test]
    fn native_roots() {
        assert_eq!(native_base("http://127.0.0.1:11434/v1"), "http://127.0.0.1:11434");
        assert_eq!(native_base("http://127.0.0.1:11434/v1/"), "http://127.0.0.1:11434");
        assert_eq!(native_base("http://h:1/"), "http://h:1");
    }
}
