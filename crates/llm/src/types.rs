//! Shared types and the two traits every part of Quill codes against. Changing them is the architect's call.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use web_time::Duration;

use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProviderKind {
    /// Folio's own engine: bundled llama-server driven by folio-llm-worker, on 127.0.0.1.
    Embedded,
    Ollama,
    LmStudio,
    OpenAi,
    Anthropic,
    Gemini,
    /// Mistral AI (La Plateforme), a European provider based in the EU.
    Mistral,
    /// Meta's Model API (Muse models), OpenAI-compatible Chat Completions at `https://api.meta.ai/v1`.
    Meta,
    /// DeepSeek's API, OpenAI-compatible Chat Completions at `https://api.deepseek.com` (based in China).
    DeepSeek,
    /// GitHub Copilot through the user's own Copilot CLI and its ACP server (`copilot --acp --stdio`, [`crate::acp`]):
    /// their sign-in and their licence's credits; Folio never handles the token. `base_url` is the CLI's path when
    /// set (empty: looked up).
    Copilot,
    /// Gemini Nano, the model Android itself keeps on some phones (AICore, through ML Kit): only the phone's app can
    /// ask it, so its [`ChatProvider`] is in `crates/mobile`. A computer only finds its name in chats made there.
    Nano,
    /// Quill Cloud: the models of the Folio server the account is in, with no key of one's own. Its [`ChatProvider`] is in
    /// `folio_quill::cloud`.
    Cloud,
    /// Deterministic provider for tests and CI (never offered in release builds' UI).
    Fake,
}

impl ProviderKind {
    /// Stable id for preferences and keyring keys.
    pub fn id(self) -> &'static str {
        match self {
            Self::Embedded => "embedded",
            Self::Ollama => "ollama",
            Self::LmStudio => "lmstudio",
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
            Self::Gemini => "gemini",
            Self::Mistral => "mistral",
            Self::Meta => "meta",
            Self::DeepSeek => "deepseek",
            Self::Copilot => "copilot",
            Self::Nano => "gemini-nano",
            Self::Cloud => "quill-cloud",
            Self::Fake => "fake",
        }
    }
    pub fn from_id(s: &str) -> Option<Self> {
        Some(match s {
            "embedded" => Self::Embedded,
            "ollama" => Self::Ollama,
            "lmstudio" => Self::LmStudio,
            "openai" => Self::OpenAi,
            "anthropic" => Self::Anthropic,
            "gemini" => Self::Gemini,
            "mistral" => Self::Mistral,
            "meta" => Self::Meta,
            "deepseek" => Self::DeepSeek,
            "copilot" => Self::Copilot,
            "gemini-nano" => Self::Nano,
            "quill-cloud" => Self::Cloud,
            "fake" => Self::Fake,
            _ => return None,
        })
    }
    /// Name shown to the user («Salió del equipo: OpenAI»).
    pub fn label(self) -> &'static str {
        match self {
            Self::Embedded => folio_i18n::tr_static!("net-llm-provider-embedded"),
            Self::Ollama => "Ollama",
            Self::LmStudio => "LM Studio",
            Self::OpenAi => "OpenAI",
            Self::Anthropic => "Claude (Anthropic)",
            Self::Gemini => "Gemini (Google)",
            Self::Mistral => "Mistral AI",
            Self::Meta => "Meta (Muse)",
            Self::DeepSeek => "DeepSeek",
            Self::Copilot => "GitHub Copilot",
            Self::Nano => "Gemini Nano",
            Self::Cloud => "Quill Cloud",
            Self::Fake => folio_i18n::tr_static!("net-llm-provider-fake"),
        }
    }
    /// Whether this provider's API takes pictures in a chat request (the model chosen may still not see them:
    /// local servers answer an error then). Read in the providers' docs (2026-12-14):
    /// - OpenAI: <https://developers.openai.com/api/docs/guides/images-vision> (base64 data URLs; PNG, JPEG, WebP,
    ///   non-animated GIF).
    /// - Anthropic: <https://platform.claude.com/docs/en/build-with-claude/vision> (`image` blocks, base64; JPEG,
    ///   PNG, GIF, WebP; 10 MB per image, 8000 px per side).
    /// - Gemini: <https://aistudio.google.com/api-reference/generate-content> (`inlineData` parts; 20 MB per request
    ///   inline, <https://aistudio.google.com/docs/image-understanding>).
    /// - Mistral: <https://docs.mistral.ai/capabilities/vision/> (`image_url` data URLs; 10 MB, 8 images per request;
    ///   Large 3/4, Medium 3.1, Small 3.2, Ministral 3).
    /// - Meta: <https://dev.meta.ai/docs/media-understanding> (Chat Completions `image_url` data URLs, up to 50).
    /// - DeepSeek: <https://api-docs.deepseek.com/> documents text-only chat: no images.
    /// - Ollama: <https://docs.ollama.com/api/openai-compatibility> («Image content: Base64 encoded image»), with a
    ///   vision model. LM Studio: OpenAI-compatible, with a vision model.
    /// - Folio's engine: llama-server with the model's `mmproj` (<https://github.com/ggml-org/llama.cpp/blob/master/docs/multimodal.md>);
    ///   whether the chosen model has one is `catalog::vision_for`.
    pub fn sees_images(self) -> bool {
        // Copilot (ACP image blocks) and Gemini Nano: Folio sends them text only for now.
        !matches!(self, Self::DeepSeek | Self::Copilot | Self::Nano)
    }
    /// The provider's own web search, when Folio can use it with the API it speaks to that provider
    /// ([`ChatRequest::native_web_search`]): the engine's name for the user. Read in the docs (2026-12-16):
    /// - Gemini: `google_search` tool of `generateContent`, <https://ai.google.dev/gemini-api/docs/google-search>.
    /// - Anthropic: server tool `web_search_20250305`,
    ///   <https://platform.claude.com/docs/en/agents-and-tools/tool-use/web-search-tool>.
    /// - OpenAI: `None`. Folio speaks Chat Completions, where search only exists with dedicated search models
    ///   (`gpt-5-search-api`, which always search); the `web_search` tool is in the Responses API
    ///   (<https://developers.openai.com/api/docs/guides/tools-web-search>). Using it means a second client.
    /// - Mistral: `None`. `web_search` is a built-in of the Agents/Conversations API, not of Chat Completions
    ///   (<https://docs.mistral.ai/agents/connectors/websearch/>), which is what Folio uses.
    /// - Meta, DeepSeek, local servers and Copilot (ACP, its own tools are always off): `None`.
    /// - Fake: «la búsqueda de prueba» only in debug builds with `FOLIO_QUILL_FAKE_NATIVE_SEARCH=1`.
    pub fn native_web_search(self) -> Option<&'static str> {
        match self {
            Self::Gemini => Some(folio_i18n::tr_static!("net-llm-search-gemini")),
            Self::Anthropic => Some(folio_i18n::tr_static!("net-llm-search-claude")),
            Self::Fake if crate::fake::native_search_enabled() => Some(folio_i18n::tr_static!("net-llm-search-fake")),
            _ => None,
        }
    }
    /// Questions leave this computer (a cloud API or Copilot): asked before the first use.
    pub fn is_cloud(self) -> bool {
        self.needs_key() || matches!(self, Self::Copilot | Self::Cloud)
    }
    pub fn needs_key(self) -> bool {
        matches!(self, Self::OpenAi | Self::Anthropic | Self::Gemini | Self::Mistral | Self::Meta | Self::DeepSeek)
    }
    /// A provider based in the European Union (today only Mistral AI).
    pub fn is_european(self) -> bool {
        matches!(self, Self::Mistral)
    }
    /// Shown with a «Recomendada» badge: the local providers keep everything on this computer (Folio's engine,
    /// Ollama, LM Studio) and Mistral AI is a cloud provider based in the EU.
    pub fn recommended(self) -> bool {
        matches!(self, Self::Embedded | Self::Ollama | Self::LmStudio | Self::Mistral | Self::Nano)
    }
    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::Embedded => "",
            Self::Ollama => "http://127.0.0.1:11434/v1",
            Self::LmStudio => "http://127.0.0.1:1234/v1",
            // The EU endpoint by default too (owner, 2026-12-14: every provider with an EU option defaults to it).
            Self::OpenAi => "https://eu.api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com/v1",
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta",
            // The EU endpoint by default (owner, 2026-12-14): see [`Region`].
            Self::Mistral => "https://api.eu.mistral.ai/v1",
            // https://dev.meta.ai/docs (overview: «Base URL https://api.meta.ai/v1», Bearer `MODEL_API_KEY`)
            Self::Meta => "https://api.meta.ai/v1",
            // https://api-docs.deepseek.com/ («base_url: https://api.deepseek.com», OpenAI format; `/chat/completions`,
            // `/models` hang directly from it).
            Self::DeepSeek => "https://api.deepseek.com",
            Self::Copilot | Self::Nano | Self::Cloud => "",
            Self::Fake => "",
        }
    }
}

/// Where a cloud provider says it processes requests, as chosen by its endpoint. Only what the provider's own docs
/// promise counts (2026-12-14):
/// - Mistral: <https://docs.mistral.ai/studio-api/regional-inference> — `api.eu.mistral.ai` (EU) and
///   `api.us.mistral.ai` (US) process inference in that region, billed at 1.1×, same key, function calling
///   supported, only models hosted there (list them against the regional URL); the global `api.mistral.ai`:
///   «Mistral does not commit to a specific inference location». Account, keys and billing data are not covered.
/// - OpenAI: <https://developers.openai.com/api/docs/guides/data-residency> — `https://eu.api.openai.com/v1` with a
///   key from a project created with European data residency (eligible organizations); inference and storage at
///   rest in the EU. `api.openai.com` gives no EU guarantee.
/// - Anthropic: <https://platform.claude.com/docs/en/manage-claude/data-residency> — no EU option (`inference_geo`
///   only global or us).
/// - Gemini Developer API: no regional endpoint (terms: data may be processed or cached in any country).
/// - Meta Model API: only `https://api.meta.ai/v1`, location not stated (<https://dev.meta.ai/docs>).
/// - DeepSeek: only `https://api.deepseek.com`; its privacy policy
///   (<https://cdn.deepseek.com/policies/en-US/deepseek-privacy-policy.html>, updated 2026-02-10): «we directly
///   collect, process and store your Personal Data in People's Republic of China».
///
/// Every provider that offers an EU endpoint uses it by default (owner, 2026-12-14); nothing detects location.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Region {
    /// The provider chooses (no location promised).
    Global,
    /// European Union.
    Eu,
    /// United States.
    Us,
}

impl Region {
    /// Stable id for preferences.
    pub fn id(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Eu => "eu",
            Self::Us => "us",
        }
    }
    pub fn from_id(s: &str) -> Option<Self> {
        Some(match s {
            "global" => Self::Global,
            "eu" => Self::Eu,
            "us" => Self::Us,
            _ => return None,
        })
    }
    /// Short name for selectors and the «salió del equipo» line: «UE», «Global», «EE. UU.».
    pub fn label(self) -> &'static str {
        match self {
            Self::Global => "Global",
            Self::Eu => "UE",
            Self::Us => "EE. UU.",
        }
    }
    /// The region a base URL promises, from its host: only the endpoints the providers document. `None` for any
    /// other host (a proxy, a local server…): no claim is made.
    pub fn of_url(url: &str) -> Option<Self> {
        let rest = url.split("://").nth(1).unwrap_or(url);
        let host = rest.split('/').next().unwrap_or("").rsplit('@').next().unwrap_or("").split(':').next().unwrap_or("").to_ascii_lowercase();
        match host.as_str() {
            "api.eu.mistral.ai" | "eu.api.openai.com" => Some(Self::Eu),
            "api.us.mistral.ai" => Some(Self::Us),
            "api.mistral.ai" | "api.openai.com" => Some(Self::Global),
            _ => None,
        }
    }
}

impl ProviderKind {
    /// The regions the user can choose for this provider, default first. Empty: one endpoint only.
    pub fn regions(self) -> &'static [Region] {
        match self {
            Self::Mistral => &[Region::Eu, Region::Global],
            Self::OpenAi => &[Region::Eu, Region::Global],
            _ => &[],
        }
    }
    /// The region used when the user chose none: the EU wherever the provider offers it.
    pub fn default_region(self) -> Option<Region> {
        self.regions().first().copied()
    }
    /// The base URL of this provider in `region`, if the provider offers it.
    pub fn region_base_url(self, region: Region) -> Option<&'static str> {
        Some(match (self, region) {
            (Self::Mistral, Region::Eu) => "https://api.eu.mistral.ai/v1",
            (Self::Mistral, Region::Global) => "https://api.mistral.ai/v1",
            (Self::OpenAi, Region::Global) => "https://api.openai.com/v1",
            (Self::OpenAi, Region::Eu) => "https://eu.api.openai.com/v1",
            _ => return None,
        })
    }
}

/// Where a request goes: decides the «salió del equipo» line under each answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Egress {
    /// Nothing left this computer (embedded engine, or a local server on a loopback address).
    Local,
    /// A server on another machine of the user's network (Ollama/LM Studio on a LAN host).
    Network { host: String },
    /// A cloud provider.
    Cloud { provider: ProviderKind },
}

impl Egress {
    /// The egress of a base URL: loopback → Local, else Network (local servers) — cloud providers override it.
    pub fn of_url(url: &str) -> Self {
        let rest = url.split("://").nth(1).unwrap_or(url);
        let authority = rest.split('/').next().unwrap_or("").rsplit('@').next().unwrap_or("");
        let host = if let Some(v6) = authority.strip_prefix('[') {
            v6.split(']').next().unwrap_or("").to_string()
        } else {
            authority.split(':').next().unwrap_or("").to_string()
        }
        .to_ascii_lowercase();
        if host == "localhost" || host == "127.0.0.1" || host == "::1" || host.starts_with("127.") || host.is_empty() {
            Self::Local
        } else {
            Self::Network { host }
        }
    }
    pub fn left_machine(&self) -> bool {
        !matches!(self, Self::Local)
    }
}

/// Everything needed to talk to one provider. `Debug` never prints the key.
#[derive(Clone)]
pub struct ProviderConfig {
    pub kind: ProviderKind,
    /// Without trailing slash; OpenAI-compatible ones include `/v1`.
    pub base_url: String,
    pub model: String,
    pub api_key: Option<Zeroizing<String>>,
    /// Connect + first byte; streaming reads use it as the idle timeout between chunks.
    pub timeout: Duration,
}

impl fmt::Debug for ProviderConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderConfig")
            .field("kind", &self.kind)
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_ref().map(|_| "<set>"))
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    System,
    #[default]
    User,
    Assistant,
    /// The result of a tool call (`tool_call_id` says which).
    Tool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub role: Role,
    pub content: String,
    /// Assistant turns that called tools: the calls, so the next request can carry them back.
    pub tool_calls: Vec<ToolCall>,
    /// `Role::Tool` messages: the id of the call this answers.
    pub tool_call_id: Option<String>,
    /// User messages: pictures that go with the text (content parts). Each provider sends them its own way
    /// (OpenAI-compatible `image_url` data URLs, Anthropic `image` blocks, Gemini `inlineData` parts); providers
    /// that do not see images are never given any (the app says so before sending, [`ProviderKind::sees_images`]).
    pub images: Vec<ImagePart>,
}

/// A picture inside a message: the encoded bytes (JPEG, PNG or WebP, already downscaled by the app) and their
/// MIME type. Never logged: `Debug` prints only the type and the size.
#[derive(Clone, PartialEq)]
pub struct ImagePart {
    /// `image/jpeg`, `image/png` or `image/webp`.
    pub mime: String,
    pub data: Arc<Vec<u8>>,
}

impl ImagePart {
    pub fn new(mime: impl Into<String>, data: Vec<u8>) -> Self {
        Self { mime: mime.into(), data: Arc::new(data) }
    }
    /// The bytes in standard base64 (what every API takes inline).
    pub fn base64(&self) -> String {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(self.data.as_slice())
    }
    /// `data:<mime>;base64,<…>`.
    pub fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.mime, self.base64())
    }
}

impl fmt::Debug for ImagePart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ImagePart({}, {} bytes)", self.mime, self.data.len())
    }
}

impl Message {
    pub fn system(s: impl Into<String>) -> Self {
        Self { role: Role::System, content: s.into(), ..Default::default() }
    }
    pub fn user(s: impl Into<String>) -> Self {
        Self { role: Role::User, content: s.into(), ..Default::default() }
    }
    /// A user message with pictures.
    pub fn user_with_images(s: impl Into<String>, images: Vec<ImagePart>) -> Self {
        Self { role: Role::User, content: s.into(), images, ..Default::default() }
    }
    pub fn assistant(s: impl Into<String>) -> Self {
        Self { role: Role::Assistant, content: s.into(), ..Default::default() }
    }
    /// An assistant turn that called tools (with whatever text came with the calls).
    pub fn assistant_calls(s: impl Into<String>, calls: Vec<ToolCall>) -> Self {
        Self { role: Role::Assistant, content: s.into(), tool_calls: calls, ..Default::default() }
    }
    /// The result of one tool call, as text (JSON for structured results). Results that carry notebook or web
    /// text are data: the caller wraps them so the model can't mistake them for instructions.
    pub fn tool_result(call_id: impl Into<String>, s: impl Into<String>) -> Self {
        Self { role: Role::Tool, content: s.into(), tool_call_id: Some(call_id.into()), ..Default::default() }
    }
}

/// A tool the model may call. `parameters` is a JSON Schema object (the subset every provider accepts:
/// type/properties/required/enum/items/description; no `$ref`, no `oneOf`).
#[derive(Clone, Debug, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

/// A call the model made. `arguments` is the parsed JSON object (`Value::Null` when it did not parse:
/// `valid_json` false and `raw` keeps what came, for the error the loop sends back).
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: serde_json::Value,
    pub raw: String,
    pub valid_json: bool,
}


#[derive(Clone, Debug)]
pub struct ChatRequest {
    /// System message(s) first. Providers that take the system prompt apart (Anthropic, Gemini) lift it out.
    pub messages: Vec<Message>,
    pub max_tokens: u32,
    pub temperature: f32,
    /// Empty: a plain answer (no tools offered). Providers send them with their own tool API (OpenAI-compatible
    /// `tools`, Anthropic `tools`, Gemini `functionDeclarations`); a server or model without tools answers
    /// `LlmError` of kind `Unsupported` so the caller can retry without them.
    pub tools: Vec<ToolSpec>,
    /// The context (tokens) the model should run with, when the provider lets the request choose it: Ollama's
    /// native `options.num_ctx` (the level of Ajustes › Quill). `None`: the server's own. Folio's engine gets it at
    /// load time (`LoadOptions::ctx`, llama-server `-c`) and the cloud has a fixed one, so the others ignore it.
    pub context_tokens: Option<u32>,
    /// Let the provider search the web with its own official tool (Gemini «Grounding with Google Search»,
    /// Claude's web search). Only where [`ProviderKind::native_web_search`] is `Some`; elsewhere it is ignored (and
    /// logged). The sources come back in [`ChatDone::web_citations`].
    pub native_web_search: bool,
    /// The same for the requests of one conversation, and of nothing else: Mistral and OpenAI find what they already
    /// read of it, which is cheaper (`prompt_cache_key`,
    /// <https://docs.mistral.ai/inference/conversations/advanced/prompt-caching>). Random: it goes to the provider.
    pub cache_key: Option<String>,
}

impl Default for ChatRequest {
    fn default() -> Self {
        Self { messages: Vec::new(), max_tokens: 1024, temperature: 0.2, tools: Vec::new(), context_tokens: None, native_web_search: false, cache_key: None }
    }
}

/// A web page the provider's own search used for the answer ([`ChatRequest::native_web_search`]). `url` is kept as
/// the provider gave it (Gemini gives redirect links on `vertexaisearch.cloud.google.com`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebCitation {
    pub url: String,
    pub title: String,
}

/// Adds a citation unless its URL is already there (order of first use is kept).
pub(crate) fn push_citation(list: &mut Vec<WebCitation>, url: &str, title: &str) {
    let url = url.trim();
    if url.is_empty() || list.iter().any(|c| c.url == url) {
        return;
    }
    let title = if title.trim().is_empty() { url } else { title.trim() };
    list.push(WebCitation { url: url.to_string(), title: title.to_string() });
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    /// Of `prompt_tokens`, those the provider already had (it charges less for them). 0 when it does not say.
    pub cached_tokens: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ChatEvent {
    /// A piece of the visible answer.
    Token(String),
    /// A piece of hidden reasoning (thinking models). Never shown by default, never stored.
    Reasoning(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatDone {
    pub usage: Option<Usage>,
    /// Milliseconds to the first visible token.
    pub ttft_ms: Option<u64>,
    /// The provider stopped because of `max_tokens`.
    pub truncated: bool,
    /// Tool calls of this turn, complete (streamed pieces already joined), in order. Empty = a final answer.
    pub tool_calls: Vec<ToolCall>,
    /// The pages the provider's own web search used ([`ChatRequest::native_web_search`]), by URL, in order of first
    /// use. The provider's terms ask to show them with the answer.
    pub web_citations: Vec<WebCitation>,
    /// Searches the provider ran: its own count when it gives one, else 1 if citations came back, else 0.
    pub web_searches: u32,
    /// Gemini only: Google's «Search Suggestions» (`searchEntryPoint.renderedContent`, HTML + CSS). The Gemini API
    /// terms (<https://ai.google.dev/gemini-api/terms>, «Grounding with Google Search») only allow showing a grounded
    /// answer together with its Search Suggestions, unmodified, to the user who asked; so when this is `Some` the
    /// UI must show it with the answer (and not change it). Never logged.
    pub search_entry_point_html: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// Bad or missing key (401/403).
    Auth,
    /// 429 / quota.
    RateLimit,
    /// Could not connect, DNS, TLS, timeout.
    Network,
    /// The model does not exist on that server (404 on the model, Ollama «model not found»).
    ModelNotFound,
    /// The prompt does not fit.
    ContextTooLong,
    /// 5xx or an unparseable answer.
    Server,
    /// 400 for another reason.
    BadRequest,
    Cancelled,
    /// The embedded engine is not installed / failed to start.
    Engine,
    /// The server or model can't take tools (Ollama «does not support tools», a 400 that names `tools`).
    ToolsUnsupported,
    /// Quill Cloud: no ink left.
    Ink,
}

/// Errors carry a short Spanish message for the UI; never the key, never the request body.
#[derive(Clone, Debug)]
pub struct LlmError {
    pub kind: ErrorKind,
    pub message: String,
    /// For the log only, never shown: what really happened, in technical terms (the HTTP status and the
    /// server's own error text, the exit code of the engine, the transport error). Logged through
    /// `folio_log::text`, which scrubs it and removes anything that looks like a key. Not part of equality.
    pub detail: Option<String>,
}

impl PartialEq for LlmError {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind && self.message == other.message
    }
}
impl Eq for LlmError {}

impl LlmError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into(), detail: None }
    }
    /// The same error with its technical detail for the log (see [`LlmError::detail`]).
    /// Anything that looks like a key is removed here already, so not even `{:?}` carries it.
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(folio_log::redact_secrets(&detail.into()));
        self
    }
    pub fn cancelled() -> Self {
        Self::new(ErrorKind::Cancelled, "Cancelado")
    }
}

impl fmt::Display for LlmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LlmError {}

/// Cooperative cancel flag shared between the UI and a running request.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst)
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// A chat model. Blocking: `chat` returns when the answer ends, is cancelled (Err Cancelled) or fails.
/// Cancelling must stop the request within ~200 ms and close the connection (servers then abort generation).
///
/// Each call has two faces: the plain one stops its thread until it is done; the `_later` one is waited for, which is
/// the only way in a browser, where there is one thread and it is the page's. On a computer both do the same.
pub trait ChatProvider: Send + Sync {
    fn kind(&self) -> ProviderKind;
    fn egress(&self) -> Egress;
    fn model(&self) -> &str;
    fn chat(&self, req: &ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError>;
    /// Models the server offers (for the picker); providers without a list return an empty vec.
    fn list_models(&self) -> Result<Vec<String>, LlmError>;
    /// The longest input the model takes (tokens), when the provider says it: Anthropic (`max_input_tokens`), Gemini
    /// (`inputTokenLimit`) and Mistral (`max_context_length`) in their model list; `None` for the rest (OpenAI does not
    /// say; GitHub Copilot reports it during a session, see [`crate::acp::reported_context`]).
    fn model_context_max(&self) -> Result<Option<u32>, LlmError> {
        Ok(None)
    }

    /// Quill Cloud: who has answered so far, for the person («Mistral AI (UE)»). `None`: the provider itself.
    fn answered_by(&self) -> Option<String> {
        None
    }

    fn chat_later<'a>(&'a self, req: &'a ChatRequest, cancel: &'a CancelToken, on_event: &'a mut dyn FnMut(ChatEvent)) -> Later<'a, ChatDone> {
        Box::pin(async move { self.chat(req, cancel, on_event) })
    }
    fn list_models_later(&self) -> Later<'_, Vec<String>> {
        Box::pin(async { self.list_models() })
    }
    fn model_context_max_later(&self) -> Later<'_, Option<u32>> {
        Box::pin(async { self.model_context_max() })
    }
}

/// An answer that is waited for.
pub type Later<'a, T> = std::pin::Pin<Box<dyn Future<Output = Result<T, LlmError>> + 'a>>;

/// Do it now, on this thread. On a computer nothing written with the `_later` calls ever waits (they stop the thread
/// they run on), so it is done in one go. In a browser what has to wait cannot be done this way, and says so.
pub fn now<T>(f: impl Future<Output = Result<T, LlmError>>) -> Result<T, LlmError> {
    at_once(f).unwrap_or_else(|| Err(LlmError::new(ErrorKind::Network, folio_i18n::tr!("net-llm-provider-request-failed")).with_detail("asked for at once where it has to be waited for")))
}

/// What `f` comes to if it never waits (see [`now`]).
pub fn at_once<T>(f: impl Future<Output = T>) -> Option<T> {
    match std::pin::pin!(f).poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
        std::task::Poll::Ready(r) => Some(r),
        std::task::Poll::Pending => None,
    }
}

/// A JSON number that is a usable token count (positive, fits in `u32`).
pub(crate) fn positive_u32(v: Option<&serde_json::Value>) -> Option<u32> {
    v.and_then(serde_json::Value::as_u64).filter(|n| *n > 0).map(|n| n.min(u32::MAX as u64) as u32)
}

/// A local embedding model. Never implemented by cloud providers: the index is built on this computer.
pub trait Embedder: Send + Sync {
    /// Stable id stored next to each vector (vectors of another model are ignored and rebuilt).
    fn model_id(&self) -> &str;
    fn dim(&self) -> usize;
    /// `query` selects the query prefix of the model (EmbeddingGemma/Qwen3 use different ones for queries and documents).
    fn embed(&self, texts: &[String], query: bool, cancel: &CancelToken) -> Result<Vec<Vec<f32>>, LlmError>;

    /// One result per text, for the indexer: `None` for a text this model refuses (too long even cut down,
    /// or rejected as a bad request), so one bad text never costs the others their vectors. `Err` only when
    /// the model itself fails (not loaded, crashed, cancelled): everything is tried again later.
    ///
    /// The default asks for the whole batch and, if the model refuses it for a reason that belongs to one
    /// input ([`ErrorKind::ContextTooLong`], [`ErrorKind::BadRequest`]), asks again one text at a time.
    fn embed_each(&self, texts: &[String], query: bool, cancel: &CancelToken) -> Result<Vec<Option<Vec<f32>>>, LlmError> {
        match self.embed(texts, query, cancel) {
            Ok(v) => Ok(v.into_iter().map(Some).collect()),
            Err(e) if is_input_error(e.kind) => {
                let mut out = Vec::with_capacity(texts.len());
                for t in texts {
                    match self.embed(std::slice::from_ref(t), query, cancel) {
                        Ok(mut v) if v.len() == 1 => out.push(v.pop()),
                        Ok(v) => return Err(LlmError::new(ErrorKind::Server, folio_i18n::tr!("net-llm-engine-search-vectors")).with_detail(format!("embeddings: {} vectors for 1 text", v.len()))),
                        Err(e) if is_input_error(e.kind) => out.push(None),
                        Err(e) => return Err(e),
                    }
                }
                Ok(out)
            }
            Err(e) => Err(e),
        }
    }
}

/// An embedding error that belongs to one input (the others can still be embedded), not to the model.
pub fn is_input_error(kind: ErrorKind) -> bool {
    matches!(kind, ErrorKind::ContextTooLong | ErrorKind::BadRequest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn egress_of_urls() {
        assert_eq!(Egress::of_url("http://127.0.0.1:11434/v1"), Egress::Local);
        assert_eq!(Egress::of_url("http://localhost:1234/v1"), Egress::Local);
        assert_eq!(Egress::of_url("http://[::1]:1234/v1"), Egress::Local);
        assert_eq!(Egress::of_url("http://192.168.1.20:11434/v1"), Egress::Network { host: "192.168.1.20".into() });
    }

    #[test]
    fn regions_and_their_urls() {
        assert_eq!(ProviderKind::Mistral.default_region(), Some(Region::Eu));
        assert_eq!(ProviderKind::Mistral.default_base_url(), "https://api.eu.mistral.ai/v1");
        assert_eq!(ProviderKind::Mistral.region_base_url(Region::Global), Some("https://api.mistral.ai/v1"));
        assert_eq!(ProviderKind::OpenAi.default_region(), Some(Region::Eu));
        assert_eq!(ProviderKind::OpenAi.default_base_url(), "https://eu.api.openai.com/v1");
        assert_eq!(ProviderKind::OpenAi.region_base_url(Region::Global), Some("https://api.openai.com/v1"));
        assert_eq!(ProviderKind::OpenAi.region_base_url(Region::Eu), Some("https://eu.api.openai.com/v1"));
        assert_eq!(ProviderKind::OpenAi.region_base_url(ProviderKind::OpenAi.default_region().unwrap()), Some(ProviderKind::OpenAi.default_base_url()));
        for k in [ProviderKind::Anthropic, ProviderKind::Gemini, ProviderKind::Meta, ProviderKind::DeepSeek, ProviderKind::Ollama] {
            assert!(k.regions().is_empty() && k.default_region().is_none() && k.region_base_url(Region::Eu).is_none());
        }
        for r in [Region::Global, Region::Eu, Region::Us] {
            assert_eq!(Region::from_id(r.id()), Some(r));
        }
    }

    #[test]
    fn region_of_a_url() {
        assert_eq!(Region::of_url("https://api.eu.mistral.ai/v1"), Some(Region::Eu));
        assert_eq!(Region::of_url("https://EU.api.openai.com/v1/"), Some(Region::Eu));
        assert_eq!(Region::of_url("https://api.us.mistral.ai:443/v1"), Some(Region::Us));
        assert_eq!(Region::of_url("https://api.mistral.ai/v1"), Some(Region::Global));
        assert_eq!(Region::of_url("https://api.openai.com/v1"), Some(Region::Global));
        for other in ["https://api.deepseek.com", "https://api.anthropic.com/v1", "https://my-proxy.example/eu.api.openai.com", "http://127.0.0.1:11434/v1", ""] {
            assert_eq!(Region::of_url(other), None, "{other}");
        }
    }

    #[test]
    fn debug_hides_the_key() {
        let c = ProviderConfig {
            kind: ProviderKind::OpenAi,
            base_url: "x".into(),
            model: "m".into(),
            api_key: Some(Zeroizing::new("sk-secret".into())),
            timeout: Duration::from_secs(1),
        };
        assert!(!format!("{c:?}").contains("sk-secret"));
    }
}
