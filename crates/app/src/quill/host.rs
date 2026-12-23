//! The app's [`ToolHost`] for Quill's chat (docs/QUILL_ARQUITECTURA.md, «Permisos», «Cambios y deshacer»).
//!
//! It runs on the question's thread, never on the UI's:
//! - reads open the notebook for the call only and answer at once;
//! - changes are planned (store open briefly), then go through the rule of their kind of action
//!   ([`gate`]): «Siempre» applies at once unless the turn read a meeting ([`Taint`]); «Nunca» refuses with
//!   `tools::refused_message`; otherwise a permission card goes to the conversation and this thread waits on a
//!   channel until the user answers or stops the answer. Allowed changes are applied on the notebook's writer,
//!   recorded in `quill_changes` and reported to the hub so the page and the tree reload.
//!
//! The decisions are plain functions ([`gate`], [`after_decision`]) tested without a window.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, Sender};

use crate::threads::{Receiver, channel};
use web_time::Duration;

use folio_llm::{CancelToken, Embedder, ToolCall};
use folio_quill::actions::{self, Plan, PlanCtx};
use folio_quill::agent::{AgentEvent, ChangeRef, ToolHost, ToolOutcome};
use folio_quill::read_tools::{self, ReadCtx};
use folio_quill::tools::{self, Action, AppearanceChange, Decision, Rule, Taint};
use folio_store::QuillNewChange;
use futures::channel::mpsc::UnboundedSender;

use crate::writer::WriterHandle;

/// How long applying one change may take on the writer before the model is told it failed.
const APPLY_TIMEOUT: Duration = Duration::from_secs(60);

/// The appearance the app has now (set by the window every tick), for planning `cambiar_apariencia` and undoing it.
#[derive(Clone, Copy, Default)]
pub struct AppearanceNow(pub AppearanceChange);
impl gpui::Global for AppearanceNow {}

pub fn appearance_now(cx: &gpui::App) -> AppearanceChange {
    cx.try_global::<AppearanceNow>().map(|a| a.0).unwrap_or_default()
}

// ------------------------------------------------------------------ decisions

/// What happens to a planned change before the user sees anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gate {
    /// Apply now with this permission (`always`).
    Apply(&'static str),
    /// Refused by a «Nunca» rule: this goes to the model.
    Refuse(String),
    /// Show a card. `can_always`: «Permitir siempre» is offered; `tainted`: the turn read a meeting (the third
    /// button is «No», only this request).
    Ask { can_always: bool, tainted: bool },
}

/// The rule of the action, the action and what the turn read → what to do.
pub fn gate(rule: Rule, action: Action, taint: Taint) -> Gate {
    if !action.can_always() {
        // «Borrar para siempre»: every time, and never «siempre».
        return Gate::Ask { can_always: false, tainted: taint.any() };
    }
    match rule {
        Rule::Never => Gate::Refuse(tools::refused_message(action, false)),
        Rule::Always if !taint.any() => Gate::Apply("always"),
        _ => Gate::Ask { can_always: !taint.any(), tainted: taint.any() },
    }
}

/// The user answered a card: (the rule to keep, if any; the permission the change goes with, or the refusal
/// for the model). A request that came after a meeting never saves a rule, and «Borrar para siempre» neither.
pub fn after_decision(action: Action, decision: Decision, tainted: bool) -> (Option<Rule>, Result<&'static str, String>) {
    let keeps = action.can_always() && !tainted;
    match decision {
        Decision::AllowAlways if keeps => (Some(Rule::Always), Ok("always")),
        Decision::AllowAlways | Decision::AllowOnce => (None, Ok("once")),
        Decision::Never if keeps => (Some(Rule::Never), Err(tools::refused_message(action, false))),
        Decision::Never | Decision::No => (None, Err(tools::refused_message(action, true))),
    }
}

/// The third button of a card: «Nunca» (kept for the action) or «No» (only this one: after a meeting, and for
/// deleting for ever, which always asks).
pub fn third_is_no(action: Action, tainted: bool) -> bool {
    tainted || !action.can_always()
}

/// What a tainted request came after, for the card's note. The web first (it is the one that tries hardest to give
/// orders), then another app's data, then a meeting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TaintFrom {
    #[default]
    Meeting,
    App,
    Web,
}

impl TaintFrom {
    pub fn of(t: Taint) -> Self {
        if t.web {
            TaintFrom::Web
        } else if t.external && !t.meeting_text {
            TaintFrom::App
        } else {
            TaintFrom::Meeting
        }
    }
}

// ------------------------------------------------------------------ messages to the hub

/// A card the conversation shows while the question's thread waits.
#[derive(Clone, Debug)]
pub struct PermAsk {
    pub call_id: String,
    pub plan: Plan,
    pub tainted: bool,
    /// What tainted it (a meeting, another app's data, the web): the card's note says so.
    pub from: TaintFrom,
    pub can_always: bool,
    pub reply: Sender<Decision>,
}

/// What an external tool call wants (the card of `permission_card::external_card`).
#[derive(Clone, Debug, PartialEq)]
pub struct ExtAsk {
    pub server_id: String,
    /// The server's name in Ajustes.
    pub server: String,
    /// «Programa de este equipo · …» / «Remoto · host».
    pub place: String,
    pub tool: String,
    pub tool_label: String,
    pub description: String,
    pub args: Vec<(String, String)>,
    pub read_only: bool,
    pub destructive: bool,
    /// Asked through another agent (GitHub Copilot), not Quill's own model.
    pub via: Option<String>,
}

impl ExtAsk {
    pub fn of(t: &super::ext_mcp::Target, args: &serde_json::Value) -> Self {
        Self {
            server_id: t.server.id.clone(),
            server: t.server.label(),
            place: t.server.place(),
            tool: t.tool.name.clone(),
            tool_label: t.tool.label(),
            description: t.tool.description.clone(),
            args: super::ext_mcp::args_lines(args, 10),
            read_only: t.tool.read_only,
            destructive: t.tool.destructive,
            via: None,
        }
    }
}

/// A card for an external tool.
#[derive(Clone, Debug)]
pub struct ExtPermAsk {
    pub call_id: String,
    pub ask: ExtAsk,
    pub tainted: bool,
    pub from: TaintFrom,
    pub can_always: bool,
    pub reply: Sender<Decision>,
}

/// A change made and recorded.
#[derive(Clone, Debug)]
pub struct AppliedMsg {
    pub change_id: i64,
    pub call_id: String,
    pub action: Action,
    pub summary: String,
    /// Where («Lanzamiento», «Ajustes › Apariencia»…).
    pub dest: String,
    pub permission: &'static str,
    pub page_id: Option<String>,
    pub snapshot_id: Option<i64>,
    pub tree_changed: bool,
    pub undoable: bool,
    /// `cambiar_apariencia`: the app applies it.
    pub appearance: Option<AppearanceChange>,
}

#[derive(Clone, Debug)]
pub enum HostMsg {
    Event(AgentEvent),
    Ask(PermAsk),
    /// A change applied without a card («Siempre»): its tool row says so.
    Auto { call_id: String, action: Action },
    /// A change refused by a «Nunca» rule without a card.
    Refused { call_id: String, action: Action },
    Applied(AppliedMsg),
    /// «Permitir siempre» / «Nunca» on a card: keep the rule.
    Rule(Action, Rule),
    /// Quill saved, updated or forgot a memory because the user told it to (`guardar_recuerdo`,
    /// `olvidar_recuerdo`): the hub tells the user at once.
    Memory(MemoryMsg),
    /// A card for an external tool.
    AskExternal(ExtPermAsk),
    /// An external tool allowed (`true`) or refused by its rule without a card.
    AutoExternal { call_id: String, ask: ExtAsk, allowed: bool },
    /// «Permitir siempre» / «Nunca» on an external tool's card.
    ExternalRule { server_id: String, tool: String, rule: Rule },
    /// An external server was called (the «salió del equipo» line names it).
    ExternalUsed { server: String, remote: bool },
    /// A web search was sent or a page downloaded (the «salió del equipo» line says it).
    WebUsed(super::web_tools::WebUse),
}

#[derive(Clone, Debug)]
pub enum MemoryMsg {
    Saved { id: i64, text: String, replaced: Option<String> },
    Forgot { id: i64, text: String },
}

/// An external tool before the user sees anything: its rule and what the turn read.
pub fn gate_external(rule: Rule, tool: &str, server: &str, taint: Taint) -> Gate {
    match rule {
        Rule::Never => Gate::Refuse(external_refused(tool, server, false)),
        Rule::Always if !taint.any() => Gate::Apply("always"),
        _ => Gate::Ask { can_always: !taint.any(), tainted: taint.any() },
    }
}

/// The user answered an external tool's card: (the rule to keep, allowed). After a meeting or another app's data
/// nothing is kept.
pub fn after_external(decision: Decision, tainted: bool) -> (Option<Rule>, bool) {
    match decision {
        Decision::AllowAlways if !tainted => (Some(Rule::Always), true),
        Decision::AllowAlways | Decision::AllowOnce => (None, true),
        Decision::Never if !tainted => (Some(Rule::Never), false),
        Decision::Never | Decision::No => (None, false),
    }
}

/// What the model is told when an external tool is not allowed.
pub fn external_refused(tool: &str, server: &str, once: bool) -> String {
    if once {
        format!("The user did not allow using \"{tool}\" from {server} this time. Do not insist.")
    } else {
        format!("The user does not allow using \"{tool}\" from {server} (they can change it in Settings › Quill › External tools). Do not insist.")
    }
}

/// A card's answer as a log word.
fn decision_word(d: Decision) -> &'static str {
    match d {
        Decision::AllowAlways => "always",
        Decision::AllowOnce => "once",
        Decision::Never => "never",
        Decision::No => "no",
    }
}

/// Where a change lands, in a few words.
pub fn destination(p: &actions::Preview) -> String {
    use actions::Preview as P;
    let path = |v: &[String]| if v.is_empty() { folio_i18n::tr!("quillui-host-dest-root") } else { v.join(" › ") };
    match p {
        P::Blocks { page_title, .. } | P::Move { page_title, .. } | P::Icon { page_title, .. } => title_or(page_title),
        P::NewPage { parent_path, .. } => path(parent_path),
        P::Rename { before, .. } => title_or(before),
        // The card's title says what happens to them; here only which.
        P::Pages { pages, .. } => match pages.len() {
            1 => title_or(&pages[0].title),
            n => folio_i18n::tr!("quillui-host-dest-pages", n = n),
        },
        P::Settings(_) => folio_i18n::tr!("quillui-host-dest-appearance"),
    }
}

pub fn title_or(t: &str) -> String {
    if t.trim().is_empty() { folio_i18n::tr!("common-untitled") } else { t.to_string() }
}

// ------------------------------------------------------------------ the host

pub struct ChatHost {
    pub db: PathBuf,
    pub writer: WriterHandle,
    pub embedder: Option<Arc<dyn Embedder>>,
    pub conversation_id: Option<String>,
    /// Temporary chat: memory tools refuse.
    pub temporary: bool,
    pub appearance: AppearanceChange,
    /// The rules when the question started, updated by the cards of this turn.
    pub rules: std::collections::HashMap<Action, Rule>,
    pub cancel: CancelToken,
    pub tx: UnboundedSender<HostMsg>,
    /// The external tools offered this question (`ext_mcp::turn_tools`).
    pub external: super::ext_mcp::TurnTools,
    /// The web tools of this question (off unless Ajustes › Quill › Web is on; never through the Copilot bridge).
    pub web: super::web_tools::WebTurn,
}

impl ChatHost {
    fn send(&self, m: HostMsg) {
        let _ = self.tx.unbounded_send(m);
    }

    fn read(&self, call: &ToolCall) -> ToolOutcome {
        let store = match crate::opener::open_reader(&self.db) {
            Ok(s) => s,
            Err(e) => {
                crate::diag::warn("quill: read: could not open the notebook", &[("tool", crate::diag::text(&call.name)), ("error", crate::diag::err(&e))]);
                return ToolOutcome::error("Could not read the notebook.");
            }
        };
        let ctx = ReadCtx {
            embedder: self.embedder.as_deref(),
            today: crate::clock::Clock::now().today(),
            offset_at: &crate::cal_data::offset_at,
            can_read: None,
            cancel: &self.cancel,
        };
        let mut out = read_tools::run_read(&store, call, &ctx);
        // Test hook (debug): `FOLIO_QUILL_FAKE_TAINT=1` treats every read as text of a meeting, to see the cards
        // of requests that come from a meeting without recording one.
        if super::service::debug_env("FOLIO_QUILL_FAKE_TAINT").is_some() {
            out.taint.meeting_text = true;
        }
        out
    }

    /// Wait for the card's answer; stopping the answer counts as «No».
    async fn wait(&self, rx: &Receiver<Decision>) -> Decision {
        loop {
            if self.cancel.is_cancelled() {
                return Decision::No;
            }
            // In a browser it does not wait at all: the page goes on meanwhile.
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(d) => return d,
                Err(RecvTimeoutError::Timeout) if cfg!(target_arch = "wasm32") => crate::threads::pause(Duration::from_millis(100)).await,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Decision::No,
            }
        }
    }

    async fn change(&mut self, call: &ToolCall, action: Action, taint: Taint) -> ToolOutcome {
        let plan = {
            let store = match crate::opener::open_reader(&self.db) {
                Ok(s) => s,
                Err(e) => {
                    crate::diag::warn("quill: action: could not open the notebook to read", &[("action", action.id().into()), ("error", crate::diag::err(&e))]);
                    return ToolOutcome::error("Could not read the notebook.");
                }
            };
            match actions::plan(&store, call, &PlanCtx { appearance: self.appearance }) {
                Ok(p) => p,
                Err(e) => {
                    // The reason is Spanish text for the model and may name a page: only its size goes to the log.
                    crate::diag::info("quill: action cannot be planned", &[("action", action.id().into()), ("tool", crate::diag::text(&call.name)), ("reason_chars", e.chars().count().into())]);
                    return ToolOutcome::error(e);
                }
            }
        };
        let rule = self.rules.get(&action).copied().unwrap_or_default();
        let permission = match gate(rule, action, taint) {
            Gate::Refuse(m) => {
                crate::diag::info("quill: action denied by rule", &[("action", action.id().into()), ("rule", "never".into()), ("after_meeting", taint.meeting_text.into()), ("after_other_app", taint.external.into()), ("after_web", taint.web.into())]);
                self.send(HostMsg::Refused { call_id: call.id.clone(), action });
                return ToolOutcome::error(m);
            }
            Gate::Apply(p) => {
                crate::diag::debug("quill: action allowed by rule", &[("action", action.id().into()), ("rule", "always".into())]);
                self.send(HostMsg::Auto { call_id: call.id.clone(), action });
                p
            }
            Gate::Ask { can_always, tainted } => {
                let (reply, rx) = channel();
                let from = TaintFrom::of(taint);
                crate::diag::info("quill: permission requested", &[("action", action.id().into()), ("rule", match rule { Rule::Always => "always", Rule::Never => "never", _ => "ask" }.into()), ("after_meeting", taint.meeting_text.into()), ("after_other_app", taint.external.into()), ("after_web", taint.web.into()), ("can_always", can_always.into())]);
                self.send(HostMsg::Ask(PermAsk { call_id: call.id.clone(), plan: plan.clone(), tainted, from, can_always, reply }));
                let asked = web_time::Instant::now();
                let d = self.wait(&rx).await;
                let (keep, res) = after_decision(action, d, tainted);
                crate::diag::info(
                    "quill: permission answered",
                    &[("action", action.id().into()), ("answer", decision_word(d).into()), ("rule_saved", keep.map(|r| match r { Rule::Always => "always", Rule::Never => "never", _ => "ask" }).into()), ("waited_ms", crate::diag::since(asked)), ("stopped", self.cancel.is_cancelled().into())],
                );
                if let Some(r) = keep {
                    self.rules.insert(action, r);
                    self.send(HostMsg::Rule(action, r));
                }
                match res {
                    Ok(p) => p,
                    Err(m) => return ToolOutcome::error(m),
                }
            }
        };
        if self.cancel.is_cancelled() {
            return ToolOutcome::error(tools::refused_message(action, true));
        }
        let dest = destination(&plan.preview);
        let undoable = plan.undoable;
        let (conv, tool) = (self.conversation_id.clone(), call.name.clone());
        let applying = web_time::Instant::now();
        let rx = self.writer.run_job("quill-change", move |s| {
            let applied = actions::apply(s, &plan).map_err(anyhow::Error::msg)?;
            let id = s.quill_change_insert(&QuillNewChange {
                conversation_id: conv,
                message_id: None,
                client: None,
                action: plan.action.id().to_string(),
                tool,
                page_id: applied.page_id.clone(),
                summary: applied.summary.clone(),
                permission: permission.to_string(),
                undo: applied.undo.to_json(),
                snapshot_id: applied.snapshot_id,
            })?;
            Ok((id, applied))
        });
        match rx.recv_timeout(APPLY_TIMEOUT) {
            Ok(Ok((id, a))) => {
                crate::diag::info("quill: change applied", &[("action", action.id().into()), ("permission", permission.into()), ("change", id.into()), ("page", a.page_id.as_deref().map(crate::diag::text).into()), ("snapshot", a.snapshot_id.into()), ("can_undo", (undoable && !a.undo.is_none()).into()), ("ms", crate::diag::since(applying))]);
                self.send(HostMsg::Applied(AppliedMsg {
                    change_id: id,
                    call_id: call.id.clone(),
                    action,
                    summary: a.summary.clone(),
                    dest,
                    permission,
                    page_id: a.page_id.clone(),
                    snapshot_id: a.snapshot_id,
                    tree_changed: a.tree_changed,
                    undoable: undoable && !a.undo.is_none(),
                    appearance: a.appearance,
                }));
                let mut out = ToolOutcome::ok(a.for_model);
                out.change = Some(ChangeRef { change_id: id, action, summary: a.summary });
                out
            }
            Ok(Err(e)) => {
                crate::diag::warn("quill: change failed to apply", &[("action", action.id().into()), ("permission", permission.into()), ("error", crate::diag::err(&e)), ("ms", crate::diag::since(applying))]);
                ToolOutcome::error(format!("Could not make the change: {e}"))
            }
            Err(e) => {
                crate::diag::error("quill: change timed out", &[("action", action.id().into()), ("wait_ms", APPLY_TIMEOUT.into()), ("error", crate::diag::err(&e))]);
                ToolOutcome::error("Folio could not make the change in time. Try again.")
            }
        }
    }
}

impl ChatHost {
    /// `save_memory` / `forget_memory`: Quill's memory, not the notebook. No card (the user just said it),
    /// but never after the turn read a meeting or a web page, and never in a temporary chat.
    fn memory(&mut self, call: &ToolCall, taint: Taint) -> ToolOutcome {
        let refusal = memory_refusal(self.temporary, taint);
        if let Some(m) = refusal {
            return ToolOutcome::error(m);
        }
        let arg_id = |k: &str| call.arguments.get(k).and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())));
        if call.name == tools::T_FORGET_MEMORY {
            let Some(id) = arg_id("id") else { return ToolOutcome::error("Missing \"id\": the memory=… attribute of a memory source.") };
            let rx = self.writer.run_job("quill-forget", move |s| {
                let old = s.quill_memory(id)?.filter(|m| m.deleted_at.is_none());
                Ok(match old {
                    Some(m) => s.quill_memory_delete(id)?.then_some(m.text),
                    None => None,
                })
            });
            return match rx.recv_timeout(APPLY_TIMEOUT) {
                Ok(Ok(Some(text))) => {
                    crate::diag::info("quill: memory forgotten from the chat", &[("memory", id.into())]);
                    self.send(HostMsg::Memory(MemoryMsg::Forgot { id, text: text.clone() }));
                    ToolOutcome::ok(format!("Forgotten: \"{text}\"."))
                }
                Ok(Ok(None)) => ToolOutcome::error("There is no memory with that id."),
                other => {
                    match other {
                        Ok(Err(e)) => crate::diag::warn("quill: could not forget the memory", &[("memory", id.into()), ("error", crate::diag::err(&e))]),
                        Err(e) => crate::diag::warn("quill: could not forget the memory", &[("memory", id.into()), ("error", crate::diag::err(&e))]),
                        Ok(Ok(_)) => {}
                    }
                    ToolOutcome::error("Could not change the memory.")
                }
            };
        }
        let text = call.arguments.get("text").and_then(|v| v.as_str()).map(str::trim).unwrap_or("").to_string();
        if text.is_empty() {
            return ToolOutcome::error("Missing \"text\".");
        }
        if text.chars().count() > 400 {
            return ToolOutcome::error("The memory is too long: summarize it in one sentence.");
        }
        let replace = arg_id("replaces").filter(|id| *id > 0);
        let arg_s = |k: &str| call.arguments.get(k).and_then(|v| v.as_str()).map(str::to_string);
        // Without a type, something the user tells about himself counts as a current fact.
        let class = arg_s("type").as_deref().and_then(folio_quill::memory::MemoryClass::parse).unwrap_or(folio_quill::memory::MemoryClass::Fact);
        let tag = folio_quill::memory::Tag::new(Some(class), arg_s("topic").as_deref());
        // The vector, outside the writer (like the learner does).
        let vec = self.embedder.as_ref().and_then(|e| e.embed(std::slice::from_ref(&text), false, &self.cancel).ok().and_then(|mut v| v.pop()).map(|v| (e.model_id().to_string(), v)));
        let conv = self.conversation_id.clone();
        let with_vec = vec.is_some();
        let t2 = text.clone();
        let rx = self.writer.run_job("quill-remember", move |s| {
            let old = match replace {
                Some(id) => s.quill_memory(id)?.filter(|m| m.deleted_at.is_none()),
                None => None,
            };
            // A profile memory replaces the one of its topic (one city, one budget…), so they never pile up.
            let old = match (old, tag.topic.as_deref().filter(|_| class.is_profile())) {
                (None, Some(topic)) => folio_quill::memory::same_topic(s, topic)?,
                (old, _) => old,
            };
            let (id, replaced) = match old {
                Some(m) => {
                    // The user said it in the chat: it wins even over a memory edited by hand (which stays «edited»).
                    s.quill_memory_set_text(m.id, &t2, m.edited)?;
                    let mut extra = m.extra.clone();
                    tag.write(&mut extra);
                    s.quill_memory_set_extra(m.id, &extra)?;
                    (m.id, Some(m.text))
                }
                None => {
                    let m = s.quill_memory_add(&folio_store::QuillNewMemory {
                        text: t2.clone(),
                        source_kind: folio_store::MEMORY_SRC_CHAT.to_string(),
                        source_id: conv,
                        source_label: String::new(),
                        provider: None,
                        model: None,
                        pinned: false,
                        extra: tag.extra(),
                    })?;
                    (m.id, None)
                }
            };
            if let Some((model, v)) = &vec {
                s.quill_memory_set_vector(id, model, v)?;
            }
            Ok((id, replaced))
        });
        match rx.recv_timeout(APPLY_TIMEOUT) {
            Ok(Ok((id, replaced))) => {
                crate::diag::info("quill: memory from the chat", &[("memory", id.into()), ("replaces", replaced.is_some().into()), ("class", class.id().into()), ("chars", text.chars().count().into()), ("with_vector", with_vec.into())]);
                let note = match &replaced {
                    Some(old) => format!("Saved (memory {id}), replacing \"{old}\"."),
                    None => format!("Saved (memory {id})."),
                };
                self.send(HostMsg::Memory(MemoryMsg::Saved { id, text, replaced }));
                ToolOutcome::ok(note)
            }
            other => {
                match other {
                    Ok(Err(e)) => crate::diag::warn("quill: could not save the chat memory", &[("error", crate::diag::err(&e))]),
                    Err(e) => crate::diag::warn("quill: could not save the chat memory", &[("error", crate::diag::err(&e)), ("wait_ms", APPLY_TIMEOUT.into())]),
                    Ok(Ok(_)) => {}
                }
                ToolOutcome::error("Could not save to memory.")
            }
        }
    }
}

/// Why a memory write is not allowed now (`None`: it is).
pub fn memory_refusal(temporary: bool, taint: Taint) -> Option<&'static str> {
    if temporary {
        Some("This is a temporary chat: nothing is saved to memory here. Tell the user.")
    } else if taint.any() {
        Some("Quill does not save to memory what the text of a meeting, a page, a website or another app asks for: only what the user says in their message.")
    } else {
        None
    }
}

impl ChatHost {
    /// An external MCP tool: its rule or a card, then the call on the server; the result goes back marked as
    /// another app's data and taints the rest of the turn.
    async fn external_call(&mut self, call: &ToolCall, taint: Taint) -> ToolOutcome {
        let Some(target) = self.external.targets.get(&call.name).cloned() else {
            return ToolOutcome::error(format!("There is no tool \"{}\".", call.name));
        };
        if let Err(e) = folio_quill::agent::object_args(call) {
            return ToolOutcome::error(e);
        }
        let ask = ExtAsk::of(&target, &call.arguments);
        let (server, tool) = (target.server.label(), target.tool.label());
        match gate_external(target.tool.rule, &tool, &server, taint) {
            Gate::Refuse(m) => {
                self.send(HostMsg::AutoExternal { call_id: call.id.clone(), ask, allowed: false });
                return ToolOutcome::error(m);
            }
            Gate::Apply(_) => self.send(HostMsg::AutoExternal { call_id: call.id.clone(), ask, allowed: true }),
            Gate::Ask { can_always, tainted } => {
                let (reply, rx) = channel();
                let from = TaintFrom::of(taint);
                self.send(HostMsg::AskExternal(ExtPermAsk { call_id: call.id.clone(), ask, tainted, from, can_always, reply }));
                let d = self.wait(&rx).await;
                let (keep, allowed) = after_external(d, tainted);
                if let Some(r) = keep {
                    if let Some(t) = self.external.targets.values_mut().find(|t| t.server.id == target.server.id && t.tool.name == target.tool.name) {
                        t.tool.rule = r;
                    }
                    self.send(HostMsg::ExternalRule { server_id: target.server.id.clone(), tool: target.tool.name.clone(), rule: r });
                }
                if !allowed {
                    return ToolOutcome::error(external_refused(&tool, &server, keep.is_none()));
                }
            }
        }
        if self.cancel.is_cancelled() {
            return ToolOutcome::error(external_refused(&tool, &server, true));
        }
        self.send(HostMsg::ExternalUsed { server: server.clone(), remote: target.server.is_remote() });
        let started = web_time::Instant::now();
        let res = super::ext_mcp::call(&target.server, &target.tool.name, call.arguments.clone(), &self.cancel);
        match &res {
            Ok(r) => crate::diag::info(
                "quill: external tool used",
                &[("server", crate::diag::text(&target.server.id)), ("tool", crate::diag::text(&target.tool.name)), ("ok", (!r.is_error).into()), ("ms", crate::diag::since(started)), ("args_bytes", call.arguments.to_string().len().into())],
            ),
            Err(e) => crate::diag::warn(
                "quill: external tool failed",
                &[("server", crate::diag::text(&target.server.id)), ("tool", crate::diag::text(&target.tool.name)), ("ms", crate::diag::since(started)), ("error", crate::diag::text(super::ext_mcp::error_text(e)))],
            ),
        }
        match res {
            Ok(r) => {
                let block = folio_quill::prompt::external_block(&server, &target.tool.name, &r.to_text(folio_quill::external::MAX_RESULT_CHARS));
                ToolOutcome { content: block, ok: !r.is_error, sources: Vec::new(), taint: Taint::app(), change: None }
            }
            Err(e) => ToolOutcome::error(format!("Could not use \"{tool}\" from {server}: {}", super::ext_mcp::error_text(&e))),
        }
    }
}

impl ToolHost for ChatHost {
    fn describe(&self, call: &ToolCall) -> Option<String> {
        self.external.targets.get(&call.name).map(|t| folio_quill::external::describe(&t.server.label(), &t.tool.label()))
    }

    fn call(&mut self, call: &ToolCall, taint: Taint) -> ToolOutcome {
        folio_llm::at_once(self.call_later(call, taint)).unwrap_or_else(|| ToolOutcome::error("Not available now."))
    }

    fn call_later<'a>(&'a mut self, call: &'a ToolCall, taint: Taint) -> std::pin::Pin<Box<dyn Future<Output = ToolOutcome> + 'a>> {
        Box::pin(async move {
            let started = web_time::Instant::now();
            let kind = if folio_quill::external::is_external(&call.name) {
                "external"
            } else if folio_quill::web::is_web(&call.name) {
                "web"
            } else if tools::is_memory_write(&call.name) {
                "memory"
            } else if tools::find(&call.name).and_then(|t| t.action).is_some() {
                "change"
            } else {
                "read"
            };
            // Arguments can hold what the user asked: only their size and whether they parsed.
            crate::diag::debug(
                "quill: tool requested by the model",
                &[("tool", crate::diag::text(&call.name)), ("kind", kind.into()), ("args_bytes", call.arguments.to_string().len().into()), ("valid_json", call.valid_json.into()), ("after_meeting", taint.meeting_text.into()), ("after_other_app", taint.external.into()), ("after_web", taint.web.into())],
            );
            let out = if kind == "external" {
                self.external_call(call, taint).await
            } else if kind == "web" {
                let tx = self.tx.clone();
                self.web.call(call, &self.cancel, &mut |u| {
                    let _ = tx.unbounded_send(HostMsg::WebUsed(u));
                })
            } else if kind == "memory" {
                self.memory(call, taint)
            } else {
                match tools::find(&call.name).and_then(|t| t.action) {
                    None => self.read(call),
                    Some(action) => self.change(call, action, taint).await,
                }
            };
            let fields: [(&'static str, crate::diag::Value); 6] = [
                ("tool", crate::diag::text(&call.name)),
                ("kind", kind.into()),
                ("ok", out.ok.into()),
                ("result_bytes", out.content.len().into()),
                ("sources", out.sources.len().into()),
                ("ms", crate::diag::since(started)),
            ];
            if out.ok {
                crate::diag::debug("quill: tool finished", &fields);
            } else {
                crate::diag::info("quill: tool finished with error", &fields);
            }
            out
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLEAN: Taint = Taint::NONE;
    const MEETING: Taint = Taint { meeting_text: true, ..Taint::NONE };
    const FROM_APP: Taint = Taint { external: true, ..Taint::NONE };

    #[test]
    fn quill_host_external_tools_gate_like_changes() {
        assert_eq!(gate_external(Rule::Always, "search", "Jira", CLEAN), Gate::Apply("always"));
        assert_eq!(gate_external(Rule::Ask, "search", "Jira", CLEAN), Gate::Ask { can_always: true, tainted: false });
        // after another app's data (or a meeting) «Siempre» still asks
        assert_eq!(gate_external(Rule::Always, "search", "Jira", FROM_APP), Gate::Ask { can_always: false, tainted: true });
        assert_eq!(gate_external(Rule::Always, "search", "Jira", MEETING), Gate::Ask { can_always: false, tainted: true });
        match gate_external(Rule::Never, "search", "Jira", CLEAN) {
            Gate::Refuse(m) => assert!(m.contains("External tools") && m.contains("\"search\" from Jira"), "{m}"),
            g => panic!("{g:?}"),
        }
        assert_eq!(after_external(Decision::AllowAlways, false), (Some(Rule::Always), true));
        assert_eq!(after_external(Decision::AllowAlways, true), (None, true));
        assert_eq!(after_external(Decision::Never, false), (Some(Rule::Never), false));
        assert_eq!(after_external(Decision::No, true), (None, false));
        // another app's data counts for the memory too
        assert!(memory_refusal(false, FROM_APP).unwrap().contains("another app"));
        // and a change asked after it is tainted
        assert_eq!(gate(Rule::Always, Action::EditPage, FROM_APP), Gate::Ask { can_always: false, tainted: true });
    }

    #[test]
    fn quill_host_after_the_web_asks_with_the_web_card() {
        let web = Taint { web: true, ..Taint::NONE };
        assert_eq!(gate(Rule::Always, Action::Trash, web), Gate::Ask { can_always: false, tainted: true });
        assert!(third_is_no(Action::Trash, true));
        assert_eq!(TaintFrom::of(web), TaintFrom::Web);
        assert_eq!(TaintFrom::of(Taint { web: true, external: true, meeting_text: true }), TaintFrom::Web);
        assert_eq!(TaintFrom::of(FROM_APP), TaintFrom::App);
        assert_eq!(TaintFrom::of(MEETING), TaintFrom::Meeting);
        assert!(memory_refusal(false, web).unwrap().contains("web"));
    }

    #[test]
    fn quill_host_memory_only_from_the_user() {
        assert_eq!(memory_refusal(false, CLEAN), None);
        assert!(memory_refusal(false, MEETING).unwrap().contains("meeting"));
        assert!(memory_refusal(true, CLEAN).unwrap().contains("temporary"));
    }

    #[test]
    fn quill_host_rules_decide_before_asking() {
        assert_eq!(gate(Rule::Always, Action::EditPage, CLEAN), Gate::Apply("always"));
        assert_eq!(gate(Rule::Ask, Action::EditPage, CLEAN), Gate::Ask { can_always: true, tainted: false });
        match gate(Rule::Never, Action::Trash, CLEAN) {
            Gate::Refuse(m) => assert!(m.contains("Settings › Quill › Permissions"), "{m}"),
            g => panic!("{g:?}"),
        }
        // after reading a meeting «Siempre» still asks, without «siempre»
        assert_eq!(gate(Rule::Always, Action::EditPage, MEETING), Gate::Ask { can_always: false, tainted: true });
        // «Nunca» stays «Nunca» even then
        assert!(matches!(gate(Rule::Never, Action::EditPage, MEETING), Gate::Refuse(_)));
        // deleting for ever always asks, whatever the rule
        for r in [Rule::Always, Rule::Never, Rule::Ask] {
            assert_eq!(gate(r, Action::DeleteForever, CLEAN), Gate::Ask { can_always: false, tainted: false });
        }
    }

    #[test]
    fn quill_host_answers_keep_rules_only_when_they_may() {
        assert_eq!(after_decision(Action::EditPage, Decision::AllowAlways, false), (Some(Rule::Always), Ok("always")));
        assert_eq!(after_decision(Action::EditPage, Decision::AllowOnce, false), (None, Ok("once")));
        let (keep, res) = after_decision(Action::Trash, Decision::Never, false);
        assert_eq!(keep, Some(Rule::Never));
        assert!(res.unwrap_err().contains("does not allow"));
        // tainted: nothing is kept, «No» refuses only this one
        assert_eq!(after_decision(Action::EditPage, Decision::AllowAlways, true), (None, Ok("once")));
        let (keep, res) = after_decision(Action::EditPage, Decision::No, true);
        assert_eq!(keep, None);
        assert!(res.unwrap_err().contains("did not allow this change"));
        // deleting for ever: never kept
        assert_eq!(after_decision(Action::DeleteForever, Decision::AllowOnce, false), (None, Ok("once")));
        assert_eq!(after_decision(Action::DeleteForever, Decision::Never, false).0, None);
        assert!(third_is_no(Action::DeleteForever, false) && third_is_no(Action::EditPage, true) && !third_is_no(Action::EditPage, false));
    }

    /// The whole host against a real notebook: a card answered «Permitir una vez» applies and records the change;
    /// «Nunca» refuses and keeps the rule; a later call of that kind is refused without a card.
    #[test]
    fn quill_host_applies_after_the_card_and_records_the_change() {
        let d = tempfile::TempDir::new().unwrap();
        let info = crate::opener::create_notebook(d.path(), "Host", "leaf", None, false).unwrap().info;
        let writer = WriterHandle::spawn(&info.db, crate::writer::WriterOptions::default()).unwrap();
        let page = crate::opener::open_reader(&info.db).unwrap().page_tree().unwrap()[0].meta.id.clone();
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<HostMsg>();
        let mut host = ChatHost {
            db: info.db.clone(),
            writer: writer.clone(),
            embedder: None,
            conversation_id: None,
            temporary: false,
            appearance: AppearanceChange::default(),
            rules: Default::default(),
            cancel: CancelToken::new(),
            tx,
            external: Default::default(),
            web: Default::default(),
        };
        let call = |name: &str, args: serde_json::Value| ToolCall { id: format!("c-{name}"), name: name.into(), arguments: args, raw: String::new(), valid_json: true };
        // the user answers from another thread, as the UI would
        let answerer = std::thread::spawn(move || {
            let mut seen = Vec::new();
            let mut answers = vec![Decision::AllowOnce, Decision::Never];
            while let Some(m) = futures::executor::block_on(futures::StreamExt::next(&mut rx)) {
                if let HostMsg::Ask(a) = &m {
                    let _ = a.reply.send(answers.remove(0));
                }
                let done = matches!(m, HostMsg::Refused { .. });
                seen.push(m);
                if done {
                    break;
                }
            }
            seen
        });
        let out = host.call(&call(tools::T_ADD_BLOCKS, serde_json::json!({"page": page, "markdown": "Hola desde Quill"})), CLEAN);
        assert!(out.ok, "{}", out.content);
        let ch = out.change.clone().unwrap();
        let row = crate::opener::open_reader(&info.db).unwrap().quill_change(ch.change_id).unwrap().unwrap();
        assert_eq!((row.permission.as_str(), row.state.as_str()), ("once", folio_store::CHANGE_APPLIED));
        assert!(row.snapshot_id.is_some(), "a history snapshot was taken first");
        // «Nunca» → refused, rule kept
        let out = host.call(&call(tools::T_RENAME_PAGE, serde_json::json!({"page": page, "title": "Otro"})), CLEAN);
        assert!(!out.ok && out.change.is_none());
        assert_eq!(host.rules.get(&Action::OrganizePages), Some(&Rule::Never));
        // the same kind again: no card
        let out = host.call(&call(tools::T_SET_ICON, serde_json::json!({"page": page, "icon": "🌿"})), CLEAN);
        assert!(!out.ok);
        let seen = answerer.join().unwrap();
        assert_eq!(seen.iter().filter(|m| matches!(m, HostMsg::Ask(_))).count(), 2);
        assert!(seen.iter().any(|m| matches!(m, HostMsg::Applied(a) if a.change_id == ch.change_id && a.undoable)));
        assert!(seen.iter().any(|m| matches!(m, HostMsg::Rule(Action::OrganizePages, Rule::Never))));
        // reads never ask
        let out = host.call(&call(tools::T_READ_PAGE, serde_json::json!({"page": page})), CLEAN);
        assert!(out.ok && out.content.contains("Hola desde Quill"), "{}", out.content);
    }

    /// Stopping the answer while a card waits refuses it.
    #[test]
    fn quill_host_cancel_denies_the_waiting_card() {
        let d = tempfile::TempDir::new().unwrap();
        let info = crate::opener::create_notebook(d.path(), "Host", "leaf", None, false).unwrap().info;
        let writer = WriterHandle::spawn(&info.db, crate::writer::WriterOptions::default()).unwrap();
        let page = crate::opener::open_reader(&info.db).unwrap().page_tree().unwrap()[0].meta.id.clone();
        let (tx, _rx) = futures::channel::mpsc::unbounded::<HostMsg>();
        let cancel = CancelToken::new();
        let mut host = ChatHost { db: info.db.clone(), writer, embedder: None, conversation_id: None, temporary: false, appearance: Default::default(), rules: Default::default(), cancel: cancel.clone(), tx, external: Default::default(), web: Default::default() };
        let c2 = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            c2.cancel();
        });
        let call = ToolCall { id: "x".into(), name: tools::T_MOVE_TO_TRASH.into(), arguments: serde_json::json!({"page": page}), raw: String::new(), valid_json: true };
        let out = host.call(&call, CLEAN);
        assert!(!out.ok && out.change.is_none());
        assert!(!crate::opener::open_reader(&info.db).unwrap().quill_page_info(&page).unwrap().unwrap().trashed);
    }
}
