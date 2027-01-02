//! The one place the app calls into `folio-quill`, `folio-llm` and the store's `quill_*` tables. Everything
//! here is blocking: it runs on Quill's own threads or on the background executor, never on the UI thread.
//! The notebook is opened for short reads; writes of conversations go through the notebook's writer.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use web_time::{Duration, Instant};

use anyhow::{Result, anyhow};
use folio_i18n::tr;
use folio_llm::{CancelToken, ChatProvider, Egress, Embedder, ErrorKind, LlmError, ProviderConfig, ProviderKind};
use folio_quill::retrieve::VectorCache;
use folio_quill::{Answer, Citation, OpenPage, Source, Turn};
use folio_store::{QuillConversation, QuillNewMessage, Store};
use futures::channel::mpsc::UnboundedSender;
use serde_json::{Map, Value, json};

use super::engine_glue::EngineHandle;
use super::prefs::QuillPrefs;
use super::service::{Sent, TurnState, UiTurn};
use crate::opener::open_reader;
use crate::writer::WriterHandle;

const WAIT: Duration = Duration::from_secs(20);

// -- providers ------------------------------------------------------------------------------------

/// What is needed to build the provider on a background thread (the key is read there, from the keyring).
#[derive(Clone, Debug)]
pub struct ProviderSetup {
    pub kind: ProviderKind,
    pub base_url: String,
    pub model: String,
    /// Whose key (the connection's keyring entry).
    pub key: super::keys::KeyRef,
    /// The context level chosen for the connection (Folio's engine: llama-server `-c`; Ollama: `options.num_ctx`).
    /// `None`: the default (see `context::context_tokens`).
    pub context: Option<u32>,
    /// Quill Cloud: only the European Union, and who may be asked ([`folio_quill::cloud::needed`]).
    pub cloud: (bool, Vec<String>),
}

/// What [`ProviderSetup::cloud`] is with these preferences.
pub fn cloud_of(p: &QuillPrefs, kind: ProviderKind) -> (bool, Vec<String>) {
    let given = if kind == ProviderKind::Cloud { p.consent.iter().filter(|c| folio_quill::cloud::is_permission(c)).cloned().collect() } else { Vec::new() };
    (p.cloud_eu, given)
}

impl ProviderSetup {
    /// `None` with no provider chosen (Quill then shows its set-up state). The fake provider only with
    /// `fake_ok` (debug builds with `FOLIO_QUILL_FAKE`).
    pub fn from_prefs(p: &QuillPrefs) -> Option<Self> {
        Self::resolve(p, super::service::fake_mode())
    }

    /// What `task` uses (Ajustes › Quill › «Qué usa cada cosa»). `None`: switched off or nothing configured.
    pub fn for_task(p: &QuillPrefs, task: super::prefs::Task) -> Option<Self> {
        if p.task_is_chat(task) {
            return Self::from_prefs(p).filter(|_| task == super::prefs::Task::Chat || p.configured());
        }
        let (c, model) = p.task_target(task)?;
        Self::of_connection(p, &c, &model, super::service::fake_mode())
    }

    /// `model` of the connection `c`.
    pub fn of_connection(p: &QuillPrefs, c: &super::prefs::Connection, model: &str, fake_ok: bool) -> Option<Self> {
        let kind = c.kind;
        if kind == ProviderKind::Fake && !fake_ok {
            return None;
        }
        let model = if kind == ProviderKind::Fake && model.is_empty() { fake_model() } else { model.to_string() };
        let key = super::keys::KeyRef::of(c);
        let context = if super::context::has_levels(kind) || kind == ProviderKind::Fake { super::context::chosen_level(p, &c.id) } else { None };
        Some(Self { kind, base_url: c.base_url(), model, key, context, cloud: cloud_of(p, kind) })
    }

    /// The active connection and model.
    pub fn resolve(p: &QuillPrefs, fake_ok: bool) -> Option<Self> {
        let kind = p.provider.filter(|k| *k != ProviderKind::Fake || fake_ok)?;
        let model = if kind == ProviderKind::Fake && p.model_for(kind).is_empty() { fake_model() } else { p.model_for(kind) };
        let key = match p.active_connection().filter(|c| c.kind == kind) {
            Some(c) => super::keys::KeyRef::of(&c),
            // (Preferences built by hand in tests: the provider's old entry.)
            None => super::keys::KeyRef { id: String::new(), kind, legacy: true },
        };
        let context = if super::context::has_levels(kind) || kind == ProviderKind::Fake { super::context::chosen_level(p, &key.id) } else { None };
        Some(Self { kind, base_url: p.base_url_for(kind), model, key, context, cloud: cloud_of(p, kind) })
    }
}

/// Timeout of a request: local models may take long to produce the first token on a CPU.
fn timeout_for(kind: ProviderKind) -> Duration {
    match kind {
        ProviderKind::Embedded | ProviderKind::Ollama | ProviderKind::LmStudio => Duration::from_secs(180),
        // an agent: it may think a while between two pieces of the answer
        ProviderKind::Copilot => Duration::from_secs(120),
        _ => Duration::from_secs(60),
    }
}

/// The model the fake provider plays (debug: `FOLIO_QUILL_FAKE_MODEL`, see `folio_llm::fake`).
fn fake_model() -> String {
    super::service::debug_env("FOLIO_QUILL_FAKE_MODEL").unwrap_or_else(|| "fake".into())
}

/// Test hook (debug, fake provider only): `FOLIO_QUILL_FAKE_MODELS=<file>` gives the fake's script per question,
/// one line per question asked in this run (the last line repeats), so one session can try several tools.
pub fn fake_model_for_question(kind: ProviderKind) -> Option<String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    if kind != ProviderKind::Fake {
        return None;
    }
    let file = super::service::debug_env("FOLIO_QUILL_FAKE_MODELS")?;
    let text = folio_store::fs::read_to_string(file).ok()?;
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let n = ASKED.fetch_add(1, Ordering::Relaxed);
    lines.get(n.min(lines.len().checked_sub(1)?)).map(|l| l.to_string())
}

/// Build the provider of `setup`: reads the key (keyring), starts the embedded engine if needed. Every request it
/// makes is counted for the connection (`usage::Counting`).
pub fn make_provider(setup: &ProviderSetup, engine: &EngineHandle, cancel: &CancelToken, step: &mut dyn FnMut(&str)) -> Result<Box<dyn ChatProvider>, LlmError> {
    make_provider_uncounted(setup, engine, cancel, step).map(|p| super::usage::Counting::wrap(p, &setup.key.id, &setup.base_url))
}

fn make_provider_uncounted(setup: &ProviderSetup, engine: &EngineHandle, cancel: &CancelToken, step: &mut dyn FnMut(&str)) -> Result<Box<dyn ChatProvider>, LlmError> {
    let kind = setup.kind;
    if kind == ProviderKind::Fake {
        // Never in release builds, whatever the preferences say.
        if !super::service::fake_mode() {
            return Err(LlmError::new(ErrorKind::ModelNotFound, tr!("quillset-service-no-provider")).with_detail("fake provider chosen outside tests"));
        }
        return Ok(fake_provider(&setup.model));
    }
    if setup.model.trim().is_empty() {
        crate::diag::warn("quill: no model chosen", &[("provider", kind.id().into())]);
        return Err(LlmError::new(ErrorKind::ModelNotFound, tr!("quillset-backend-no-model")).with_detail(format!("provider {} with no model in the preferences", kind.id())));
    }
    if kind == ProviderKind::Cloud {
        return Ok(Box::new(folio_quill::cloud::Cloud::new(&setup.model, setup.cloud.0, &setup.cloud.1)));
    }
    if kind == ProviderKind::Embedded {
        return engine.chat_provider(&setup.model, super::context::context_tokens(setup) as u32, cancel, step);
    }
    remote_provider(setup)
}

/// The provider of a connection that is not Folio's engine nor the fake one (blocking: reads the keyring), with its
/// use counted. For a request outside a question, like «Comprobar de nuevo» of Gemini's search in Ajustes.
pub fn counted_remote_provider(setup: &ProviderSetup) -> Result<Box<dyn ChatProvider>, LlmError> {
    if matches!(setup.kind, ProviderKind::Embedded | ProviderKind::Fake) || setup.model.trim().is_empty() {
        return Err(LlmError::new(ErrorKind::ModelNotFound, tr!("quillset-backend-no-model")).with_detail("not a remote connection with a model"));
    }
    remote_provider(setup).map(|p| super::usage::Counting::wrap(p, &setup.key.id, &setup.base_url))
}

fn remote_provider(setup: &ProviderSetup) -> Result<Box<dyn ChatProvider>, LlmError> {
    let kind = setup.kind;
    let mut cfg = ProviderConfig { kind, base_url: test_wire_url(&setup.base_url), model: setup.model.clone(), api_key: None, timeout: timeout_for(kind) };
    if kind.needs_key() {
        match super::keys::load(&setup.key) {
            Some(k) => cfg.api_key = Some(k),
            None => {
                crate::diag::warn("quill: missing provider key", &[("provider", kind.id().into()), ("model", crate::diag::text(&setup.model))]);
                return Err(LlmError::new(ErrorKind::Auth, tr!("quillset-backend-missing-key", name = kind.label())).with_detail("no key in the keyring (or unreadable)"));
            }
        }
    }
    let provider = folio_llm::provider_for(cfg);
    if kind == ProviderKind::Ollama {
        // every request of this connection (answers, learning, summaries) runs with its level: Ollama reloads the model
        // when `num_ctx` changes, so they must all agree
        return Ok(Box::new(WithContext { inner: provider, context: super::context::context_tokens(setup) as u32 }));
    }
    Ok(provider)
}

/// A provider whose requests carry the connection's context (`ChatRequest::context_tokens`, Ollama's `num_ctx`).
struct WithContext {
    inner: Box<dyn ChatProvider>,
    context: u32,
}

impl ChatProvider for WithContext {
    fn kind(&self) -> ProviderKind {
        self.inner.kind()
    }
    fn egress(&self) -> Egress {
        self.inner.egress()
    }
    fn model(&self) -> &str {
        self.inner.model()
    }
    fn chat(&self, req: &folio_llm::ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(folio_llm::ChatEvent)) -> Result<folio_llm::ChatDone, LlmError> {
        folio_llm::now(self.chat_later(req, cancel, on_event))
    }
    fn chat_later<'a>(&'a self, req: &'a folio_llm::ChatRequest, cancel: &'a CancelToken, on_event: &'a mut dyn FnMut(folio_llm::ChatEvent)) -> folio_llm::Later<'a, folio_llm::ChatDone> {
        Box::pin(async move {
            let mut req = req.clone();
            req.context_tokens = Some(self.context);
            self.inner.chat_later(&req, cancel, on_event).await
        })
    }
    fn list_models_later(&self) -> folio_llm::Later<'_, Vec<String>> {
        self.inner.list_models_later()
    }
    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        self.inner.list_models()
    }
}

/// Test hook (debug builds only): with `FOLIO_QUILL_TEST_SERVER=http://127.0.0.1:<port>`, a cloud address
/// `https://<host>/<path>` is sent to `<server>/<host>/<path>` instead, so the set-up flow (regions, «Avanzado», the
/// model picker, a refused key) can be tried against a local stand-in without touching any real service. The rest of
/// the app (egress line, consent, saved preferences) still sees the real address.
pub(crate) fn test_wire_url(url: &str) -> String {
    // (a GitHub host for Copilot is not an API address: never rewritten; see `folio_llm::acp`)
    if url.ends_with(".ghe.com") {
        return url.to_string();
    }
    match (super::service::debug_env("FOLIO_QUILL_TEST_SERVER"), url.strip_prefix("https://")) {
        (Some(server), Some(rest)) => format!("{}/{rest}", server.trim_end_matches('/')),
        _ => url.to_string(),
    }
}

/// Test hooks of the fake provider (debug builds): `FOLIO_QUILL_FAKE_DELAY_MS` between tokens (default 40)
/// and `FOLIO_QUILL_FAKE_AS=openai|anthropic|gemini|ollama` to play a provider of that kind (its consent
/// sheet and its «salió del equipo» line), still with no network.
fn fake_provider(model: &str) -> Box<dyn ChatProvider> {
    let delay = super::service::debug_env("FOLIO_QUILL_FAKE_DELAY_MS").and_then(|v| v.parse().ok()).unwrap_or(40);
    let cfg = ProviderConfig { kind: ProviderKind::Fake, base_url: String::new(), model: model.to_string(), api_key: None, timeout: Duration::from_secs(5) };
    let inner = folio_llm::FakeProvider::from_config(&cfg).with_delay(Duration::from_millis(delay));
    Box::new(Posing { inner, kind: fake_as() })
}


pub fn fake_as() -> Option<ProviderKind> {
    if !super::service::fake_mode() {
        return None;
    }
    super::service::debug_env("FOLIO_QUILL_FAKE_AS").and_then(|k| ProviderKind::from_id(&k)).filter(|k| *k != ProviderKind::Fake)
}

/// The fake provider, maybe wearing another provider's name (debug test mode only).
struct Posing {
    inner: folio_llm::FakeProvider,
    kind: Option<ProviderKind>,
}

impl ChatProvider for Posing {
    fn kind(&self) -> ProviderKind {
        self.kind.unwrap_or(ProviderKind::Fake)
    }
    fn egress(&self) -> Egress {
        match self.kind {
            Some(k) if super::service::needs_consent(k) => Egress::Cloud { provider: k },
            Some(_) => Egress::Local,
            None => self.inner.egress(),
        }
    }
    fn model(&self) -> &str {
        self.inner.model()
    }
    fn chat(&self, req: &folio_llm::ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(folio_llm::ChatEvent)) -> Result<folio_llm::ChatDone, LlmError> {
        self.inner.chat(req, cancel, on_event)
    }
    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        self.inner.list_models()
    }
}

/// The models a server or provider offers (for the pickers). In a [`crate::threads::job`].
pub async fn list_models(kind: ProviderKind, base_url: &str, key: Option<&str>) -> Result<Vec<String>, LlmError> {
    if kind == ProviderKind::Fake {
        return if super::service::fake_mode() { Ok(fake_models()) } else { Err(LlmError::new(ErrorKind::ModelNotFound, tr!("quillset-backend-no-such-provider"))) };
    }
    let cfg = ProviderConfig {
        kind,
        base_url: test_wire_url(base_url),
        model: String::new(),
        api_key: key.map(|k| zeroize::Zeroizing::new(k.to_string())),
        // Copilot starts its CLI (and a session) to answer
        timeout: Duration::from_secs(if kind == ProviderKind::Copilot { 30 } else { 8 }),
    };
    let mut list = folio_llm::provider_for(cfg).list_models_later().await?; // the provider logs the request and its failure
    list.sort();
    list.dedup();
    Ok(list)
}

pub fn fake_models() -> Vec<String> {
    ["fake", "fake-slow", "fake-truncated", "fake-error-auth", "fake-error-network", "fake-error-model", "fake-error-engine", "fake-error-server", "fake-error-ratelimit"]
        .into_iter()
        .map(String::from)
        .collect()
}

/// A tiny request that proves the provider answers (the set-up flow's «Probar»). Sends nothing of the notebook.
pub async fn test_provider(setup: &ProviderSetup, engine: &EngineHandle, step: &mut dyn FnMut(&str)) -> Result<String, LlmError> {
    let cancel = CancelToken::new();
    let provider = make_provider(setup, engine, &cancel, step)?;
    step(&tr!("quillset-backend-waiting"));
    let req = folio_llm::ChatRequest {
        messages: vec![folio_llm::Message::system("Answer with a single word."), folio_llm::Message::user(tr!("quillset-backend-test-user"))],
        max_tokens: 16,
        temperature: 0.0,
        ..Default::default()
    };
    let t0 = Instant::now();
    let mut text = String::new();
    provider
        .chat_later(&req, &cancel, &mut |ev| {
            if let folio_llm::ChatEvent::Token(t) = ev {
                text.push_str(&t);
            }
        })
        .await?;
    let ms = t0.elapsed().as_millis();
    let said = text.trim().chars().take(40).collect::<String>();
    Ok(if said.is_empty() {
        tr!("quillset-backend-test-ok-empty", ms = ms as i64)
    } else {
        tr!("quillset-backend-test-ok", secs = folio_i18n::decimal(ms as f64 / 1000., 1), said = said.as_str())
    })
}

// -- asking ---------------------------------------------------------------------------------------

/// Retrieve the passages for `question`. The notebook is open only during the query.
/// The question is embedded first (local model, nothing locked), then the notebook is opened for the
/// search; the vectors are kept in memory per notebook (`cache`). The budget follows the model's context.
#[allow(clippy::too_many_arguments)]
pub fn retrieve(
    db: &Path,
    embedder: Option<&dyn Embedder>,
    others: &[folio_quill::wide::Other],
    cache: &Mutex<VectorCache>,
    question: &str,
    open: Option<&OpenPage>,
    attached: &[OpenPage],
    setup: &ProviderSetup,
    cancel: &CancelToken,
) -> Result<Vec<Source>, LlmError> {
    let qv = match embedder {
        Some(e) => match folio_quill::retrieve::query_vector(e, question, cancel) {
            Ok(v) => Some(v),
            Err(e) if e.kind == ErrorKind::Cancelled => return Err(e),
            // Meaning search unavailable: words only.
            Err(e) => {
                crate::diag::warn("quill: semantic search unavailable, keywords only", &[("kind", "embeddings".into()), ("detail", crate::diag::text(e.detail.as_deref().unwrap_or(&e.message)))]);
                None
            }
        },
        None => None,
    };
    let store = open_reader(db).map_err(|e| {
        crate::diag::warn("quill: could not open notebook to search", &[("error", crate::diag::err(&e))]);
        LlmError::new(ErrorKind::Server, tr!("quillset-backend-read-failed"))
    })?;
    let opts = folio_quill::retrieve::RetrieveOptions::for_context(context_tokens(setup));
    let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
    folio_quill::wide::retrieve(&store, others, qv.as_ref(), Some(&mut cache), question, open, attached, &opts, cancel).map_err(|e| match e.downcast::<LlmError>() {
        Ok(l) => l,
        Err(e) => {
            crate::diag::warn("quill: source retrieval failed", &[("error", crate::diag::err(&e))]);
            LlmError::new(ErrorKind::Server, tr!("quillset-backend-search-failed"))
        }
    })
}

/// The context the model is used with (tokens): see `context::context_tokens` (levels, what LM Studio loaded,
/// 32K for cloud models).
pub fn context_tokens(setup: &ProviderSetup) -> usize {
    super::context::context_tokens(setup)
}

/// What the question's thread needs to build its tool host (host.rs).
pub struct HostSetup {
    pub writer: WriterHandle,
    /// The stored conversation (`None`: new or temporary).
    pub conversation_id: Option<String>,
    /// Temporary chat: no memory; same permissions.
    pub temporary: bool,
    /// The user's own instructions.
    pub own: String,
    pub rules: std::collections::HashMap<folio_quill::tools::Action, folio_quill::tools::Rule>,
    pub appearance: folio_quill::tools::AppearanceChange,
    /// Other apps' MCP servers enabled for Quill (`ext_mcp.rs`): their tools are offered with Quill's own.
    pub external: super::ext_mcp::ExtPrefs,
    /// GitHub Copilot with «Dejar que Copilot use herramientas»: Quill's own tools go to it through the question's
    /// bridge (`copilot_bridge.rs`, Quill's chat rules; it does not need «Conectar otras apps»), and the external
    /// servers enabled for Quill go to Copilot directly.
    pub copilot_tools: bool,
    /// Ajustes › Quill › Web: `buscar_web` / `leer_web` for Quill's own loop (`web_tools.rs`).
    pub web: super::web_tools::WebPrefs,
    /// It asks before the web, even if it is allowed ([`super::host::WebHow::first`]).
    pub wary: bool,
    /// The city of the questions: only its name (that of «El tiempo» in Inicio).
    pub city: Option<String>,
    /// Somebody can draw: `create_image` is offered.
    pub pictures: bool,
    /// Ajustes › Quill › Permisos › «Usar herramientas».
    pub tools: bool,
    /// What the conversation already read that cannot give orders ([`super::service::Chat::taint`]).
    pub taint: folio_quill::tools::Taint,
    pub plan: super::plan_view::PlanTurn,
    /// Steps of the plan it carries out.
    pub plan_steps: usize,
    /// The other notebooks are asked too (`others.rs`), with these permissions.
    pub wide: Option<super::prefs::QuillPrefs>,
}

/// No tools here: GitHub Copilot with tools reaches Quill's through the bridge, not through `answer`'s loop.
pub struct NoTools;

impl folio_quill::agent::ToolHost for NoTools {
    fn call(&mut self, call: &folio_llm::ToolCall, _taint: folio_quill::tools::Taint) -> folio_quill::agent::ToolOutcome {
        folio_quill::agent::ToolOutcome::error(tr!("quillset-backend-tool-unavailable", name = call.name.as_str()))
    }
}

/// GitHub Copilot with tools: Quill's own through `folio` (the question's bridge; `None`: it could not start, so
/// Copilot gets only the external servers) and the external servers, each use asked through `tx` (blocking: reads the
/// keyring). The cards and tool rows go to the conversation like Quill's own.
pub fn copilot_with_tools(
    setup: &ProviderSetup,
    ext: &super::ext_mcp::ExtPrefs,
    folio: Option<super::copilot_bridge::BridgeLink>,
    read: folio_quill::tools::Taint,
    tx: futures::channel::mpsc::UnboundedSender<super::host::HostMsg>,
    cancel: CancelToken,
) -> Box<dyn ChatProvider> {
    use super::host::{ExtAsk, ExtPermAsk, Gate, HostMsg};
    use folio_llm::acp::{AcpToolEvent, AcpTools, CopilotAcp, PermissionAnswer};
    use folio_quill::agent::AgentEvent;
    let servers = super::ext_mcp::copilot_servers(ext);
    let mut values: Vec<serde_json::Value> = servers.iter().map(|s| s.value.clone()).collect();
    let mut available: Vec<String> = Vec::new();
    for s in &servers {
        if s.available.is_empty() {
            available.push(s.acp_name.clone());
        } else {
            available.extend(s.available.iter().cloned());
        }
    }
    const QUILL: &str = folio_quill::prompt::AGENT_SERVER;
    if let Some(link) = &folio {
        values.push(serde_json::json!({ "type": "http", "name": QUILL, "url": link.url, "headers": [{ "name": "Authorization", "value": format!("Bearer {}", link.token) }] }));
        available.push(QUILL.into());
    }
    // what the turn read (a meeting, another app's data): shared with Quill's tools, so either side's rules see it
    let (taint, pending, busy) = match &folio {
        Some(l) => (l.state.taint.clone(), Some(l.state.clone()), l.state.busy.clone()),
        None => (Arc::new(super::copilot_bridge::TurnTaint::default()), None, Arc::default()),
    };
    taint.add(read);
    // which Folio server each Copilot name is, and the rules as they change during the answer
    let by_name: std::collections::HashMap<String, super::ext_mcp::ExtServer> =
        servers.iter().filter_map(|s| Some((s.acp_name.clone(), ext.get(&s.server_id)?.clone()))).collect();
    let by_name = Arc::new(Mutex::new(by_name));
    let (bn, tn, txp, cancel_p) = (by_name.clone(), taint.clone(), tx.clone(), cancel.clone());
    let on_permission = Arc::new(move |a: &folio_llm::acp::PermissionAsk| -> Option<PermissionAnswer> {
        // Quill's own tools ask the user themselves (the chat's host: its rules and cards).
        if a.server.as_deref() == Some(QUILL) {
            return Some(PermissionAnswer::AllowOnce);
        }
        let Some(server) = a.server.as_ref().and_then(|n| bn.lock().unwrap_or_else(|e| e.into_inner()).get(n).cloned()) else {
            return Some(PermissionAnswer::Reject);
        };
        let tool = server.tools.iter().find(|t| t.name == a.tool).cloned().unwrap_or_else(|| super::ext_mcp::ExtTool {
            name: a.tool.clone(),
            title: None,
            description: String::new(),
            schema: serde_json::json!({}),
            read_only: false,
            destructive: false,
            enabled: true,
            rule: folio_quill::tools::Rule::Ask,
        });
        let target = super::ext_mcp::Target { server: server.clone(), tool: tool.clone() };
        let mut ask = ExtAsk::of(&target, &a.input);
        ask.via = Some("GitHub Copilot".into());
        let taint = tn.get();
        let send = |m: HostMsg| {
            let _ = txp.unbounded_send(m);
        };
        let call_id = a.tool_call_id.clone();
        let allowed = match super::host::gate_external(tool.rule, &tool.label(), &server.label(), taint) {
            Gate::Refuse(_) => {
                send(HostMsg::AutoExternal { call_id, ask, allowed: false });
                false
            }
            Gate::Apply(_) => {
                send(HostMsg::AutoExternal { call_id, ask, allowed: true });
                true
            }
            Gate::Ask { can_always, tainted } => {
                let (reply, rx) = crate::threads::channel();
                let from = super::host::TaintFrom::of(taint);
                send(HostMsg::AskExternal(ExtPermAsk { call_id, ask, tainted, from, can_always, reply }));
                let d = loop {
                    if cancel_p.is_cancelled() {
                        break folio_quill::tools::Decision::No;
                    }
                    match rx.recv_timeout(web_time::Duration::from_millis(100)) {
                        Ok(d) => break d,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                        Err(_) => break folio_quill::tools::Decision::No,
                    }
                };
                let (keep, allowed) = super::host::after_external(d, tainted);
                if let Some(r) = keep {
                    if let Some(s) = bn.lock().unwrap_or_else(|e| e.into_inner()).values_mut().find(|s| s.id == server.id)
                        && let Some(t) = s.tools.iter_mut().find(|t| t.name == tool.name)
                    {
                        t.rule = r;
                    }
                    send(HostMsg::ExternalRule { server_id: server.id.clone(), tool: tool.name.clone(), rule: r });
                }
                allowed
            }
        };
        if allowed {
            send(HostMsg::ExternalUsed { server: server.label(), remote: server.is_remote() });
        }
        // «Permitir siempre» is kept by Folio, which answers Copilot one call at a time: so it can still ask after
        // Copilot read another app's data.
        Some(if allowed { PermissionAnswer::AllowOnce } else { PermissionAnswer::Reject })
    });
    let (bn, tn, txt) = (by_name, taint, tx);
    let ext_calls: Mutex<std::collections::HashSet<String>> = Mutex::default();
    let quill_calls: Mutex<std::collections::HashSet<String>> = Mutex::default();
    let on_tool = Arc::new(move |e: AcpToolEvent| {
        let ev = match e {
            // Quill's own tool: its id waits for the bridge's call (so the card goes to this row), and the row reads as
            // in Quill's own loop
            AcpToolEvent::Started { id, server: Some(server), tool, input } if server == QUILL => {
                if let Some(st) = &pending {
                    st.pending.push(&tool, id.clone());
                }
                quill_calls.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone());
                let call = folio_llm::ToolCall { id: id.clone(), name: tool.clone(), raw: input.to_string(), valid_json: true, arguments: input };
                let summary = if folio_quill::tools::find(&tool).is_some() { folio_quill::tools::describe_call(&call) } else { tool.clone() };
                AgentEvent::ToolStarted { call_id: id, tool, summary }
            }
            AcpToolEvent::Started { id, server, tool, .. } => {
                let known = server.as_deref().and_then(|n| bn.lock().unwrap_or_else(|e| e.into_inner()).get(n).cloned());
                let who = match (server.as_deref(), &known) {
                    (_, Some(s)) => s.label(),
                    (Some(n), None) => n.to_string(),
                    (None, None) => "Copilot".to_string(),
                };
                let label = known.as_ref().and_then(|s| s.tools.iter().find(|t| t.name == tool)).map(|t| t.label()).unwrap_or_else(|| tool.clone());
                if server.is_some() {
                    ext_calls.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone());
                }
                AgentEvent::ToolStarted { call_id: id, tool: tool.clone(), summary: folio_quill::external::describe(&who, &label) }
            }
            AcpToolEvent::Finished { id, ok, text } => {
                if ok && ext_calls.lock().unwrap_or_else(|e| e.into_inner()).contains(&id) {
                    // what came back is another app's data: later requests ask even with «Siempre»
                    tn.add(folio_quill::tools::Taint::app());
                }
                let summary = if ok {
                    tr!("quillset-backend-done")
                } else if quill_calls.lock().unwrap_or_else(|e| e.into_inner()).contains(&id) {
                    super::copilot_bridge::failure_line(&text)
                } else {
                    let s = text.chars().take(120).collect::<String>().trim().to_string();
                    if s.is_empty() { tr!("quillset-backend-failed") } else { s }
                };
                AgentEvent::ToolFinished { call_id: id, ok, summary }
            }
        };
        let _ = txt.unbounded_send(HostMsg::Event(ev));
    });
    let cfg = ProviderConfig { kind: ProviderKind::Copilot, base_url: setup.base_url.clone(), model: setup.model.clone(), api_key: None, timeout: timeout_for(ProviderKind::Copilot) };
    let tools = AcpTools { mcp_servers: values, available, on_permission, on_tool, busy };
    // (the CLI is found as for questions without tools: `FOLIO_COPILOT_CLI`, the PATH…)
    super::usage::Counting::wrap(Box::new(CopilotAcp::new(cfg).with_tools(tools)), &setup.key.id, &setup.base_url)
}

/// Ask the model with those passages and the registry's tools (reads and changes through `host`), streaming the
/// visible text. A model without tools answers without them and says so (`agent::NOTE_NO_TOOLS`).
#[allow(clippy::too_many_arguments)]
pub async fn answer(
    provider: &dyn ChatProvider,
    question: &str,
    history: &[Turn],
    sources: &[Source],
    images: Vec<folio_llm::ImagePart>,
    profile: Vec<folio_quill::memory::ProfileFact>,
    own: String,
    plan: super::plan_view::PlanTurn,
    notebooks: String,
    context_tokens: usize,
    summary: Option<String>,
    tools: bool,
    external: Vec<folio_llm::ToolSpec>,
    agent_tools: bool,
    agent_folio: Option<&dyn Fn() -> Vec<Source>>,
    native_web_search: bool,
    city: Option<String>,
    taint: folio_quill::tools::Taint,
    host: &mut dyn folio_quill::agent::ToolHost,
    cancel: &CancelToken,
    on_token: &mut dyn FnMut(&str),
    on_event: &mut dyn FnMut(folio_quill::agent::AgentEvent),
) -> Result<Answer, LlmError> {
    let today = crate::clock::Clock::now().today();
    let opts = folio_quill::ask::AskOptions {
        images,
        profile,
        own,
        mode: if plan.proposes() { folio_quill::plan::propose_rule().to_string() } else { String::new() } + &notebooks,
        summary,
        context_tokens: Some(context_tokens as u32),
        agent_tools,
        agent_folio: agent_tools && agent_folio.is_some(),
        native_web_search,
        city,
        taint,
        ..folio_quill::ask::AskOptions::for_context(context_tokens)
    };
    if !tools || agent_tools {
        // a small context (Bajo, 4K): the tools' descriptions would take most of it; Quill only answers. An agent
        // with tools (Copilot) uses them itself: Quill's own through the bridge (`agent_folio`: what its reads found,
        // for the citations).
        let none = Vec::new;
        return folio_quill::ask::answer_with_more_later(provider, question, history, sources, today, &opts, agent_folio.unwrap_or(&none), cancel, on_token).await;
    }
    // The same set the context meter counts (`context.rs`): a small context gets the compact one.
    let mut specs = folio_quill::tools::specs_for_context(context_tokens);
    if plan.proposes() {
        specs.retain(|s| folio_quill::tools::find(&s.name).is_some_and(|t| t.is_read()));
    }
    specs.extend(external);
    let r = folio_quill::ask::answer_with_tools_later(provider, question, history, sources, today, &opts, &specs, host, cancel, on_token, on_event).await?;
    if r.tools_unavailable {
        crate::diag::info("quill: model without tools", &[]);
    }
    Ok(r.answer)
}

// -- conversations --------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct ConvMeta {
    pub id: String,
    pub title: String,
    pub updated_at: i64,
    pub context_page: Option<String>,
}

impl From<QuillConversation> for ConvMeta {
    fn from(c: QuillConversation) -> Self {
        Self { id: c.id, title: c.title, updated_at: c.updated_at, context_page: c.context_page_id }
    }
}

/// A question and its answer as stored.
#[derive(Clone, Debug)]
pub struct StoredTurn {
    pub question: String,
    pub answer: String,
    pub citations: Vec<Citation>,
    pub unknown: bool,
    pub egress: Egress,
    /// The region the cloud endpoint promised (`extra.region` in the store); `None`: none known.
    pub region: Option<folio_llm::Region>,
    /// The host of the user's own server address (`extra.via`), if one was used.
    pub via: Option<String>,
    /// `None`: stored by a provider this Folio does not know.
    pub provider: Option<ProviderKind>,
    pub model: String,
    pub truncated: bool,
    pub sent: Sent,
    /// Tool rows, cards and changes (changes come from `quill_changes` when loading).
    pub acts: super::changes::TurnActs,
    /// attachments: the question's pictures (stored as attachments of the conversation) and its context pages.
    pub images: Vec<super::attachments::ChatImage>,
    pub pages: Vec<OpenPage>,
    pub open_page: Option<String>,
    /// Those made in the answer.
    pub drawn: Vec<super::draw::Drawing>,
    /// How the answer ended (a stopped or failed one is kept too: the question is stored as soon as it is sent).
    pub ended: Ended,
}

/// How a stored answer ended.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Ended {
    #[default]
    Done,
    /// Stopped by the user; the text so far is kept.
    Cancelled,
    /// The provider failed (the kind of error and its message), or Folio closed before the answer ended
    /// (`None`: no kind; the message is [`UNFINISHED`]).
    Failed(Option<ErrorKind>, String),
}

/// What Folio says for an answer left half-written when Folio closed (`quill_fail_streaming`) or stored without
/// its reason.
pub const UNFINISHED: &str = "Folio se cerró antes de que Quill acabara de contestar. Puedes preguntar otra vez.";

/// Where a turn is kept once its question is stored: the conversation and the answer's message. Filled by the first
/// of [`begin_turn`] and [`end_turn`] to reach the notebook's writer (they run one after the other there).
pub type TurnSlot = Arc<Mutex<Option<(String, i64)>>>;

/// The conversation to create for a turn when the chat has none yet.
#[derive(Clone, Debug, Default)]
pub struct ConvNew {
    pub title: String,
    pub context_page: Option<String>,
    pub pages: Vec<OpenPage>,
}

impl StoredTurn {
    /// A stopped answer that already changed something: kept so its changes stay listed and undoable.
    pub fn stopped(t: &UiTurn) -> Self {
        Self {
            question: t.question.clone(),
            answer: if t.text.trim().is_empty() { tr!("quillset-backend-stopped") } else { t.text.clone() },
            citations: Vec::new(),
            unknown: false,
            egress: Egress::Local,
            region: None,
            via: None,
            provider: None,
            model: String::new(),
            truncated: false,
            sent: t.sent.clone(),
            acts: t.acts.clone(),
            images: t.images.clone(),
            pages: t.pages.clone(),
            open_page: t.open_page.clone(),
            drawn: Vec::new(),
            ended: Ended::Cancelled,
        }
    }

    /// A question just sent (no answer yet): what [`begin_turn`] stores.
    pub fn asked(t: &UiTurn) -> Self {
        Self { answer: String::new(), ended: Ended::Done, ..Self::stopped(t) }
    }

    /// A failed answer (`message` is the provider's short Spanish reason).
    pub fn failed(t: &UiTurn, kind: ErrorKind, message: &str, provider: Option<ProviderKind>) -> Self {
        Self { answer: t.text.clone(), ended: Ended::Failed(Some(kind), message.to_string()), provider, ..Self::stopped(t) }
    }

    pub fn from_answer(question: &str, a: &Answer, sent: Sent) -> Self {
        Self {
            question: question.to_string(),
            answer: a.text.clone(),
            citations: a.citations.clone(),
            unknown: a.unknown,
            egress: a.egress.clone(),
            region: None,
            via: None,
            provider: Some(a.provider),
            model: a.model.clone(),
            truncated: a.truncated,
            sent,
            acts: Default::default(),
            images: Vec::new(),
            pages: Vec::new(),
            open_page: None,
            drawn: Vec::new(),
            ended: Ended::Done,
        }
    }

    pub fn into_ui(self, id: u64) -> UiTurn {
        UiTurn {
            id,
            question: self.question,
            text: self.answer,
            state: match self.ended {
                Ended::Done => TurnState::Done { citations: self.citations, unknown: self.unknown, egress: self.egress, region: self.region, via: self.via, provider: self.provider, model: self.model, truncated: self.truncated },
                Ended::Cancelled => TurnState::Cancelled,
                Ended::Failed(kind, message) => TurnState::Failed { kind: kind.unwrap_or(ErrorKind::Server), message, provider: self.provider },
            },
            sent: self.sent,
            stored: true,
            acts: self.acts,
            memory: Vec::new(),
            images: self.images,
            pages: self.pages,
            open_page: self.open_page,
            drawn: self.drawn,
            plan: Default::default(),
            slot: Default::default(),
            shut: Vec::new(),
        }
    }
}

const CONV_KIND: &str = "chat";

pub fn list_conversations(db: &Path) -> Result<Vec<ConvMeta>> {
    let store = open_reader(db)?;
    Ok(store.quill_list_conversations(Some(CONV_KIND), 500)?.into_iter().map(ConvMeta::from).collect())
}

fn job<T: Send + 'static>(writer: &WriterHandle, f: impl FnOnce(&mut Store) -> Result<T> + Send + 'static) -> Result<T> {
    writer.run_job_now("quill", f).recv_timeout(WAIT).map_err(|_| anyhow!("the notebook did not respond in time"))?.map_err(|e| anyhow!(e))
}

pub fn create_conversation(writer: &WriterHandle, title: &str, context_page: Option<&str>, pages: &[OpenPage]) -> Result<String> {
    let (title, ctx) = (title.to_string(), context_page.map(str::to_string));
    let mut extra = Map::new();
    if !pages.is_empty() {
        extra.insert("pages".into(), pages_json(pages));
    }
    job(writer, move |s| Ok(s.quill_create_conversation(&title, CONV_KIND, ctx.as_deref(), &extra)?.id))
}

fn pages_json(pages: &[OpenPage]) -> Value {
    Value::Array(pages.iter().map(|p| json!({ "id": p.page_id, "title": p.title })).collect())
}

fn pages_from_json(v: Option<&Value>) -> Vec<OpenPage> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|p| Some(OpenPage { page_id: p.get("id")?.as_str()?.to_string(), title: p.get("title").and_then(Value::as_str).unwrap_or_default().to_string() }))
                .collect()
        })
        .unwrap_or_default()
}

/// attachments: the pages attached to a stored conversation.
pub fn conversation_pages(db: &Path, id: &str) -> Result<Vec<OpenPage>> {
    let store = open_reader(db)?;
    let Some(c) = store.quill_conversation(id)? else { return Ok(Vec::new()) };
    // titles as they are now (a page renamed since keeps its card right)
    Ok(pages_from_json(c.extra.get("pages"))
        .into_iter()
        .map(|mut p| {
            if let Ok(Some(src)) = store.quill_page_source(&p.page_id) {
                p.title = super::host::title_or(&src.title);
            }
            p
        })
        .collect())
}

/// The conversation's summary (`extra.summary`: text, how many turns it covers, when, where it was made), if any.
pub fn conversation_summary(db: &Path, id: &str) -> Result<Option<super::context::ChatSummary>> {
    let store = open_reader(db)?;
    let Some(c) = store.quill_conversation(id)? else { return Ok(None) };
    Ok(summary_from_json(c.extra.get("summary")))
}

pub fn summary_from_json(v: Option<&Value>) -> Option<super::context::ChatSummary> {
    let v = v?;
    let text = v.get("text")?.as_str()?.trim().to_string();
    let covers = v.get("turns")?.as_u64()? as usize;
    (!text.is_empty() && covers > 0).then(|| super::context::ChatSummary {
        text,
        covers,
        at: v.get("at").and_then(Value::as_i64).unwrap_or(0),
        egress: v.get("egress").and_then(folio_quill::ask::egress_from_json).unwrap_or(Egress::Local),
        saved: true,
    })
}

pub fn summary_to_json(s: &super::context::ChatSummary) -> Value {
    json!({ "text": s.text, "turns": s.covers, "at": s.at, "egress": folio_quill::ask::egress_to_json(&s.egress) })
}

/// Keep the conversation's summary with it (in the notebook, encrypted like it). Replaces the previous one.
pub fn save_summary(writer: &WriterHandle, id: &str, summary: &super::context::ChatSummary) -> Result<()> {
    let (id, v) = (id.to_string(), summary_to_json(summary));
    job(writer, move |s| {
        let Some(c) = s.quill_conversation(&id)? else { return Ok(()) };
        let mut extra = c.extra.clone();
        extra.insert("summary".into(), v);
        s.quill_update_conversation(&id, c.context_page_id.as_deref(), &extra)?;
        Ok(())
    })
}

/// attachments: keep the conversation's pages (its context page and other data stay).
/// Keep how far the plan of a stored answer went, or how the user changed it.
pub fn save_plan(writer: &WriterHandle, msg: i64, plan: &folio_quill::plan::PlanCard) -> Result<()> {
    let plan = plan.to_json();
    job(writer, move |s| {
        let Some(mut m) = s.quill_message(msg)? else { return Ok(()) };
        let acts = m.extra.entry("acts").or_insert_with(|| json!({}));
        if let Some(o) = acts.as_object_mut() {
            o.insert("plan".into(), plan);
        }
        s.quill_update_message(msg, &folio_store::QuillMessagePatch { extra: Some(m.extra), ..Default::default() })?;
        Ok(())
    })
}

pub fn set_conversation_pages(writer: &WriterHandle, id: &str, pages: &[OpenPage]) -> Result<()> {
    let (id, v) = (id.to_string(), pages_json(pages));
    job(writer, move |s| {
        let Some(c) = s.quill_conversation(&id)? else { return Ok(()) };
        let mut extra = c.extra.clone();
        extra.insert("pages".into(), v);
        s.quill_update_conversation(&id, c.context_page_id.as_deref(), &extra)?;
        Ok(())
    })
}

/// Store a question and its answer; returns the answer's message id (the turn's changes are linked to it).
/// The user's message (pictures stored as attachments of the conversation first) and an empty answer marked
/// «streaming», in a new conversation when `conv` is `None`. Does nothing when the slot is already filled.
fn begin_in(s: &mut Store, conv: Option<String>, meta: &ConvNew, t: &StoredTurn, slot: &TurnSlot) -> Result<(String, i64)> {
    if let Some(done) = slot.lock().map_err(|_| anyhow!("Quill state is locked"))?.clone() {
        return Ok(done);
    }
    let conv = match conv {
        Some(c) => c,
        None => {
            let mut extra = Map::new();
            if !meta.pages.is_empty() {
                extra.insert("pages".into(), pages_json(&meta.pages));
            }
            s.quill_create_conversation(&meta.title, CONV_KIND, meta.context_page.as_deref(), &extra)?.id
        }
    };
    let mut user_extra = Map::new();
    if !t.pages.is_empty() {
        user_extra.insert("pages".into(), pages_json(&t.pages));
    }
    if let Some(o) = &t.open_page {
        user_extra.insert("openPage".into(), Value::String(o.clone()));
    }
    if !t.images.is_empty() {
        let mut list = Vec::new();
        for i in &t.images {
            let hash = match &i.hash {
                Some(h) => h.clone(),
                None => s.quill_add_chat_image(&conv, &i.data, &i.mime)?.hash,
            };
            list.push(json!({ "hash": hash, "mime": i.mime, "name": i.name() }));
        }
        user_extra.insert("images".into(), Value::Array(list));
    }
    let user = QuillNewMessage {
        role: "user".into(),
        text: t.question.clone(),
        citations: Value::Array(Vec::new()),
        egress: None,
        provider: None,
        model: None,
        status: folio_store::QUILL_MSG_DONE.into(),
        extra: user_extra,
    };
    s.quill_append_message(&conv, &user)?;
    let answer = QuillNewMessage { role: "assistant".into(), status: folio_store::QUILL_MSG_STREAMING.into(), ..Default::default() };
    let m = s.quill_append_message(&conv, &answer)?;
    let done = (conv, m.id);
    *slot.lock().map_err(|_| anyhow!("Quill state is locked"))? = Some(done.clone());
    Ok(done)
}

/// Stores a question as soon as it is sent (owner, 2026-12-15: leaving Quill before the answer must not lose the
/// conversation). Returns the conversation and the answer's message.
pub fn begin_turn(writer: &WriterHandle, conv: Option<String>, meta: ConvNew, t: StoredTurn, slot: TurnSlot) -> Result<(String, i64)> {
    job(writer, move |s| begin_in(s, conv, &meta, &t, &slot))
}

/// Writes the answer into the message [`begin_turn`] left (or stores question and answer now if that never
/// happened): text, citations, provider, and «done», «cancelled» or «failed».
pub fn end_turn(writer: &WriterHandle, conv: Option<String>, meta: ConvNew, t: StoredTurn, slot: TurnSlot) -> Result<(String, i64)> {
    let mut extra = Map::new();
    extra.insert("unknown".into(), Value::Bool(t.unknown));
    extra.insert("truncated".into(), Value::Bool(t.truncated));
    extra.insert("sentPassages".into(), json!(t.sent.passages));
    extra.insert("sentOpenPage".into(), Value::Bool(t.sent.from_open_page));
    if !t.sent.usage.is_empty() {
        extra.insert("usage".into(), t.sent.usage.to_json());
    }
    extra.insert("sentSourcesTokens".into(), json!(t.sent.sources_tokens));
    if t.sent.with_summary {
        extra.insert("sentSummary".into(), Value::Bool(true));
    }
    if t.sent.compacted > 0 {
        extra.insert("compacted".into(), json!(t.sent.compacted));
    }
    if let Some(r) = t.region {
        extra.insert("region".into(), Value::String(r.id().into()));
    }
    if let Some(h) = &t.via {
        extra.insert("via".into(), Value::String(h.clone()));
    }
    if !t.acts.steps.is_empty() || t.acts.plan.is_some() {
        extra.insert("acts".into(), t.acts.to_json());
    }
    let status = match &t.ended {
        Ended::Done => folio_store::QUILL_MSG_DONE,
        Ended::Cancelled => folio_store::QUILL_MSG_CANCELLED,
        Ended::Failed(kind, m) => {
            extra.insert("error".into(), Value::String(m.clone()));
            if let Some(k) = kind {
                extra.insert("errorKind".into(), Value::String(super::service::error_word(*k).into()));
            }
            folio_store::QUILL_MSG_FAILED
        }
    };
    let change_ids = t.acts.change_ids();
    let mut patch = folio_store::QuillMessagePatch {
        text: Some(t.answer.clone()),
        citations: Some(folio_quill::ask::citations_to_json(&t.citations)),
        egress: Some(Some(folio_quill::ask::egress_to_json(&t.egress))),
        provider: Some(t.provider.map(|p| p.id().to_string())),
        model: Some(Some(t.model.clone())),
        status: Some(status.into()),
        extra: Some(extra),
    };
    job(writer, move |s| {
        let (conv, id) = begin_in(s, conv, &meta, &t, &slot)?;
        // (the pictures made meanwhile are there already)
        if let (Some(old), Some(x)) = (s.quill_message(id)?.and_then(|m| m.extra.get("images").cloned()), patch.extra.as_mut()) {
            x.insert("images".into(), old);
        }
        s.quill_update_message(id, &patch)?;
        if !change_ids.is_empty() {
            s.quill_changes_set_message(&change_ids, id)?;
        }
        Ok((conv, id))
    })
}

/// Keeps a picture of a turn, or what changed of it, with the answer. Gives its hash.
pub fn keep_picture(writer: &WriterHandle, slot: TurnSlot, msg: Option<i64>, d: super::draw::Drawing) -> Result<String> {
    job(writer, move |s| {
        // (a turn read from the notebook has no slot)
        let at = slot.lock().map_err(|_| anyhow!("Quill state is locked"))?.clone();
        let id = at.as_ref().map(|(_, id)| *id).or(msg).ok_or_else(|| anyhow!("the answer is not kept"))?;
        let mut m = s.quill_message(id)?.ok_or_else(|| anyhow!("the answer is gone"))?;
        let img = d.image.as_ref().ok_or_else(|| anyhow!("no picture"))?;
        let hash = match &img.hash {
            Some(h) => h.clone(),
            None => s.quill_add_chat_image(&m.conversation_id, &img.data, &img.mime)?.hash,
        };
        let k = d.kept(&hash);
        folio_quill::pictures::keep(&mut m.extra, &k);
        s.quill_update_message(id, &folio_store::QuillMessagePatch { extra: Some(m.extra), ..Default::default() })?;
        Ok(hash)
    })
}

/// A picture at the end of a page, marked as Quill's.
pub fn put_picture(writer: &WriterHandle, page: String, img: super::attachments::ChatImage, by: String) -> Result<()> {
    job(writer, move |s| {
        let at = crate::attach::add_bytes(s, &img.data, Some(&super::draw::file_name(&img.mime)))?;
        let last = s.load_blocks(&page)?.last().map(|b| b.id.clone());
        let b = folio_quill::pictures::block(&at.path, &by, crate::page_quill::wall_ms());
        let put = s.insert_block(&page, last.as_deref(), None, &b)?;
        s.add_attachment_ref(&at.hash, &page, &put.id)?;
        Ok(())
    })
}

pub fn load_conversation(db: &Path, id: &str) -> Result<Vec<StoredTurn>> {
    let store = open_reader(db)?;
    let msgs = store.quill_messages(id)?;
    let mut out = Vec::new();
    let mut question: Option<String> = None;
    let mut asked: (Vec<super::attachments::ChatImage>, Vec<OpenPage>, Option<String>) = Default::default();
    let mut key = 1_000_000u64;
    for m in msgs {
        match m.role.as_str() {
            "user" => {
                let mut imgs = Vec::new();
                for i in m.extra.get("images").and_then(Value::as_array).into_iter().flatten() {
                    let (Some(hash), mime) = (i.get("hash").and_then(Value::as_str), i.get("mime").and_then(Value::as_str).unwrap_or("image/jpeg")) else { continue };
                    key += 1;
                    match store.read_attachment(hash).ok().and_then(|b| super::attachments::ChatImage::stored(key, b, mime, hash.to_string(), i.get("name").and_then(Value::as_str).unwrap_or_default())) {
                        Some(img) => imgs.push(img),
                        None => crate::diag::warn("quill: could not read a saved chat image", &[("mime", crate::diag::text(mime))]),
                    }
                }
                asked = (imgs, pages_from_json(m.extra.get("pages")), m.extra.get("openPage").and_then(Value::as_str).map(str::to_string));
                question = Some(m.text)
            }
            "assistant" => {
                let Some(q) = question.take() else { continue };
                // A stopped or failed answer stays with its question (stored when it was sent); one still marked
                // «streaming» is being written right now by this Folio (the conversation is then shown from
                // memory, not from here) or was left by a Folio that closed.
                let ended = match m.status.as_str() {
                    folio_store::QUILL_MSG_DONE => Ended::Done,
                    folio_store::QUILL_MSG_CANCELLED => Ended::Cancelled,
                    _ => match m.extra.get("error").and_then(Value::as_str).filter(|e| !e.is_empty()) {
                        Some(e) => Ended::Failed(m.extra.get("errorKind").and_then(Value::as_str).and_then(super::service::error_from_word), e.to_string()),
                        None => Ended::Failed(None, UNFINISHED.to_string()),
                    },
                };
                let b = |k: &str| m.extra.get(k).and_then(Value::as_bool).unwrap_or(false);
                let mut acts = super::changes::TurnActs::from_json(m.extra.get("acts"));
                acts.msg_id = Some(m.id);
                for c in store.quill_changes_of_message(m.id).unwrap_or_default() {
                    let title = c.page_id.as_deref().and_then(|p| store.quill_page_source(p).ok().flatten()).map(|p| super::host::title_or(&p.title));
                    acts.changes.extend(super::changes::row_from_store(&c, title));
                }
                let mut drawn = Vec::new();
                for k in folio_quill::pictures::kept(&m.extra) {
                    key += 1;
                    // one that has not come from another device yet is only not there
                    if let Some(img) = store.read_attachment(&k.hash).ok().and_then(|b| super::attachments::ChatImage::stored(key, b, &k.mime, k.hash.clone(), &super::draw::file_name(&k.mime))) {
                        drawn.push(super::draw::Drawing::from_kept(key, k, img));
                    }
                }
                out.push(StoredTurn {
                    drawn,
                    question: q,
                    answer: m.text,
                    citations: folio_quill::ask::citations_from_json(&m.citations),
                    unknown: b("unknown"),
                    egress: m.egress.as_ref().and_then(folio_quill::ask::egress_from_json).unwrap_or(Egress::Local),
                    region: m.extra.get("region").and_then(Value::as_str).and_then(folio_llm::Region::from_id),
                    via: m.extra.get("via").and_then(Value::as_str).map(str::to_string),
                    provider: stored_provider(m.provider.as_deref(), super::service::fake_mode()),
                    model: m.model.unwrap_or_default(),
                    truncated: b("truncated"),
                    sent: Sent {
                        passages: m.extra.get("sentPassages").and_then(Value::as_u64).unwrap_or(0) as usize,
                        from_open_page: b("sentOpenPage"),
                        sources_tokens: m.extra.get("sentSourcesTokens").and_then(Value::as_u64).unwrap_or(0) as usize,
                        with_summary: b("sentSummary"),
                        compacted: m.extra.get("compacted").and_then(Value::as_u64).unwrap_or(0) as usize,
                        usage: m.extra.get("usage").map(super::usage::Tally::from_json).unwrap_or_default(),
                    },
                    acts,
                    images: std::mem::take(&mut asked.0),
                    pages: std::mem::take(&mut asked.1),
                    open_page: asked.2.take(),
                    ended,
                });
            }
            _ => {}
        }
    }
    Ok(out)
}

/// The provider of a stored answer: unknown ids (and the fake provider outside its test mode) stay unknown.
pub fn stored_provider(id: Option<&str>, fake_ok: bool) -> Option<ProviderKind> {
    id.and_then(ProviderKind::from_id).filter(|k| *k != ProviderKind::Fake || fake_ok)
}

pub fn rename_conversation(writer: &WriterHandle, id: &str, title: &str) -> Result<()> {
    let (id, title) = (id.to_string(), title.to_string());
    job(writer, move |s| s.quill_rename_conversation(&id, &title).map(|_| ()))
}

pub fn delete_conversation(writer: &WriterHandle, id: &str) -> Result<()> {
    let id = id.to_string();
    job(writer, move |s| s.quill_delete_conversation(&id).map(|_| ()))
}

/// The title of a page (to show the context of a stored conversation).
pub fn page_title(db: &Path, page_id: &str) -> Result<Option<String>> {
    let store = open_reader(db)?;
    Ok(store.quill_page_source(page_id)?.filter(|p| !p.trashed).map(|p| if p.title.trim().is_empty() { tr!("common-untitled") } else { p.title }))
}


// -- the index ------------------------------------------------------------------------------------

/// What the indexer reports to Ajustes.
#[derive(Clone, Debug, Default)]
pub struct IndexReport {
    pub chunks: usize,
    pub pending: usize,
    pub vectors: usize,
    pub running: bool,
    pub error: Option<String>,
}

/// The indexer of one notebook: small steps through the notebook's writer (so it never fights the
/// editor's saves), the embedding model run between them with nothing locked; paused while a meeting
/// records; no vectors while the computer is busy with something else (`pc_pause`, `crate::pc_load`: the words are
/// still indexed, the embedding model is not used); idle when there is nothing to do. Ends when `stop` is set.
/// Nothing leaves the computer.
#[allow(clippy::too_many_arguments)]
pub async fn index_loop(db: PathBuf, writer: WriterHandle, embed: bool, engine: EngineHandle, stop: Arc<AtomicBool>, pause: Arc<AtomicBool>, pc_pause: Arc<AtomicBool>, tx: UnboundedSender<IndexReport>) {
    let report = |r: IndexReport| {
        let _ = tx.unbounded_send(r);
    };
    let indexer = Arc::new(folio_quill::index::Indexer::with_offset(crate::cal_data::offset_at));
    let mut first = true;
    // What the last report was read from: the notebook is only opened to count again once this is different.
    let mut reported: Option<((u64, i64), Option<String>)> = None;
    let cancel = CancelToken::new();
    let mut was_paused = false;
    // The embedding model failing as a whole (not loaded, crashed, its server down): wait longer each time before
    // asking it again (3 s, 6 s, 12 s… up to 10 min), instead of every step. Inputs it refuses are handled by
    // `embed_store` (marked, not retried).
    let mut embed_failures: u32 = 0;
    let mut embed_retry_at = Instant::now();
    // The embedding model last seen, so the vector count stays right while the computer is busy (no model asked).
    let mut model_seen: Option<String> = None;
    let mut was_pc_paused = false;
    while !stop.load(Ordering::SeqCst) {
        let paused = pause.load(Ordering::SeqCst);
        if paused != was_paused {
            // A meeting records (or stopped): the index waits for the transcription, then goes on.
            crate::diag::info(if paused { "quill: index paused (recording)" } else { "quill: index resumed" }, &[]);
            was_paused = paused;
        }
        if paused {
            sleep_unless(&stop, Duration::from_millis(500)).await;
            continue;
        }
        let pc_paused = pc_pause.load(Ordering::SeqCst);
        if pc_paused != was_pc_paused {
            crate::diag::info(if pc_paused { "quill: index vectors paused (computer busy)" } else { "quill: index vectors resumed" }, &[]);
            was_pc_paused = pc_paused;
        }
        let embedder = if embed && !pc_paused { engine.embedder() } else { None };
        if let Some(e) = &embedder {
            model_seen = Some(e.model_id().to_string());
        }
        let seen = model_seen.clone();
        let step = (|| -> Result<(bool, Option<IndexReport>)> {
            if first {
                let ix = indexer.clone();
                job(&writer, move |s| ix.ensure(s))?;
            }
            let ix = indexer.clone();
            // (the stamp, before the step: what this pass writes is counted by the next one)
            let (stamp, rep) = job(&writer, move |s| Ok((s.change_stamp()?, ix.step(s, 8)?)))?;
            let mut embedded = 0;
            if let Some(e) = embedder.as_deref().filter(|_| Instant::now() >= embed_retry_at) {
                let model = e.model_id().to_string();
                if let Some(j) = job(&writer, move |s| folio_quill::index::embed_fetch(s, &model, 16))? {
                    let _working = engine.work_guard();
                    // A failing embedding model only costs the meaning search: full text still works.
                    match folio_quill::index::embed_compute(&j, e, &cancel) {
                        Ok(v) => {
                            if embed_failures > 0 {
                                crate::diag::info("quill: index: embedding model works again", &[("failures", embed_failures.into())]);
                            }
                            embed_failures = 0;
                            let dim = e.dim();
                            embedded = job(&writer, move |s| folio_quill::index::embed_store(s, &j, dim, v))?;
                        }
                        Err(_) => {
                            embed_failures = embed_failures.saturating_add(1);
                            let wait = embed_backoff(embed_failures);
                            embed_retry_at = Instant::now() + wait;
                            crate::diag::debug("quill: index: embedding model failed, waiting", &[("failures", embed_failures.into()), ("wait_s", wait.as_secs().into())]);
                        }
                    }
                }
            }
            let busy = rep.sources > 0 || embedded > 0;
            let now = Some((stamp, seen.filter(|_| embed)));
            if !busy && reported == now {
                return Ok((false, None));
            }
            let stats = open_reader(&db)?.quill_stats(now.as_ref().and_then(|(_, model)| model.as_deref()))?;
            reported = now;
            Ok((busy, Some(IndexReport { chunks: stats.chunks as usize, pending: stats.dirty as usize, vectors: stats.vectorised as usize, running: busy, error: None })))
        })();
        match step {
            Ok((busy, r)) => {
                if let Some(r) = r {
                    report(r);
                }
                first = false;
                if busy {
                    // A short breath between steps keeps the writer free for the editor.
                    crate::threads::pause(Duration::from_millis(40)).await;
                } else {
                    sleep_unless(&stop, Duration::from_secs(3)).await;
                }
            }
            Err(e) => {
                crate::diag::warn("quill: index step failed", &[("error", crate::diag::err(&e))]);
                report(IndexReport { error: Some(tr!("quillset-backend-index-failed")), ..Default::default() });
                reported = None;
                sleep_unless(&stop, Duration::from_secs(15)).await;
            }
        }
    }
}

/// How long the index waits before asking a failing embedding model again, after `failures` failures in a row.
fn embed_backoff(failures: u32) -> Duration {
    Duration::from_secs((3u64 << failures.saturating_sub(1).min(8)).min(600))
}

async fn sleep_unless(stop: &AtomicBool, d: Duration) {
    let until = Instant::now() + d;
    while Instant::now() < until && !stop.load(Ordering::SeqCst) {
        crate::threads::pause(Duration::from_millis(100)).await;
    }
}

/// Answers left half-written by a closed Folio show as failed (when the notebook opens).
pub fn fail_streaming(writer: &WriterHandle) {
    if let Err(e) = job(writer, |s| s.quill_fail_streaming().map(|_| ())) {
        crate::diag::warn("quill: could not mark unfinished answers", &[("error", crate::diag::err(&e))]);
    }
}

/// Mark everything to be indexed again.
pub fn rebuild_index(writer: &WriterHandle) -> Result<()> {
    job(writer, |s| s.quill_mark_all_dirty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_waits_longer_for_a_failing_embedding_model() {
        let secs: Vec<u64> = [1, 2, 3, 4, 8, 9, 10, 50].iter().map(|n| embed_backoff(*n).as_secs()).collect();
        assert_eq!(secs, vec![3, 6, 12, 24, 384, 600, 600, 600]);
    }
    use folio_quill::SourceKind;

    fn src(n: u32, text: &str) -> Source {
        Source { n, kind: SourceKind::Page, page_id: Some("p".into()), block_id: Some(format!("b{n}")), event_id: None, title: "Lanzamiento".into(), text: text.into(), from_open_page: false, attached: false, dates: String::new(), notebook: None }
    }

    /// The fake provider is a debug-only test hook: a release build builds none, whatever is set.
    #[test]
    fn release_builds_never_reach_the_fake_provider() {
        use super::super::service::fake_wanted;
        assert!(!fake_wanted(false, Some("1")));
        assert!(!fake_wanted(true, None));
        assert!(!fake_wanted(true, Some("0")));
        assert!(fake_wanted(true, Some("1")));
        let mut p = QuillPrefs { enabled: true, provider: Some(ProviderKind::Fake), ..QuillPrefs::default() };
        assert!(ProviderSetup::resolve(&p, fake_wanted(false, Some("1"))).is_none());
        assert!(ProviderSetup::resolve(&p, true).is_some_and(|s| s.kind == ProviderKind::Fake));
        // no provider chosen: nothing, never a stand-in
        p.provider = None;
        assert!(ProviderSetup::resolve(&p, true).is_none());
        assert_eq!(stored_provider(Some("fake"), false), None);
        assert_eq!(stored_provider(Some("algo-nuevo"), true), None);
        assert_eq!(stored_provider(None, true), None);
        assert_eq!(stored_provider(Some("mistral"), false), Some(ProviderKind::Mistral));
    }

    /// In a release build the variables are not read at all.
    #[cfg(not(debug_assertions))]
    #[test]
    fn release_ignores_the_fake_variables() {
        // SAFETY: test-only; no other test in this binary reads these variables in release.
        unsafe {
            std::env::set_var("FOLIO_QUILL_FAKE", "1");
            std::env::set_var("FOLIO_QUILL_FAKE_AS", "mistral");
        }
        assert!(!super::super::service::fake_mode());
        assert!(fake_as().is_none());
        let p = QuillPrefs { enabled: true, provider: Some(ProviderKind::Fake), ..QuillPrefs::default() };
        assert!(ProviderSetup::from_prefs(&p).is_none());
        assert!(!p.configured());
        let engine = EngineHandle::default();
        let setup = ProviderSetup { kind: ProviderKind::Fake, base_url: String::new(), model: "fake".into(), key: super::super::keys::KeyRef { id: String::new(), kind: ProviderKind::Fake, legacy: false }, context: None };
        assert!(make_provider(&setup, &engine, &CancelToken::new(), &mut |_| {}).is_err());
    }

    /// The fake provider (UI tests) and the real prompt agree: a source sharing words is cited.
    #[test]
    fn the_fake_provider_cites_through_the_real_prompt() {
        let cfg = ProviderConfig { kind: ProviderKind::Fake, base_url: String::new(), model: "fake".into(), api_key: None, timeout: Duration::from_secs(5) };
        let p = Posing { inner: folio_llm::FakeProvider::from_config(&cfg).with_delay(Duration::ZERO), kind: None };
        let sources = [src(1, "Decidimos mover la demo del lanzamiento al jueves."), src(2, "Otra cosa sin relación.")];
        let a = folio_quill::ask::answer(&p, "¿Cuándo es la demo del lanzamiento?", &[], &sources, 20_000, &CancelToken::new(), &mut |_| {}).unwrap();
        assert!(!a.unknown, "{}", a.text);
        assert_eq!(a.citations.first().map(|c| c.n), Some(1), "{}", a.text);
    }

    /// A meeting records: the index loop does nothing until the recording stops, then catches up.
    #[test]
    fn the_index_waits_while_a_meeting_records() {
        use std::sync::atomic::AtomicBool;
        let d = tempfile::TempDir::new().unwrap();
        let info = crate::opener::create_notebook(d.path(), "Pausa", "leaf", None, false).unwrap().info;
        let writer = crate::writer::WriterHandle::spawn(&info.db, crate::writer::WriterOptions::default()).unwrap();
        let (stop, pause) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(true)));
        let (tx, rx) = futures::channel::mpsc::unbounded::<IndexReport>();
        let (db, w, s2, p2) = (info.db.clone(), writer.clone(), stop.clone(), pause.clone());
        let th = std::thread::spawn(move || futures::executor::block_on(index_loop(db, w, false, EngineHandle::default(), s2, p2, Arc::new(AtomicBool::new(false)), tx)));
        let mut rx = rx;
        // recording: nothing is indexed and nothing is reported
        std::thread::sleep(Duration::from_millis(1500));
        assert!(rx.try_recv().is_err(), "the paused loop reported work");
        assert_eq!(open_reader(&info.db).unwrap().quill_stats(None).unwrap().chunks, 0);
        // the recording stops: the welcome page gets indexed
        pause.store(false, Ordering::SeqCst);
        let t0 = Instant::now();
        let mut chunks = 0;
        while t0.elapsed() < Duration::from_secs(20) && chunks == 0 {
            std::thread::sleep(Duration::from_millis(200));
            chunks = open_reader(&info.db).unwrap().quill_stats(None).unwrap().chunks;
        }
        assert!(chunks > 0, "the loop did not resume");
        stop.store(true, Ordering::SeqCst);
        th.join().unwrap();
    }

    /// Every opening of the notebook ends in a report: none while nothing changes, and an edit is still indexed.
    #[test]
    fn an_unchanged_notebook_is_not_opened_again() {
        let d = tempfile::TempDir::new().unwrap();
        let info = crate::opener::create_notebook(d.path(), "Quieta", "leaf", None, false).unwrap().info;
        let writer = crate::writer::WriterHandle::spawn(&info.db, crate::writer::WriterOptions::default()).unwrap();
        let off = || Arc::new(AtomicBool::new(false));
        let stop = off();
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<IndexReport>();
        let (db, w, s2) = (info.db.clone(), writer.clone(), stop.clone());
        let th = std::thread::spawn(move || futures::executor::block_on(index_loop(db, w, false, EngineHandle::default(), s2, off(), off(), tx)));
        let mut settled = |what: &str| {
            let t0 = Instant::now();
            loop {
                match rx.try_recv() {
                    Ok(r) if !r.running && r.pending == 0 && r.chunks > 0 => break,
                    _ => std::thread::sleep(Duration::from_millis(50)),
                }
                assert!(t0.elapsed() < Duration::from_secs(20), "not up to date: {what}");
            }
            // two more passes of the loop, and some
            std::thread::sleep(Duration::from_secs(8));
            assert!(rx.try_recv().is_err(), "opened again with nothing changed: {what}");
        };
        settled("at the start");
        job(&writer, |s| s.create_page(None, "Ornitorrinco").map(|_| ())).unwrap();
        settled("after an edit");
        assert!(!open_reader(&info.db).unwrap().quill_search("ornitorrinco", 5).unwrap().is_empty(), "the edit was not indexed");
        stop.store(true, Ordering::SeqCst);
        th.join().unwrap();
    }
}
