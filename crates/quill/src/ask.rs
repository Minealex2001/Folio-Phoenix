//! One question → one answer: builds the prompt, streams from the provider (the store is NOT locked
//! meanwhile), and post-processes: only `[n]` markers of real sources survive, `citations` lists them in
//! order of first use, `unknown` is set when the answer is Quill's «no lo sé».
//!
//! Note: `on_token` receives the raw stream (it may contain a marker that is dropped at the end); the
//! app shows [`Answer::text`] once the answer ends.

use folio_llm::{CancelToken, ChatEvent, ChatProvider, ChatRequest, Egress, LlmError, ProviderKind, ToolSpec, now};
use serde_json::{Value, json};

use crate::agent::{AgentEvent, ToolHost, TurnInput, TurnResult, run_turn_later};
use crate::prompt::{UNKNOWN, build_messages, build_messages_tools, system_prompt};
use crate::tools::Taint;
use crate::{Answer, Citation, Source, SourceKind, Turn};

#[derive(Clone, Debug, PartialEq)]
pub struct AskOptions {
    pub max_tokens: u32,
    pub temperature: f32,
    /// Characters of earlier turns kept in the prompt. Unlimited by default: the app plans the history with the
    /// model's context (`budget::Need::plan`) and passes only the turns that go whole.
    pub history_chars: usize,
    /// The summary of the turns that no longer go whole (`budget::summarize`), put in the system prompt.
    pub summary: Option<String>,
    /// The context the model runs with, for providers that take it per request (Ollama's `num_ctx`).
    pub context_tokens: Option<u32>,
    /// Pictures the user attached to this question (sent with it; earlier turns' pictures are not sent again).
    pub images: Vec<folio_llm::ImagePart>,
    /// The user's profile from the memory (`memory::profile`), always in the system prompt. Empty in a temporary chat.
    pub profile: Vec<crate::memory::ProfileFact>,
    /// The user's own instructions for the chat ([`crate::prompt::own_block`]). Empty: none.
    pub own: String,
    /// What this question changes of how Quill works (plan mode), at the end of the system prompt.
    pub mode: String,
    /// The model is an agent that brings its own tools (GitHub Copilot with «Dejar que Copilot use herramientas»):
    /// rule 4 says it may use them and that Folio asks first ([`crate::prompt::agent_tools_rule`]).
    pub agent_tools: bool,
    /// With `agent_tools`: the agent also has Quill's own tools (served by Folio, [`crate::prompt::AGENT_SERVER`]), so
    /// rule 4 is [`crate::prompt::agent_folio_rule`] and the sources carry their ids (`page=…`, `block=…`).
    pub agent_folio: bool,
    /// Let the provider search the web by itself in this turn (`ChatRequest::native_web_search`; Claude, the fake).
    pub native_web_search: bool,
    /// The city of what is asked, only its name, for whoever searches the web ([`crate::prompt::web_tool_rules`]).
    pub city: Option<String>,
    /// What the question itself already carries that cannot give orders (a text copied from another program).
    pub taint: Taint,
}

impl Default for AskOptions {
    fn default() -> Self {
        Self { max_tokens: 4096, temperature: 0.2, history_chars: usize::MAX, summary: None, context_tokens: None, images: Vec::new(), profile: Vec::new(), own: String::new(), mode: String::new(), agent_tools: false, agent_folio: false, native_web_search: false, city: None, taint: Taint::NONE }
    }
}

impl AskOptions {
    /// Room for the answer: a quarter of the model's context from 16K (at most 8K tokens); a fifth below it (at
    /// least 768), where the instructions and the tools already take most of it (`budget`). A longer answer goes on
    /// by itself (`agent::MAX_CONTINUATIONS`), so the user never gets half an answer.
    pub fn for_context(context_tokens: usize) -> Self {
        let max = if context_tokens >= 16_384 { (context_tokens / 4).min(8192) } else { (context_tokens / 5).max(768) };
        Self { max_tokens: max as u32, ..Self::default() }
    }
}

/// [`answer_with`] with the default options. `today` = days since 1970-01-01 in the user's zone.
pub fn answer(
    provider: &dyn ChatProvider,
    question: &str,
    history: &[Turn],
    sources: &[Source],
    today: i64,
    cancel: &CancelToken,
    on_token: &mut dyn FnMut(&str),
) -> Result<Answer, LlmError> {
    answer_with(provider, question, history, sources, today, &AskOptions::default(), cancel, on_token)
}

#[allow(clippy::too_many_arguments)]
pub fn answer_with(
    provider: &dyn ChatProvider,
    question: &str,
    history: &[Turn],
    sources: &[Source],
    today: i64,
    opts: &AskOptions,
    cancel: &CancelToken,
    on_token: &mut dyn FnMut(&str),
) -> Result<Answer, LlmError> {
    answer_with_more(provider, question, history, sources, today, opts, &Vec::new, cancel, on_token)
}

/// [`answer_with`] for an agent that reads with Folio's tools while it answers: `more()`, asked once the answer is
/// complete, gives what those reads found (numbered after `sources`), so their `[n]` markers become citations too.
#[allow(clippy::too_many_arguments)]
pub fn answer_with_more(
    provider: &dyn ChatProvider,
    question: &str,
    history: &[Turn],
    sources: &[Source],
    today: i64,
    opts: &AskOptions,
    more: &dyn Fn() -> Vec<Source>,
    cancel: &CancelToken,
    on_token: &mut dyn FnMut(&str),
) -> Result<Answer, LlmError> {
    now(answer_with_more_later(provider, question, history, sources, today, opts, more, cancel, on_token))
}

/// [`answer_with_more`], waited for (the only way in a browser).
#[allow(clippy::too_many_arguments)]
pub async fn answer_with_more_later(
    provider: &dyn ChatProvider,
    question: &str,
    history: &[Turn],
    sources: &[Source],
    today: i64,
    opts: &AskOptions,
    more: &dyn Fn() -> Vec<Source>,
    cancel: &CancelToken,
    on_token: &mut dyn FnMut(&str),
) -> Result<Answer, LlmError> {
    let mut messages = build_messages(question, history, sources, today, opts.history_chars);
    if opts.agent_tools
        && let Some(sys) = messages.first_mut().filter(|m| m.role == folio_llm::Role::System)
    {
        sys.content = crate::prompt::with_agent_tools(&sys.content, opts.agent_folio);
    }
    if opts.agent_tools
        && opts.agent_folio
        && let Some(last) = messages.last_mut().filter(|m| m.role == folio_llm::Role::User)
    {
        // the ids the agent needs to change something with Folio's tools
        last.content = format!("{}{}", crate::prompt::sources_block_ids(sources), crate::prompt::question_line(question));
    }
    crate::prompt::add_own(&mut messages, &opts.own);
    crate::prompt::add_profile(&mut messages, &opts.profile);
    add_summary(&mut messages, opts.summary.as_deref());
    add_mode(&mut messages, &opts.mode);
    crate::prompt::attach_images(&mut messages, &opts.images);
    let mut req = ChatRequest { messages, max_tokens: opts.max_tokens, temperature: opts.temperature, context_tokens: opts.context_tokens, ..Default::default() };
    let mut raw = String::new();
    let mut continued = 0usize;
    let done = loop {
        let before = raw.len();
        let done = provider.chat_later(&req, cancel, &mut |ev| {
            if let ChatEvent::Token(t) = ev {
                raw.push_str(&t);
                on_token(&t);
            }
        })
        .await?;
        if done.truncated && continued < crate::agent::MAX_CONTINUATIONS && !cancel.is_cancelled() {
            crate::agent::push_continuation(&mut req, provider.kind(), &raw, &raw[before..], continued == 0);
            continued += 1;
            continue;
        }
        break done;
    };
    if cancel.is_cancelled() {
        return Err(LlmError::cancelled());
    }
    let extra = more();
    let all: Vec<Source> = if extra.is_empty() { sources.to_vec() } else { sources.iter().cloned().chain(extra).collect() };
    let (text, citations, unknown) = postprocess(&raw, &all);
    Ok(Answer { text, citations, unknown, provider: provider.kind(), model: provider.model().to_string(), egress: provider.egress(), truncated: done.truncated, native_search: None })
}

/// One question with tools: the same prompt as [`answer_with`] (with the tool rules and the ids of the sources),
/// then [`run_turn`]. `tools` is what the turn offers (`tools::specs()`, or `tools::read_specs()` when changes
/// are off); `host` runs the calls. A model without tools is retried with the read-only prompt.
#[allow(clippy::too_many_arguments)]
pub fn answer_with_tools(
    provider: &dyn ChatProvider,
    question: &str,
    history: &[Turn],
    sources: &[Source],
    today: i64,
    opts: &AskOptions,
    tools: &[ToolSpec],
    host: &mut dyn ToolHost,
    cancel: &CancelToken,
    on_token: &mut dyn FnMut(&str),
    on_event: &mut dyn FnMut(AgentEvent),
) -> Result<TurnResult, LlmError> {
    now(answer_with_tools_later(provider, question, history, sources, today, opts, tools, host, cancel, on_token, on_event))
}

/// [`answer_with_tools`], waited for (the only way in a browser).
#[allow(clippy::too_many_arguments)]
pub async fn answer_with_tools_later(
    provider: &dyn ChatProvider,
    question: &str,
    history: &[Turn],
    sources: &[Source],
    today: i64,
    opts: &AskOptions,
    tools: &[ToolSpec],
    host: &mut dyn ToolHost,
    cancel: &CancelToken,
    on_token: &mut dyn FnMut(&str),
    on_event: &mut dyn FnMut(AgentEvent),
) -> Result<TurnResult, LlmError> {
    let mut messages = build_messages_tools(question, history, sources, today, opts.history_chars);
    crate::prompt::add_own(&mut messages, &opts.own);
    crate::prompt::add_profile(&mut messages, &opts.profile);
    add_summary(&mut messages, opts.summary.as_deref());
    add_mode(&mut messages, &opts.mode);
    crate::prompt::attach_images(&mut messages, &opts.images);
    if tools.iter().any(|t| crate::external::is_external(&t.name))
        && let Some(sys) = messages.first_mut().filter(|m| m.role == folio_llm::Role::System)
        && let Some(at) = sys.content.find(&crate::prompt::tool_rules())
    {
        sys.content.insert_str(at + crate::prompt::tool_rules().len(), &format!("\n{}", crate::prompt::external_tool_rules()));
    }
    if (opts.native_web_search || tools.iter().any(|t| crate::web::is_web(&t.name)))
        && let Some(sys) = messages.first_mut().filter(|m| m.role == folio_llm::Role::System)
        && let Some(at) = sys.content.find(&crate::prompt::tool_rules())
    {
        sys.content.insert_str(at + crate::prompt::tool_rules().len(), &format!("\n{}", crate::prompt::web_tool_rules(opts.city.as_deref(), opts.native_web_search)));
    }
    let summary = opts.summary.as_deref().map(crate::budget::summary_block).unwrap_or_default();
    let input = TurnInput {
        request: ChatRequest {
            messages,
            max_tokens: opts.max_tokens,
            temperature: opts.temperature,
            context_tokens: opts.context_tokens,
            native_web_search: opts.native_web_search,
            ..Default::default()
        },
        sources: sources.to_vec(),
        taint: opts.taint,
        read_only_system: Some(system_prompt(today) + &crate::prompt::own_block(&opts.own) + &crate::prompt::profile_block(&opts.profile) + &summary + &opts.mode),
    };
    run_turn_later(provider, &input, tools, host, cancel, on_token, on_event).await
}

fn add_mode(messages: &mut [folio_llm::Message], mode: &str) {
    if let Some(sys) = messages.first_mut().filter(|m| m.role == folio_llm::Role::System) {
        sys.content.push_str(mode);
    }
}

/// Append the conversation's summary to the system message.
pub fn add_summary(msgs: &mut [folio_llm::Message], summary: Option<&str>) {
    let Some(s) = summary.filter(|s| !s.trim().is_empty()) else { return };
    if let Some(first) = msgs.first_mut().filter(|m| m.role == folio_llm::Role::System) {
        first.content.push_str(&crate::budget::summary_block(s));
    }
}

/// Keep only markers of existing sources (`[1]`, `[1, 3]`, `[1][3]`; a marker with no valid number is
/// removed), list the cited sources in order of first use, and tell whether the answer is «no lo sé».
pub fn postprocess(raw: &str, sources: &[Source]) -> (String, Vec<Citation>, bool) {
    let valid = |n: u32| sources.iter().find(|s| s.n == n);
    let mut out = String::with_capacity(raw.len());
    let mut cited: Vec<u32> = Vec::new();
    let mut rest = raw;
    while let Some(i) = rest.find('[') {
        let after = &rest[i + 1..];
        let inner_end = after.find(']');
        let marker = inner_end.and_then(|e| {
            let inner = &after[..e];
            // Digits, or a made-up marker for the profile («[perfil]», «[memoria]»), which is dropped.
            let word = inner.trim().to_lowercase();
            let made_up = word.starts_with("perfil") || word.starts_with("memoria") || word == "recuerdo" || word.starts_with("profile") || word == "memory";
            let ok = made_up || (!inner.trim().is_empty() && inner.chars().all(|c| c.is_ascii_digit() || c == ',' || c == ' ' || c == ';'));
            // `[2](url)` is a Markdown link, not a citation.
            let link = after[e + 1..].starts_with('(');
            (ok && !link).then_some((e, inner))
        });
        match marker {
            Some((e, inner)) => {
                let nums: Vec<u32> = inner.split([',', ' ', ';']).filter_map(|t| t.parse().ok()).filter(|n| valid(*n).is_some()).collect();
                if nums.is_empty() {
                    out.push_str(rest[..i].trim_end_matches(' '));
                } else {
                    out.push_str(&rest[..i]);
                    for n in &nums {
                        out.push_str(&format!("[{n}]"));
                        if !cited.contains(n) {
                            cited.push(*n);
                        }
                    }
                }
                rest = &after[e + 1..];
            }
            None => {
                out.push_str(&rest[..i + 1]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    let text = out.trim().to_string();
    let citations: Vec<Citation> = cited.iter().filter_map(|n| valid(*n).map(|s| Citation { n: *n, source: s.clone() })).collect();
    let unknown = citations.is_empty() && is_unknown(&text);
    (text, citations, unknown)
}

fn fold(s: &str) -> String {
    s.chars()
        .filter_map(|c| {
            let c = c.to_lowercase().next().unwrap_or(c);
            Some(match c {
                'á' => 'a',
                'é' => 'e',
                'í' => 'i',
                'ó' => 'o',
                'ú' => 'u',
                c if c.is_alphanumeric() || c == ' ' => c,
                _ => return None,
            })
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The answer says Quill's «no lo sé» (punctuation, case and accents aside).
pub fn is_unknown(text: &str) -> bool {
    let t = fold(text);
    [UNKNOWN.to_string(), crate::prompt::unknown(), crate::prompt::UNKNOWN_EN.to_string()].iter().any(|raw| {
        let u = fold(raw);
        t == u || (t.starts_with(&u) && t.len() < u.len() + 40)
    })
}

// ------------------------------------------------------------------ JSON for quill_messages

/// Citations as stored in `quill_messages.citations`.
pub fn citations_to_json(c: &[Citation]) -> Value {
    Value::Array(
        c.iter()
            .map(|c| {
                let s = &c.source;
                json!({
                    "n": c.n,
                    "kind": s.kind.id(),
                    "pageId": s.page_id,
                    "blockId": s.block_id,
                    "eventId": s.event_id,
                    "title": s.title,
                    "text": s.text,
                    "openPage": s.from_open_page,
                    "attached": s.attached,
                    "dates": s.dates,
                    "notebook": s.notebook.as_ref().map(|n| json!({ "id": n.id, "name": n.name })),
                })
            })
            .collect(),
    )
}

/// The inverse of [`citations_to_json`] (unreadable entries are skipped).
pub fn citations_from_json(v: &Value) -> Vec<Citation> {
    let s = |o: &Value, k: &str| o.get(k).and_then(Value::as_str).map(str::to_string);
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|o| {
            let n = o.get("n")?.as_u64()? as u32;
            Some(Citation {
                n,
                source: Source {
                    n,
                    kind: SourceKind::from_id(o.get("kind")?.as_str()?)?,
                    page_id: s(o, "pageId"),
                    block_id: s(o, "blockId"),
                    event_id: s(o, "eventId"),
                    title: s(o, "title").unwrap_or_default(),
                    text: s(o, "text").unwrap_or_default(),
                    from_open_page: o.get("openPage").and_then(Value::as_bool).unwrap_or(false),
                    attached: o.get("attached").and_then(Value::as_bool).unwrap_or(false),
                    dates: s(o, "dates").unwrap_or_default(),
                    notebook: o.get("notebook").and_then(|n| Some(crate::wide::Far { id: s(n, "id")?, name: s(n, "name")? })),
                },
            })
        })
        .collect()
}

/// Egress as stored in `quill_messages.egress`.
pub fn egress_to_json(e: &Egress) -> Value {
    match e {
        Egress::Local => json!({"kind": "local"}),
        Egress::Network { host } => json!({"kind": "network", "host": host}),
        Egress::Cloud { provider } => json!({"kind": "cloud", "provider": provider.id()}),
    }
}

pub fn egress_from_json(v: &Value) -> Option<Egress> {
    Some(match v.get("kind")?.as_str()? {
        "local" => Egress::Local,
        "network" => Egress::Network { host: v.get("host")?.as_str()?.to_string() },
        "cloud" => Egress::Cloud { provider: ProviderKind::from_id(v.get("provider")?.as_str()?)? },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(n: u32) -> Source {
        Source { n, kind: SourceKind::Page, page_id: Some(format!("p{n}")), block_id: None, event_id: None, title: format!("T{n}"), text: "x".into(), from_open_page: false, attached: false, dates: String::new(), notebook: None }
    }

    #[test]
    fn invalid_markers_are_dropped_and_citations_ordered() {
        let s = vec![src(1), src(2), src(3)];
        let (t, c, u) = postprocess("El lunes [2] y el martes [7]. Ambos [3, 9][1]. Ver [enlace](https://x) y [nota].", &s);
        assert_eq!(t, "El lunes [2] y el martes. Ambos [3][1]. Ver [enlace](https://x) y [nota].");
        assert_eq!(c.iter().map(|c| c.n).collect::<Vec<_>>(), vec![2, 3, 1]);
        assert!(!u);
        assert_eq!(c[0].source.page_id.as_deref(), Some("p2"));
    }

    /// An agent answering with Folio's tools: rule 4 names them, the sources carry their ids, and what its reads found
    /// (numbered after the sources) is cited too.
    #[test]
    fn agent_with_folio_tools_gets_ids_and_cites_its_reads() {
        use folio_llm::ChatDone;
        use std::sync::Mutex;
        struct Rec(Mutex<Vec<folio_llm::Message>>);
        impl ChatProvider for Rec {
            fn kind(&self) -> ProviderKind {
                ProviderKind::Copilot
            }
            fn egress(&self) -> Egress {
                Egress::Cloud { provider: ProviderKind::Copilot }
            }
            fn model(&self) -> &str {
                "x"
            }
            fn chat(&self, req: &ChatRequest, _c: &CancelToken, on: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError> {
                *self.0.lock().unwrap() = req.messages.clone();
                on(ChatEvent::Token("Sí [1] y también [2].".into()));
                Ok(ChatDone::default())
            }
            fn list_models(&self) -> Result<Vec<String>, LlmError> {
                Ok(Vec::new())
            }
        }
        let p = Rec(Mutex::default());
        let opts = AskOptions { agent_tools: true, agent_folio: true, ..AskOptions::default() };
        let a = answer_with_more(&p, "¿y?", &[], &[src(1)], 20_000, &opts, &|| vec![src(2)], &CancelToken::new(), &mut |_| {}).unwrap();
        assert_eq!(a.citations.iter().map(|c| c.n).collect::<Vec<_>>(), vec![1, 2]);
        let m = p.0.lock().unwrap().clone();
        assert!(m[0].content.contains("folioquill-read_page") && !m[0].content.contains("You can only read"));
        assert!(m.last().unwrap().content.contains("page=\"p1\""), "{}", m.last().unwrap().content);
        // without Folio's tools: no ids, rule 4 says it cannot change the notebook, a read it did not make is not cited
        let opts = AskOptions { agent_tools: true, ..AskOptions::default() };
        let a = answer_with(&p, "¿y?", &[], &[src(1)], 20_000, &opts, &CancelToken::new(), &mut |_| {}).unwrap();
        assert_eq!(a.citations.len(), 1);
        let m = p.0.lock().unwrap().clone();
        assert!(m[0].content.contains("you cannot create") && !m.last().unwrap().content.contains("page="));
    }

    #[test]
    fn unknown_is_recognised() {
        let (t, c, u) = postprocess(" No lo sé: la libreta no lo dice. ", &[src(1)]);
        assert_eq!(t, UNKNOWN);
        assert!(c.is_empty() && u);
        assert!(is_unknown("no lo se, la libreta no lo dice"));
        assert!(!postprocess("Sí, el lunes [1].", &[src(1)]).2);
        // «no lo sé» with an invented source number is still «no lo sé»
        assert!(postprocess("No lo sé: la libreta no lo dice. [4]", &[src(1)]).2);
        assert!(is_unknown("I don't know: the notebook doesn't say."));
    }

    #[test]
    fn json_round_trips() {
        let c = vec![Citation { n: 2, source: src(2) }];
        assert_eq!(citations_from_json(&citations_to_json(&c)), c);
        for e in [Egress::Local, Egress::Network { host: "192.168.1.2".into() }, Egress::Cloud { provider: ProviderKind::Anthropic }] {
            assert_eq!(egress_from_json(&egress_to_json(&e)), Some(e));
        }
    }
}
