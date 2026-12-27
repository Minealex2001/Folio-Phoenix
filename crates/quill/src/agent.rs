//! The turn loop with tools (docs/QUILL_ARQUITECTURA.md, «Memoria, acciones y MCP»): the model answers or calls
//! tools; reads run at once, changes go through the [`ToolHost`] (which asks the user and applies them); the results
//! go back to the model until it answers, up to [`MAX_STEPS`] rounds.
//!
//! No GPUI and no store lock held while the model generates: the host does the work.

use folio_llm::{CancelToken, ChatEvent, ChatProvider, ChatRequest, ErrorKind, LlmError, Message, ToolCall, ToolSpec, now};
use serde_json::Value;

use crate::ask::postprocess;
use crate::prompt::renumber_sources;
use crate::tools::{self, Action, Taint};
use crate::{Answer, Source, SourceKind};

/// Rounds of tool calls in one turn before Quill stops and says so.
pub const MAX_STEPS: usize = 8;

/// How many times a turn asks the model to go on after it hit its length limit.
pub const MAX_CONTINUATIONS: usize = 4;

/// What Quill says to the model to go on with a cut answer.
pub fn continue_prompt() -> String {
    "Your answer was cut off by its length. Continue exactly where you left off, without repeating anything, without greeting and \
without saying that you are continuing."
        .to_string()
}

/// Ask for the rest of a cut answer. `so_far` is everything the model wrote in this answer, `piece` what the
/// last request added, `first` whether this is the first time it goes on. Folio's engine (llama-server) continues
/// its own unfinished message (assistant prefill), so the seam is invisible; other providers are asked with
/// [`continue_prompt`].
pub fn push_continuation(req: &mut folio_llm::ChatRequest, kind: folio_llm::ProviderKind, so_far: &str, piece: &str, first: bool) {
    if kind == folio_llm::ProviderKind::Embedded {
        match req.messages.last_mut() {
            Some(m) if !first && m.role == folio_llm::Role::Assistant && m.tool_calls.is_empty() => m.content = so_far.to_string(),
            _ => req.messages.push(Message::assistant(so_far.to_string())),
        }
    } else {
        req.messages.push(Message::assistant(piece.to_string()));
        req.messages.push(Message::user(continue_prompt()));
    }
}

/// What the loop tells the app while a turn runs (besides the streamed text).
#[derive(Clone, Debug, PartialEq)]
pub enum AgentEvent {
    /// A tool started: its name and a short line in the interface language («Buscando «demo»»).
    ToolStarted { call_id: String, tool: String, summary: String },
    /// It finished (ok or not; `summary` says what happened in a few words, in the interface language).
    ToolFinished { call_id: String, ok: bool, summary: String },
    /// A change was applied (its row in `quill_changes`).
    Changed { change_id: i64, action: Action, summary: String },
    /// A new round of the model starts (the text streamed before belongs to the previous round).
    Round(usize),
    /// A piece of what a thinking model says to itself. Never kept, never sent back.
    Thinking(String),
}

/// The result of one tool call, as the model will read it.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolOutcome {
    /// JSON or text for the model. Notebook text inside is wrapped as data (see `prompt`).
    pub content: String,
    pub ok: bool,
    /// What the call read, for the citations of the final answer and for [`Taint`].
    pub sources: Vec<crate::Source>,
    pub taint: Taint,
    /// The change the call made, if any (the host fills it after storing the `quill_changes` row): the loop
    /// reports it as [`AgentEvent::Changed`].
    pub change: Option<ChangeRef>,
}

/// A change the host applied and recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeRef {
    pub change_id: i64,
    pub action: Action,
    pub summary: String,
}

impl ToolOutcome {
    /// A result with no notebook text (a change done, a count).
    pub fn ok(content: impl Into<String>) -> Self {
        Self { content: content.into(), ok: true, sources: Vec::new(), taint: Taint::default(), change: None }
    }
    /// An error the model can act on (English: only the model reads it).
    pub fn error(message: impl Into<String>) -> Self {
        let m: String = message.into();
        Self { content: serde_json::json!({"error": m}).to_string(), ok: false, sources: Vec::new(), taint: Taint::default(), change: None }
    }
}

/// Runs the tools for the loop. The app implements it (store, writer, permission cards); tests use a fake.
pub trait ToolHost: Send {
    /// Run one call. Blocks while a permission card waits for the user (the loop's thread, never the UI's).
    /// `taint` is everything the turn read so far. Errors the model can act on (unknown page, bad arguments,
    /// «the user does not allow it») come back as `ToolOutcome { ok: false, .. }`, not as `Err`. `call` is already
    /// normalized ([`crate::tools::normalize_call`]): current names only.
    fn call(&mut self, call: &ToolCall, taint: Taint) -> ToolOutcome;

    /// [`ToolHost::call`], waited for (`folio_llm::now`).
    fn call_later<'a>(&'a mut self, call: &'a ToolCall, taint: Taint) -> std::pin::Pin<Box<dyn Future<Output = ToolOutcome> + 'a>> {
        Box::pin(async move { self.call(call, taint) })
    }

    /// The line shown while a tool that is not Quill's own runs (an external MCP tool). `None`: the tool's name.
    fn describe(&self, _call: &ToolCall) -> Option<String> {
        None
    }
}

/// Arguments of a call, checked: the object, or an error for the model.
pub fn object_args(call: &ToolCall) -> Result<&serde_json::Map<String, Value>, String> {
    if !call.valid_json {
        return Err(format!("The arguments of \"{}\" are not valid JSON.", call.name));
    }
    call.arguments.as_object().ok_or_else(|| format!("The arguments of \"{}\" must be a JSON object.", call.name))
}

/// Said under the answer when the model or server cannot take tools (the turn was retried without them).
pub fn note_no_tools() -> String {
    folio_i18n::tr!("quillcore-agent-no-tools")
}

/// Said under the answer when the turn hit [`MAX_STEPS`].
pub fn note_max_steps() -> String {
    folio_i18n::tr!("quillcore-agent-max-steps", count = MAX_STEPS)
}

/// What a turn starts from.
#[derive(Clone, Debug)]
pub struct TurnInput {
    /// The conversation (system prompt with tools, history, sources and question); `tools` is set by [`run_turn`].
    pub request: ChatRequest,
    /// The retrieved sources, numbered `1..` as in the prompt (memories included).
    pub sources: Vec<Source>,
    /// What the turn already read that cannot give orders (a meeting among the sources is added on its own).
    pub taint: Taint,
    /// System prompt for the retry without tools (`None`: keep the one given).
    pub read_only_system: Option<String>,
}

/// The end of a turn.
#[derive(Clone, Debug, PartialEq)]
pub struct TurnResult {
    pub answer: Answer,
    /// Every source of the turn (retrieved and read by tools), numbered as the answer cites them.
    pub sources: Vec<Source>,
    pub taint: Taint,
    /// The model or server did not take tools: the turn was answered without them.
    pub tools_unavailable: bool,
    /// Requests made to the model.
    pub rounds: usize,
    /// It stopped at [`MAX_STEPS`] with calls left.
    pub hit_max_steps: bool,
    /// Changes the host applied, in order.
    pub changes: Vec<ChangeRef>,
}

/// The line the chat shows under a failed step. The tool's error is written for the model (English): it is shown as it
/// is only when the interface is English; otherwise a short line in the interface language (the model explains the
/// failure in its answer, in the user's language).
fn error_message(content: &str) -> String {
    let v = serde_json::from_str::<Value>(content).ok();
    // a tool may give the user's reason in the interface language (`user`)
    if let Some(user) = v.as_ref().and_then(|v| v.get("user")).and_then(Value::as_str).filter(|u| !u.trim().is_empty()) {
        return user.to_string();
    }
    let detail = v.and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string));
    match detail {
        Some(d) if folio_i18n::lang() == folio_i18n::Lang::En => d,
        _ => folio_i18n::tr!("quillcore-errors-failed-generic"),
    }
}

/// Run one turn with tools: ask the model; run the calls it makes (reads and changes through `host`; names outside
/// the registry or not offered never reach it); give the results back; repeat until it answers, up to
/// [`MAX_STEPS`] rounds of calls. Sources read by tools are renumbered after the turn's sources so citations stay
/// valid. A model or server without tools (`ToolsUnsupported` in the first round) is asked again without them.
#[allow(clippy::too_many_arguments)]
pub fn run_turn(
    provider: &dyn ChatProvider,
    input: &TurnInput,
    tools: &[ToolSpec],
    host: &mut dyn ToolHost,
    cancel: &CancelToken,
    on_text: &mut dyn FnMut(&str),
    on_event: &mut dyn FnMut(AgentEvent),
) -> Result<TurnResult, LlmError> {
    now(run_turn_later(provider, input, tools, host, cancel, on_text, on_event))
}

/// [`run_turn`], waited for (the only way in a browser).
#[allow(clippy::too_many_arguments)]
pub async fn run_turn_later(
    provider: &dyn ChatProvider,
    input: &TurnInput,
    tools: &[ToolSpec],
    host: &mut dyn ToolHost,
    cancel: &CancelToken,
    on_text: &mut dyn FnMut(&str),
    on_event: &mut dyn FnMut(AgentEvent),
) -> Result<TurnResult, LlmError> {
    let mut req = input.request.clone();
    req.tools = tools.to_vec();
    let offered: Vec<String> = tools.iter().map(|t| t.name.clone()).collect();
    let mut sources = input.sources.clone();
    let mut next_n = sources.iter().map(|s| s.n).max().unwrap_or(0) + 1;
    let mut taint = input.taint.merge(Taint { meeting_text: sources.iter().any(|s| s.kind == SourceKind::Meeting), web: sources.iter().any(|s| s.kind == SourceKind::Web), ..Taint::NONE });
    let mut tools_unavailable = false;
    let mut hit_max_steps = false;
    let mut changes: Vec<ChangeRef> = Vec::new();
    let mut texts: Vec<String> = Vec::new();
    let mut rounds = 0usize;
    let mut truncated;
    let mut step = 0usize;
    // the provider's own web search (every round may search)
    let mut web_cites: Vec<folio_llm::WebCitation> = Vec::new();
    let mut web_searches = 0u32;
    let mut entry_point: Option<String> = None;
    loop {
        if cancel.is_cancelled() {
            return Err(LlmError::cancelled());
        }
        rounds += 1;
        on_event(AgentEvent::Round(rounds));
        let mut text = String::new();
        let mut continued = 0usize;
        let done = loop {
            let before = text.len();
            let r = provider.chat_later(&req, cancel, &mut |ev| {
                match ev {
                    ChatEvent::Token(t) => {
                        text.push_str(&t);
                        on_text(&t);
                    }
                    ChatEvent::Reasoning(t) => on_event(AgentEvent::Thinking(t)),
                }
            })
            .await;
            // The model hit its length limit mid-answer: ask it to go on from there, so the user gets the whole
            // answer and never a cut one (up to MAX_CONTINUATIONS times).
            if let Ok(d) = &r {
                if d.truncated && d.tool_calls.is_empty() && continued < MAX_CONTINUATIONS && !cancel.is_cancelled() {
                    folio_log::info("quill: answer cut by length, asking it to continue", &[("round", rounds.into()), ("continuation", (continued + 1).into()), ("max", MAX_CONTINUATIONS.into()), ("chars_so_far", text.chars().count().into()), ("model", folio_log::text(provider.model()))]);
                    push_continuation(&mut req, provider.kind(), &text, &text[before..], continued == 0);
                    continued += 1;
                    continue;
                }
            }
            match r {
                Err(e) if e.kind == ErrorKind::ToolsUnsupported && step == 0 && !req.tools.is_empty() => {
                    folio_log::info(
                        "quill: model or server does not support tools, repeating the question without them",
                        &[("provider", provider.kind().id().into()), ("model", folio_log::text(provider.model())), ("tools_offered", req.tools.len().into()), ("message", folio_log::text(&e.message)), ("detail", e.detail.as_deref().map(folio_log::text).into())],
                    );
                    text.clear();
                    tools_unavailable = true;
                    req.tools.clear();
                    if let (Some(sys), Some(first)) = (&input.read_only_system, req.messages.first_mut()) {
                        if first.role == folio_llm::Role::System {
                            first.content = sys.clone();
                        }
                    }
                }
                r => break r?,
            }
        };
        if cancel.is_cancelled() {
            return Err(LlmError::cancelled());
        }
        truncated = done.truncated;
        web_searches += done.web_searches;
        for c in &done.web_citations {
            if !web_cites.iter().any(|w| w.url == c.url) {
                web_cites.push(c.clone());
            }
        }
        if done.search_entry_point_html.is_some() {
            entry_point = done.search_entry_point_html.clone();
        }
        if done.tool_calls.is_empty() || req.tools.is_empty() {
            texts.push(text);
            break;
        }
        if step >= MAX_STEPS {
            folio_log::warn("quill: tool round limit reached", &[("rounds", rounds.into()), ("max", MAX_STEPS.into()), ("pending_calls", done.tool_calls.len().into())]);
            hit_max_steps = true;
            texts.push(text);
            break;
        }
        step += 1;
        req.messages.push(Message::assistant_calls(text.clone(), done.tool_calls.clone()));
        texts.push(text);
        for call in &done.tool_calls {
            if cancel.is_cancelled() {
                return Err(LlmError::cancelled());
            }
            // Old Spanish names and arguments (an old conversation, a model that remembers them) → today's.
            let call = &crate::tools::normalized(call);
            // Quill's own: the registry and the web tools (offered only when the user turned the web on).
            let own = tools::find(&call.name).is_some() || crate::web::is_web(&call.name) || crate::pictures::is_picture(&call.name);
            let summary = if own { tools::describe_call(call) } else { host.describe(call).unwrap_or_else(|| call.name.clone()) };
            if !offered.contains(&call.name) {
                folio_log::warn("quill: model asked for a tool that was not offered", &[("tool", folio_log::text(&call.name)), ("is_quill_tool", own.into()), ("valid_json", call.valid_json.into())]);
            } else if !call.valid_json {
                folio_log::info("quill: model wrote malformed tool arguments", &[("tool", folio_log::text(&call.name)), ("args_bytes", call.raw.len().into())]);
            }
            on_event(AgentEvent::ToolStarted { call_id: call.id.clone(), tool: call.name.clone(), summary });
            // Quill's own tools and the external ones the app offered this turn reach the host; nothing else does.
            let mut out = if offered.contains(&call.name) {
                host.call_later(call, taint).await
            } else if own {
                ToolOutcome::error(format!("The tool \"{}\" is not available now.", call.name))
            } else {
                ToolOutcome::error(format!("There is no tool \"{}\". Use only the ones you are offered.", call.name))
            };
            // Renumber what the tool read after everything the turn already has.
            let offset = next_n - 1;
            if !out.sources.is_empty() {
                out.content = renumber_sources(&out.content, &|k| k + offset);
                for s in &mut out.sources {
                    s.n += offset;
                }
                next_n = out.sources.iter().map(|s| s.n).max().unwrap_or(offset) + 1;
            }
            taint = taint.merge(out.taint).merge(Taint { meeting_text: out.sources.iter().any(|s| s.kind == SourceKind::Meeting), web: out.sources.iter().any(|s| s.kind == SourceKind::Web), ..Taint::NONE });
            let summary = if out.ok { folio_i18n::tr!("common-done") } else { error_message(&out.content) };
            on_event(AgentEvent::ToolFinished { call_id: call.id.clone(), ok: out.ok, summary });
            if let Some(c) = out.change.clone() {
                on_event(AgentEvent::Changed { change_id: c.change_id, action: c.action, summary: c.summary.clone() });
                changes.push(c);
            }
            req.messages.push(Message::tool_result(call.id.clone(), out.content));
            sources.extend(out.sources);
        }
    }
    let last = texts.last().map(|t| t.trim()).filter(|t| !t.is_empty());
    let raw = match last {
        Some(t) => t.to_string(),
        None => texts.iter().rev().map(|t| t.trim()).find(|t| !t.is_empty()).unwrap_or("").to_string(),
    };
    let (mut text, mut citations, unknown) = postprocess(&raw, &sources);
    // The pages the provider's own search used: sources of the turn, always listed with the answer (their terms).
    let native_search = (!web_cites.is_empty() || web_searches > 0).then(|| {
        for c in &web_cites {
            let s = Source::web(&c.url, &c.title, &c.title);
            let s = Source { n: next_n, ..s };
            next_n += 1;
            citations.push(crate::Citation { n: s.n, source: s.clone() });
            sources.push(s);
        }
        taint = taint.merge(Taint::web());
        crate::NativeSearch { engine: provider.kind().native_web_search().map(str::to_string).unwrap_or_else(|| folio_i18n::tr!("quillcore-agent-provider-search")), searches: web_searches, entry_point_html: entry_point.clone(), google_grounded: entry_point.is_some() }
    });
    if hit_max_steps {
        text = format!("{}\n\n{}", text, note_max_steps()).trim().to_string();
    }
    if tools_unavailable {
        text = format!("{text}\n\n{}", note_no_tools()).trim().to_string();
    }
    folio_log::debug(
        "quill: tool turn finished",
        &[("rounds", rounds.into()), ("changes", changes.len().into()), ("sources_total", sources.len().into()), ("tools_unavailable", tools_unavailable.into()), ("max_rounds", hit_max_steps.into()), ("truncated", truncated.into()), ("after_meeting", taint.meeting_text.into()), ("after_other_app", taint.external.into()), ("after_web", taint.web.into())],
    );
    let answer = Answer { text, citations, unknown, provider: provider.kind(), model: provider.model().to_string(), egress: provider.egress(), truncated, native_search };
    Ok(TurnResult { answer, sources, taint, tools_unavailable, rounds, hit_max_steps, changes })
}
