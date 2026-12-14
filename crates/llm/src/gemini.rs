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

use serde_json::{Value, json};

use crate::anthropic::encode;
use crate::sse::{self, Flow, HttpPost, SseEvent, StreamParser, Who};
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
        Who { label: ProviderKind::Gemini.label(), model: self.cfg.model.clone() }
    }

    fn headers(&self) -> Vec<(&'static str, String)> {
        match self.cfg.api_key.as_ref().filter(|k| !k.is_empty()) {
            Some(k) => vec![("x-goog-api-key", k.as_str().to_string())],
            None => Vec::new(),
        }
    }

    fn body(&self, req: &ChatRequest) -> Vec<u8> {
        let system: Vec<&str> = req.messages.iter().filter(|m| m.role == Role::System).map(|m| m.content.as_str()).collect();
        let contents: Vec<Value> = req
            .messages
            .iter()
            .filter(|m| m.role != Role::System)
            .map(|m| {
                let role = if m.role == Role::Assistant { "model" } else { "user" };
                json!({ "role": role, "parts": [{ "text": m.content }] })
            })
            .collect();
        let mut body = json!({
            "contents": contents,
            "generationConfig": { "maxOutputTokens": req.max_tokens, "temperature": req.temperature },
        });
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
        let post = HttpPost {
            url: format!("{}/models/{}:streamGenerateContent?alt=sse", self.cfg.base_url, encode(&self.cfg.model)),
            headers: self.headers(),
            body: self.body(req),
        };
        let parser = Box::new(GeminiParser { who: self.who(), usage: None, finish: None, any_text: false });
        sse::run_stream(self.who(), self.cfg.timeout, post, None, parser, cancel, on_event)
    }

    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        let mut out = Vec::new();
        let mut token: Option<String> = None;
        for _ in 0..10 {
            let mut url = format!("{}/models?pageSize=1000", self.cfg.base_url);
            if let Some(t) = &token {
                url.push_str("&pageToken=");
                url.push_str(&encode(t));
            }
            let v = sse::get_json(&self.who(), self.cfg.timeout, &url, &self.headers())?;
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
    }
}

struct GeminiParser {
    who: Who,
    usage: Option<Usage>,
    finish: Option<String>,
    any_text: bool,
}

impl StreamParser for GeminiParser {
    fn on_event(&mut self, ev: SseEvent, emit: &mut dyn FnMut(ChatEvent)) -> Result<Flow, LlmError> {
        let data = ev.data.trim();
        if data.is_empty() {
            return Ok(Flow::Continue);
        }
        let v: Value = serde_json::from_str(data).map_err(|_| self.who.garbled())?;
        if let Some(err) = v.get("error") {
            return Err(self.who.stream_error(err));
        }
        if v.pointer("/promptFeedback/blockReason").and_then(|b| b.as_str()).is_some() {
            return Err(LlmError::new(ErrorKind::BadRequest, "Gemini bloqueó la pregunta."));
        }
        if let Some(u) = v.get("usageMetadata") {
            let thoughts = sse::as_u32(u.get("thoughtsTokenCount")).unwrap_or(0);
            self.usage = Some(Usage {
                prompt_tokens: sse::as_u32(u.get("promptTokenCount")).unwrap_or(0),
                completion_tokens: sse::as_u32(u.get("candidatesTokenCount")).unwrap_or(0).saturating_add(thoughts),
            });
        }
        if let Some(cand) = v.get("candidates").and_then(|c| c.as_array()).and_then(|c| c.first()) {
            if let Some(parts) = cand.pointer("/content/parts").and_then(|p| p.as_array()) {
                for part in parts {
                    let Some(text) = part.get("text").and_then(|t| t.as_str()).filter(|t| !t.is_empty()) else { continue };
                    if part.get("thought").and_then(|t| t.as_bool()) == Some(true) {
                        emit(ChatEvent::Reasoning(text.to_string()));
                    } else {
                        self.any_text = true;
                        emit(ChatEvent::Token(text.to_string()));
                    }
                }
            }
            if let Some(f) = cand.get("finishReason").and_then(|f| f.as_str()) {
                self.finish = Some(f.to_string());
            }
        }
        Ok(Flow::Continue)
    }

    fn finish(self: Box<Self>, _eof_without_stop: bool) -> Result<(Option<Usage>, bool), LlmError> {
        match self.finish.as_deref() {
            None => Err(self.who.cut()),
            Some("STOP") | Some("MAX_TOKENS") | Some("FINISH_REASON_UNSPECIFIED") => {
                Ok((self.usage, self.finish.as_deref() == Some("MAX_TOKENS")))
            }
            // SAFETY, RECITATION, BLOCKLIST, PROHIBITED_CONTENT, SPII, OTHER…
            Some(_) if !self.any_text => Err(LlmError::new(ErrorKind::BadRequest, "Gemini no quiso responder a esta pregunta.")),
            Some(_) => Ok((self.usage, false)),
        }
    }
}
