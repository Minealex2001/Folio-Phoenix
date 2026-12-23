//! What the HTTP providers share: a Server-Sent Events reader, the streaming runner that makes a request
//! cancellable within milliseconds, and the mapping from HTTP failures to [`LlmError`] with short Spanish
//! messages.
//!
//! # SSE
//!
//! [`SseReader`] follows the WHATWG «server-sent events» parsing rules
//! (<https://html.spec.whatwg.org/multipage/server-sent-events.html#event-stream-interpretation>): lines end in
//! LF, CRLF or a lone CR; `:` starts a comment; `data:` lines accumulate (joined with `\n`); `event:` names the
//! event; one leading space after the colon is dropped; a blank line dispatches; an event without data is not
//! dispatched; an unfinished event at end of stream is discarded. `[DONE]` is just data: the OpenAI parser treats
//! it as the end.
//!
//! # Cancelling (why a helper thread and `Agent::shutdown`)
//!
//! ureq 3 reads are blocking and cannot be interrupted from the same thread, and a short per-read timeout does
//! not help either: a timed-out read fails the whole body. So the request runs on a helper thread that owns a
//! private [`ureq::Agent`] (one per request, no pooling), and the calling thread only relays events from a channel,
//! checking the [`CancelToken`] every [`POLL`] (20 ms). On cancel it calls [`ureq::Agent::shutdown`] (ureq ≥ 3.5):
//! that shuts down the socket of the request in flight (`shutdown(Both)` on the `TcpStream`, under TLS too), which
//! wakes the helper's blocked read, and refuses any connection still being opened. The caller returns
//! `Err(Cancelled)` at once without waiting for the helper; the helper ends on its own (at worst when a DNS lookup
//! in progress finishes, which nothing can interrupt). Closing the socket is what makes llama-server and Ollama
//! stop generating.
//!
//! The idle timeout between chunks is `ProviderConfig::timeout`, applied by ureq to every transport read
//! (`timeout_per_read`); it is also the connect and first-response timeout.

use std::io::{self, BufRead};
use std::sync::mpsc;
use web_time::{Duration, Instant};

#[cfg(target_arch = "wasm32")]
pub(crate) mod web;

use crate::types::{CancelToken, ChatDone, ChatEvent, ErrorKind, LlmError, ToolCall, Usage, WebCitation};

/// How often the calling thread checks the cancel flag while a request runs.
pub(crate) const POLL: Duration = Duration::from_millis(20);
/// Longest SSE line accepted (a model chunk is a few hundred bytes; this only guards memory).
const MAX_LINE: usize = 8 * 1024 * 1024;
/// Longest error body read to classify a failure.
const MAX_ERROR_BODY: u64 = 64 * 1024;

// ---------------------------------------------------------------------------------------------------------------
// SSE reader
// ---------------------------------------------------------------------------------------------------------------

/// One dispatched server-sent event.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SseEvent {
    /// The `event:` name, if the server gave one.
    pub event: Option<String>,
    /// The `data:` lines joined with `\n`.
    pub data: String,
}

/// Reads [`SseEvent`]s from a byte stream. Checks the cancel token (if any) before every read from the source.
pub(crate) struct SseReader<R> {
    inner: R,
    cancel: Option<CancelToken>,
    /// The previous line ended in CR: a following LF belongs to it.
    after_cr: bool,
    line: Vec<u8>,
    event: Option<String>,
    data: String,
    has_data: bool,
}

impl<R: BufRead> SseReader<R> {
    pub fn new(inner: R, cancel: Option<CancelToken>) -> Self {
        Self { inner, cancel, after_cr: false, line: Vec::new(), event: None, data: String::new(), has_data: false }
    }

    /// The next event, `Ok(None)` at end of stream. A cancelled token gives `ErrorKind::Interrupted`.
    pub fn next_event(&mut self) -> io::Result<Option<SseEvent>> {
        loop {
            match self.next_line()? {
                None => return Ok(None),
                Some(line) => {
                    if line.is_empty() {
                        if let Some(ev) = self.dispatch() {
                            return Ok(Some(ev));
                        }
                    } else {
                        self.field(&line);
                    }
                }
            }
        }
    }

    fn dispatch(&mut self) -> Option<SseEvent> {
        let event = self.event.take();
        if !self.has_data {
            self.data.clear();
            return None;
        }
        self.has_data = false;
        let mut data = std::mem::take(&mut self.data);
        if data.ends_with('\n') {
            data.pop();
        }
        Some(SseEvent { event, data })
    }

    fn field(&mut self, line: &str) {
        if line.starts_with(':') {
            return; // comment (keep-alives, OpenRouter's «: PROCESSING»)
        }
        let (name, value) = match line.find(':') {
            Some(i) => {
                let v = &line[i + 1..];
                (&line[..i], v.strip_prefix(' ').unwrap_or(v))
            }
            None => (line, ""),
        };
        match name {
            "data" => {
                self.data.push_str(value);
                self.data.push('\n');
                self.has_data = true;
            }
            "event" => self.event = Some(value.to_string()),
            _ => {} // id, retry and unknown fields: not needed here
        }
    }

    /// One line without its terminator; `None` at end of stream (an unterminated last line is discarded with its event).
    fn next_line(&mut self) -> io::Result<Option<String>> {
        self.line.clear();
        loop {
            if self.cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
            }
            let buf = match self.inner.fill_buf() {
                Ok(b) => b,
                Err(e) if e.kind() == io::ErrorKind::Interrupted && self.cancel.is_none() => continue,
                Err(e) => return Err(e),
            };
            if buf.is_empty() {
                return Ok(None);
            }
            let mut start = 0;
            if self.after_cr {
                self.after_cr = false;
                if buf[0] == b'\n' {
                    start = 1;
                }
            }
            match buf[start..].iter().position(|&b| b == b'\n' || b == b'\r') {
                Some(p) => {
                    let end = start + p;
                    self.line.extend_from_slice(&buf[start..end]);
                    let was_cr = buf[end] == b'\r';
                    // CRLF in the same buffer: consume both.
                    let consumed = if was_cr && end + 1 < buf.len() && buf[end + 1] == b'\n' {
                        end + 2
                    } else {
                        self.after_cr = was_cr;
                        end + 1
                    };
                    self.inner.consume(consumed);
                    let line = String::from_utf8_lossy(&self.line).into_owned();
                    return Ok(Some(line));
                }
                None => {
                    let n = buf.len();
                    self.line.extend_from_slice(&buf[start..]);
                    self.inner.consume(n);
                    if self.line.len() > MAX_LINE {
                        return Err(io::Error::new(io::ErrorKind::InvalidData, "line too long"));
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------------------------------

/// Who the user is talking to, for messages: «No se pudo conectar con Ollama.»
#[derive(Clone, Debug)]
pub(crate) struct Who {
    pub label: &'static str,
    pub model: String,
    /// The request offered tools: a 4xx that blames them becomes [`ErrorKind::ToolsUnsupported`].
    pub tools: bool,
}

impl Who {
    fn base(&self, kind: ErrorKind, message: String, what: &str, why: Option<&str>) -> LlmError {
        let detail = match why {
            Some(w) => format!("{what} ({}, model {}): {w}", self.label, self.model),
            None => format!("{what} ({}, model {})", self.label, self.model),
        };
        LlmError::new(kind, message).with_detail(detail)
    }
    pub fn timed_out_by(&self, why: &dyn std::fmt::Display) -> LlmError {
        self.base(ErrorKind::Network, folio_i18n::tr!("net-llm-provider-timeout", label = self.label), "timed out", Some(&why.to_string()))
    }
    pub fn cut_by(&self, why: &dyn std::fmt::Display) -> LlmError {
        self.base(ErrorKind::Network, folio_i18n::tr!("net-llm-provider-cut", label = self.label), "connection cut before the end", Some(&why.to_string()))
    }
    pub fn garbled(&self) -> LlmError {
        self.base(ErrorKind::Server, folio_i18n::tr!("net-llm-provider-garbled", label = self.label), "unexpected response shape", None)
    }
    /// A body or event that did not parse: `why` is the JSON error (position and kind, never the text).
    pub fn garbled_by(&self, why: &dyn std::fmt::Display) -> LlmError {
        self.base(ErrorKind::Server, folio_i18n::tr!("net-llm-provider-garbled", label = self.label), "response is not valid JSON", Some(&why.to_string()))
    }

    /// Classifies an HTTP failure. `body` is only inspected, never copied into the message (it may echo the key,
    /// as OpenAI's «Incorrect API key provided: sk-…» does).
    pub fn http_error(&self, status: u16, body: &str) -> LlmError {
        let lower = body.to_lowercase();
        let has = |needles: &[&str]| needles.iter().any(|n| lower.contains(n));
        let context = status == 413
            || has(&[
                "context_length_exceeded",
                "context length",
                "context window",
                "maximum context",
                "exceed_context_size",
                "exceeds the available context",
                "prompt is too long",
                "too many tokens",
                "input token count",
                "exceeds the maximum number of tokens",
            ]);
        let model_missing = has(&["model_not_found"])
            || (lower.contains("model")
                && has(&["not found", "does not exist", "not_found", "no such model", "is not supported", "unknown model"]));
        let bad_key = has(&["api key not valid", "api_key_invalid", "invalid api key", "invalid_api_key", "incorrect api key"]);

        let (kind, message) = if self.tools && status != 401 && status != 403 && status != 429 && status < 500 && Self::tools_rejected(&lower) {
            (ErrorKind::ToolsUnsupported, folio_i18n::tr!("net-llm-provider-no-tools", model = self.model.as_str(), label = self.label))
        } else if status == 401 || status == 403 || bad_key {
            (ErrorKind::Auth, folio_i18n::tr!("net-llm-provider-bad-key"))
        } else if status == 402 {
            (ErrorKind::BadRequest, folio_i18n::tr!("net-llm-provider-no-credit", label = self.label))
        } else if status == 429 {
            (ErrorKind::RateLimit, folio_i18n::tr!("net-llm-provider-rate-limit"))
        } else if context && status < 500 {
            (ErrorKind::ContextTooLong, folio_i18n::tr!("net-llm-provider-context"))
        } else if status == 404 || (model_missing && status < 500) {
            (ErrorKind::ModelNotFound, folio_i18n::tr!("net-llm-provider-no-model", model = self.model.as_str(), label = self.label))
        } else if status == 529 || status == 503 {
            (ErrorKind::Server, folio_i18n::tr!("net-llm-provider-busy", label = self.label))
        } else if status >= 500 {
            (ErrorKind::Server, folio_i18n::tr!("net-llm-provider-server-error", label = self.label, status = status))
        } else {
            (ErrorKind::BadRequest, folio_i18n::tr!("net-llm-provider-bad-request", label = self.label, status = status))
        };
        LlmError::new(kind, message).with_detail(format!("HTTP {status} from {} (model {}): {}", self.label, self.model, error_text(body)))
    }

    /// An `error` object sent inside a 200 stream (Anthropic's `event: error`, OpenAI-compatible servers'
    /// `data: {"error": …}`, Gemini's). Classified by its type/status/code, like an HTTP error.
    pub fn stream_error(&self, err: &serde_json::Value) -> LlmError {
        let code = err.get("code").and_then(|c| c.as_u64()).map(|c| c as u16);
        let ty = err.get("type").or_else(|| err.get("status")).and_then(|t| t.as_str()).unwrap_or("");
        let status = code.filter(|c| (400..600).contains(c)).unwrap_or(match ty {
            "authentication_error" | "permission_error" | "UNAUTHENTICATED" | "PERMISSION_DENIED" => 401,
            "rate_limit_error" | "RESOURCE_EXHAUSTED" | "rate_limit_exceeded" => 429,
            "not_found_error" | "NOT_FOUND" => 404,
            "overloaded_error" | "UNAVAILABLE" => 529,
            "invalid_request_error" | "INVALID_ARGUMENT" => 400,
            _ => 500,
        });
        self.http_error(status, &err.to_string())
    }

    /// Whether an error body (lowercased) says the server or model can't take tools. Only consulted when the request
/// offered tools. Known texts: Ollama «<model> does not support tools» (HTTP 400, also through `/v1`); llama-server
/// started without `--jinja` «tools param requires --jinja flag»; Gemini «Function calling is not enabled for
/// models/gemma-…» (400 INVALID_ARGUMENT); and the generic shape of a 4xx that names tools or function calling and
/// says it is not supported / not enabled (LM Studio, vLLM and other OpenAI-compatible servers).
pub(crate) fn tools_rejected(lower: &str) -> bool {
    let has = |needles: &[&str]| needles.iter().any(|n| lower.contains(n));
    if has(&["does not support tools", "requires --jinja", "function calling is not enabled", "tool use is not supported"]) {
        return true;
    }
    let names_tools = has(&["tool", "function call", "function_call", "functions"]);
    let refuses = has(&["not support", "unsupported", "not enabled", "not available", "no support"]);
    names_tools && refuses
}

/// Maps a ureq failure before the response arrived.
    pub fn transport(&self, e: &ureq::Error) -> LlmError {
        match e {
            ureq::Error::Timeout(_) => self.timed_out_by(e),
            _ => self.base(ErrorKind::Network, folio_i18n::tr!("net-llm-provider-cannot-connect", label = self.label), "could not connect", Some(&e.to_string())),
        }
    }
}

/// The useful part of an error body for the log: the `message` of a JSON error object when there is one
/// (`{"error": {"message": …}}`, `{"error": "…"}`, `{"message": …}`), otherwise the body itself. The log
/// scrubs it and removes anything that looks like a key (OpenAI echoes part of a wrong key).
pub(crate) fn error_text(body: &str) -> String {
    let v: Option<serde_json::Value> = serde_json::from_str(body.trim()).ok();
    let v = v.as_ref().map(|v| if let Some(a) = v.as_array() { a.first().unwrap_or(v) } else { v });
    let from_json = v.and_then(|v| {
        let e = v.get("error").unwrap_or(v);
        e.get("message").and_then(|m| m.as_str()).or_else(|| e.as_str()).map(|m| {
            let code = e.get("code").or_else(|| e.get("type")).or_else(|| e.get("status")).map(|c| c.to_string().trim_matches('"').to_string());
            match code {
                Some(c) if !c.is_empty() && c != "null" => format!("{c}: {m}"),
                _ => m.to_string(),
            }
        })
    });
    from_json.unwrap_or_else(|| body.trim().chars().take(400).collect())
}

// ---------------------------------------------------------------------------------------------------------------
// HTTP plumbing
// ---------------------------------------------------------------------------------------------------------------

/// A fresh agent for one request: nothing shared, so `shutdown` only touches this request. A loopback URL
/// (the embedded engine, Ollama or LM Studio on this computer) never goes through a proxy from the environment.
pub(crate) fn agent(timeout: Duration, url: &str) -> ureq::Agent {
    let t = Some(timeout);
    let builder = ureq::Agent::config_builder();
    let builder = if crate::Egress::of_url(url) == crate::Egress::Local { builder.proxy(None) } else { builder };
    builder
        .http_status_as_error(false)
        .user_agent("Folio")
        .timeout_resolve(t)
        .timeout_connect(t)
        .timeout_send_request(t)
        .timeout_send_body(t)
        .timeout_recv_response(t)
        .timeout_per_read(t)
        .timeout_per_write(t)
        .max_idle_connections(0)
        .build()
        .new_agent()
}

/// Request description, built on the calling thread and moved to the helper. Header values may hold the key:
/// `Debug` is deliberately not derived.
pub(crate) struct HttpPost {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

/// Result of reading an error response.
pub(crate) fn read_error_body(resp: ureq::http::Response<ureq::Body>) -> String {
    let mut body = resp.into_body();
    body.with_config().limit(MAX_ERROR_BODY).lossy_utf8(true).read_to_string().unwrap_or_default()
}

/// GET returning parsed JSON, blocking (used by `list_models`). Errors classified like chat errors.
pub(crate) fn get_json(
    who: &Who,
    timeout: Duration,
    url: &str,
    headers: &[(&'static str, String)],
) -> Result<serde_json::Value, LlmError> {
    let text = get_text(who, timeout, url, headers)?;
    serde_json::from_str(&text).map_err(|e| who.garbled_by(&e))
}

/// A GET whose body is text (a documentation page).
pub(crate) fn get_text(who: &Who, timeout: Duration, url: &str, headers: &[(&'static str, String)]) -> Result<String, LlmError> {
    if cfg!(target_arch = "wasm32") {
        // There, only what is waited for ([`web`]); and no page of documentation lets another read it.
        return Err(who.base(ErrorKind::Network, folio_i18n::tr!("net-llm-provider-request-failed"), "not in a browser", None));
    }
    let agent = agent(timeout, url);
    let mut req = agent.get(url);
    for (k, v) in headers {
        req = req.header(*k, v.as_str());
    }
    let resp = req.call().map_err(|e| who.transport(&e))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(who.http_error(status, &read_error_body(resp)));
    }
    let mut body = resp.into_body();
    let text = body
        .with_config()
        .limit(16 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| if matches!(e, ureq::Error::Timeout(_)) { who.timed_out_by(&e) } else { who.cut_by(&e) })?;
    Ok(text)
}

/// What a provider's stream parser says after each event.
pub(crate) enum Flow {
    Continue,
    /// The stream is complete (`[DONE]`, `message_stop`): stop reading.
    Stop,
}

/// Turns one provider's SSE events into [`ChatEvent`]s. Runs on the helper thread.
pub(crate) trait StreamParser: Send + 'static {
    fn on_event(&mut self, ev: SseEvent, emit: &mut dyn FnMut(ChatEvent)) -> Result<Flow, LlmError>;
    /// Called once the stream ended (Stop or end of body): final usage, truncation and the tool calls, or an error
    /// if the stream ended before the provider's end marker.
    fn finish(self: Box<Self>, eof_without_stop: bool) -> Result<Finished, LlmError>;
}

/// What a parser hands back at the end of a stream.
#[derive(Debug, Default)]
pub(crate) struct Finished {
    pub usage: Option<Usage>,
    pub truncated: bool,
    pub tool_calls: Vec<ToolCall>,
    pub web_citations: Vec<WebCitation>,
    /// The provider's own count of searches, when it gave one.
    pub web_searches: Option<u32>,
    pub search_entry_point_html: Option<String>,
}

impl Finished {
    pub(crate) fn into_done(self, ttft_ms: Option<u64>) -> ChatDone {
        let web_searches = self.web_searches.unwrap_or(u32::from(!self.web_citations.is_empty()));
        ChatDone {
            usage: self.usage,
            ttft_ms,
            truncated: self.truncated,
            tool_calls: self.tool_calls,
            web_citations: self.web_citations,
            web_searches,
            search_entry_point_html: self.search_entry_point_html,
        }
    }
}

/// A complete [`ToolCall`] from its id, name and the arguments text as streamed. Empty arguments mean `{}` (a
/// tool without parameters); anything that does not parse keeps `raw`, with `valid_json` false and `Null`.
pub(crate) fn tool_call(id: String, name: String, raw: String) -> ToolCall {
    let trimmed = raw.trim();
    let parsed = if trimmed.is_empty() { Ok(serde_json::json!({})) } else { serde_json::from_str::<serde_json::Value>(trimmed) };
    match parsed {
        Ok(arguments) => ToolCall { id, name, arguments, raw, valid_json: true },
        Err(_) => ToolCall { id, name, arguments: serde_json::Value::Null, raw, valid_json: false },
    }
}

/// An id for a call the provider gave none (Gemini before ids, a local server that omits them): unique in this
/// process and never reused, so the loop can pair results with calls.
pub(crate) fn generated_call_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let t = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    format!("{GENERATED_ID_PREFIX}{t:x}{n:x}")
}

/// Prefix of [`generated_call_id`]: such ids are Folio's, so they are not sent back as the provider's own.
pub(crate) const GENERATED_ID_PREFIX: &str = "folio_call_";

/// The arguments of a call as JSON text for the history: the object when it parsed, else `{}` (an invalid text sent
/// back would make some servers — llama-server applies the chat template to it — reject the whole request; the
/// tool result already tells the model its arguments were not JSON).
pub(crate) fn arguments_text(c: &ToolCall) -> String {
    if c.valid_json { serde_json::to_string(&c.arguments).unwrap_or_else(|_| "{}".into()) } else { "{}".into() }
}

/// The arguments of a call as a JSON object for providers that take an object (Anthropic `input`, Gemini `args`).
pub(crate) fn arguments_object(c: &ToolCall) -> serde_json::Value {
    if c.valid_json && c.arguments.is_object() { c.arguments.clone() } else { serde_json::json!({}) }
}

/// The name of the call `id` answers, looked up in the assistant turns of the history (Gemini's
/// `functionResponse` and Mistral's tool message need it).
pub(crate) fn call_name<'a>(messages: &'a [crate::types::Message], id: &str) -> Option<&'a str> {
    messages.iter().flat_map(|m| m.tool_calls.iter()).find(|c| c.id == id).map(|c| c.name.as_str())
}

/// Before the stream starts, a provider may want to retry once with another body (OpenAI models that reject
/// `temperature`). Given status and error body, return a new body to retry with.
pub(crate) type Retry = Box<dyn Fn(u16, &str) -> Option<Vec<u8>> + Send>;

enum Msg {
    Event(ChatEvent),
    Done(Result<Finished, LlmError>),
}

/// [`get_json`] for the calls that are waited for.
pub(crate) async fn get_json_later(who: &Who, timeout: Duration, url: &str, headers: &[(&'static str, String)]) -> Result<serde_json::Value, LlmError> {
    #[cfg(target_arch = "wasm32")]
    return web::get_json(who, timeout, url, headers).await;
    #[cfg(not(target_arch = "wasm32"))]
    get_json(who, timeout, url, headers)
}

/// [`run_stream`] for the calls that are waited for.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_stream_later(
    who: Who,
    timeout: Duration,
    post: HttpPost,
    retry: Option<Retry>,
    parser: Box<dyn StreamParser>,
    cancel: &CancelToken,
    on_event: &mut dyn FnMut(ChatEvent),
) -> Result<ChatDone, LlmError> {
    #[cfg(target_arch = "wasm32")]
    return web::run_stream(who, timeout, post, retry, parser, cancel, on_event).await;
    #[cfg(not(target_arch = "wasm32"))]
    run_stream(who, timeout, post, retry, parser, cancel, on_event)
}

/// Runs a streaming POST on a helper thread, relays its events to `on_event` on the calling thread and returns
/// within [`POLL`] of a cancel (see the module docs).
pub(crate) fn run_stream(
    who: Who,
    timeout: Duration,
    post: HttpPost,
    retry: Option<Retry>,
    parser: Box<dyn StreamParser>,
    cancel: &CancelToken,
    on_event: &mut dyn FnMut(ChatEvent),
) -> Result<ChatDone, LlmError> {
    if cancel.is_cancelled() {
        return Err(LlmError::cancelled());
    }
    let started = Instant::now();
    let agent = agent(timeout, &post.url);
    let (tx, rx) = mpsc::channel::<Msg>();
    let helper_agent = agent.clone();
    let helper_cancel = cancel.clone();
    let spawned = std::thread::Builder::new().name("folio-llm-stream".into()).spawn(move || {
        let tx_events = tx.clone();
        let result = stream_on_helper(&helper_agent, &who, post, retry, parser, &helper_cancel, &mut |ev| {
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
        match rx.recv_timeout(POLL) {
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

fn stream_on_helper(
    agent: &ureq::Agent,
    who: &Who,
    post: HttpPost,
    retry: Option<Retry>,
    mut parser: Box<dyn StreamParser>,
    cancel: &CancelToken,
    emit: &mut dyn FnMut(ChatEvent),
) -> Result<Finished, LlmError> {
    let send = |body: &[u8]| {
        let mut req = agent.post(&post.url).header("content-type", "application/json").header("accept", "text/event-stream");
        for (k, v) in &post.headers {
            req = req.header(*k, v.as_str());
        }
        req.send(body)
    };
    let mut resp = send(&post.body).map_err(|e| who.transport(&e))?;
    let mut status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        let body = read_error_body(resp);
        let again = retry.as_ref().and_then(|r| r(status, &body));
        match again {
            Some(new_body) if !cancel.is_cancelled() => {
                resp = send(&new_body).map_err(|e| who.transport(&e))?;
                status = resp.status().as_u16();
                if !(200..300).contains(&status) {
                    return Err(who.http_error(status, &read_error_body(resp)));
                }
            }
            _ => return Err(who.http_error(status, &body)),
        }
    }

    let reader = io::BufReader::with_capacity(16 * 1024, resp.into_body().into_reader());
    let mut sse = SseReader::new(reader, Some(cancel.clone()));
    let mut stopped = false;
    loop {
        match sse.next_event() {
            Ok(Some(ev)) => {
                if let Flow::Stop = parser.on_event(ev, emit)? {
                    stopped = true;
                    break;
                }
            }
            Ok(None) => break,
            Err(e) => {
                if cancel.is_cancelled() {
                    return Err(LlmError::cancelled());
                }
                return Err(if e.kind() == io::ErrorKind::TimedOut || is_timeout(&e) { who.timed_out_by(&e) } else { who.cut_by(&e) });
            }
        }
    }
    parser.finish(!stopped)
}

fn is_timeout(e: &io::Error) -> bool {
    e.get_ref()
        .and_then(|inner| inner.downcast_ref::<ureq::Error>())
        .is_some_and(|u| matches!(u, ureq::Error::Timeout(_)))
}

/// `serde_json` number → u32 (saturating), for usage fields.
pub(crate) fn as_u32(v: Option<&serde_json::Value>) -> Option<u32> {
    v.and_then(|n| n.as_u64()).map(|n| n.min(u32::MAX as u64) as u32)
}

/// Trims the trailing slash of a base URL.
pub(crate) fn base(url: &str) -> &str {
    url.trim_end_matches('/')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn all(input: &[u8]) -> Vec<SseEvent> {
        let mut r = SseReader::new(Cursor::new(input.to_vec()), None);
        let mut v = Vec::new();
        while let Some(e) = r.next_event().unwrap() {
            v.push(e);
        }
        v
    }

    /// Byte-by-byte reader, to cross every buffer boundary (CR at the end of one read, LF at the start of the next).
    struct OneByte(Vec<u8>, usize);
    impl io::Read for OneByte {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.1 >= self.0.len() || buf.is_empty() {
                return Ok(0);
            }
            buf[0] = self.0[self.1];
            self.1 += 1;
            Ok(1)
        }
    }

    fn all_slow(input: &[u8]) -> Vec<SseEvent> {
        let mut r = SseReader::new(io::BufReader::with_capacity(1, OneByte(input.to_vec(), 0)), None);
        let mut v = Vec::new();
        while let Some(e) = r.next_event().unwrap() {
            v.push(e);
        }
        v
    }

    #[test]
    fn data_event_comments_and_line_endings() {
        let input = b": keep-alive\r\nevent: message_start\r\ndata: {\"a\":1}\r\n\r\ndata:x\ndata: y\n\n:c\rdata: z\r\r";
        let expected = vec![
            SseEvent { event: Some("message_start".into()), data: "{\"a\":1}".into() },
            SseEvent { event: None, data: "x\ny".into() },
            SseEvent { event: None, data: "z".into() },
        ];
        assert_eq!(all(input), expected);
        assert_eq!(all_slow(input), expected);
    }

    #[test]
    fn events_without_data_and_unfinished_tail_are_dropped() {
        let input = b"event: ping\n\nid: 3\nretry: 10\n\ndata: [DONE]\n\ndata: half";
        assert_eq!(all(input), vec![SseEvent { event: None, data: "[DONE]".into() }]);
    }

    #[test]
    fn only_one_leading_space_is_removed_and_empty_data_counts() {
        let input = b"data:  two\n\ndata\n\n";
        assert_eq!(
            all(input),
            vec![SseEvent { event: None, data: " two".into() }, SseEvent { event: None, data: "".into() }]
        );
    }

    #[test]
    fn cancelled_reader_stops() {
        let c = CancelToken::new();
        c.cancel();
        let mut r = SseReader::new(Cursor::new(b"data: a\n\n".to_vec()), Some(c));
        assert_eq!(r.next_event().unwrap_err().kind(), io::ErrorKind::Interrupted);
    }

    #[test]
    fn http_errors_are_classified_without_echoing_the_body() {
        let who = Who { label: "OpenAI", model: "m".into(), tools: false };
        let key = "sk-live-SECRET123";
        let e = who.http_error(401, &format!("{{\"error\":{{\"message\":\"Incorrect API key provided: {key}\"}}}}"));
        assert_eq!(e.kind, ErrorKind::Auth);
        assert!(!e.message.contains(key) && !format!("{e:?}").contains(key));
        assert_eq!(who.http_error(429, "").kind, ErrorKind::RateLimit);
        assert_eq!(who.http_error(404, "").kind, ErrorKind::ModelNotFound);
        assert_eq!(who.http_error(400, "{\"error\":{\"code\":\"context_length_exceeded\"}}").kind, ErrorKind::ContextTooLong);
        assert_eq!(who.http_error(400, "the request exceeds the available context size").kind, ErrorKind::ContextTooLong);
        assert_eq!(who.http_error(400, "{\"error\":\"model \\\"x\\\" not found, try pulling it first\"}").kind, ErrorKind::ModelNotFound);
        assert_eq!(who.http_error(400, "API key not valid. Please pass a valid API key.").kind, ErrorKind::Auth);
        assert_eq!(who.http_error(500, "").kind, ErrorKind::Server);
        assert_eq!(who.http_error(529, "").kind, ErrorKind::Server);
        assert_eq!(who.http_error(422, "").kind, ErrorKind::BadRequest);
    }

    #[test]
    fn tool_rejections_only_count_when_tools_were_sent() {
        let ollama = r#"{"error":{"message":"registry.ollama.ai/library/gemma3:latest does not support tools","type":"invalid_request_error","param":null,"code":null}}"#;
        let with = Who { label: "Ollama", model: "gemma3".into(), tools: true };
        let without = Who { tools: false, ..with.clone() };
        let e = with.http_error(400, ollama);
        assert_eq!(e.kind, ErrorKind::ToolsUnsupported);
        assert!(e.message.contains("gemma3") && !e.message.contains("registry"), "{}", e.message);
        assert_eq!(without.http_error(400, ollama).kind, ErrorKind::BadRequest);
        assert_eq!(with.http_error(500, "tools param requires --jinja flag").kind, ErrorKind::Server);
        for body in [
            "tools param requires --jinja flag",
            "Function calling is not enabled for models/gemma-3-27b-it",
            "{\"error\":\"This model does not support tool calling\"}",
            "Tool use is not supported for this model",
        ] {
            assert_eq!(with.http_error(400, body).kind, ErrorKind::ToolsUnsupported, "{body}");
        }
        // A 400 about something else, or an auth failure, stays what it was.
        assert_eq!(with.http_error(400, "{\"error\":{\"message\":\"bad\"}}").kind, ErrorKind::BadRequest);
        assert_eq!(with.http_error(401, "tools not supported").kind, ErrorKind::Auth);
    }

    #[test]
    fn tool_call_arguments() {
        let ok = tool_call("a".into(), "search".into(), "{\"q\":\"x\"}".into());
        assert!(ok.valid_json && ok.arguments["q"] == "x");
        let empty = tool_call("b".into(), "list".into(), " ".into());
        assert!(empty.valid_json && empty.arguments == serde_json::json!({}));
        let bad = tool_call("c".into(), "search".into(), "{\"q\": ".into());
        assert!(!bad.valid_json && bad.arguments.is_null() && bad.raw == "{\"q\": ");
        assert_eq!(arguments_text(&bad), "{}");
        assert_ne!(generated_call_id(), generated_call_id());
    }
}
