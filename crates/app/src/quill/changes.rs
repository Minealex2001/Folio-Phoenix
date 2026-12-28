//! What Quill did in a turn (mockup frames f-perm and f-chg): the tool rows (spinner, ✓, ✗ with a short line per
//! call), the permission cards in order, and after a turn that changed something the list of changes with
//! «Deshacer» per change, «Deshacer todo», «Rehacer» after undoing and «Ver historial».
//!
//! The tool rows and the cards' outcomes are kept with the answer (`quill_messages.extra.acts`); the changes and
//! their state live in `quill_changes`, so reopening a conversation shows them as they are.

use std::rc::Rc;

use folio_i18n::{tr, tr_static};
use folio_quill::actions::{self, UndoCtx, UndoOutcome};
use folio_quill::agent::AgentEvent;
use folio_quill::tools::{Action, Decision, Rule};
use folio_store::{CHANGE_APPLIED, CHANGE_CONFLICT, CHANGE_UNDONE, QuillChange};
use folio_ui::Tokens;
use folio_ui::motion::{Edge, fade_in, replay_id, slide_in};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, px, relative};
use serde_json::{Value, json};

use folio_quill::permits::{res_from, res_id};

use super::host::{ExtAsk, ExtPermAsk, HostMsg, PermAsk, WebAsk, WebPermAsk};
use super::permission_card::{self, CardOpts, Resolution};
use super::service::{QuillEvent, QuillHub, UiTurn};

// ------------------------------------------------------------------ model

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepState {
    Running,
    Done,
    Failed(String),
}

/// What a card is about.
#[derive(Clone, Debug, PartialEq)]
pub enum Subject {
    /// A change of Quill's own (rules per kind of action).
    Action(Action),
    /// A tool of another app's MCP server (rules per tool).
    External { server: String, tool: String },
    /// Using the internet from now on: answered, nothing is left of the card.
    Web,
}

impl Subject {
    /// The name in the collapsed line.
    pub fn label(&self) -> String {
        match self {
            Subject::Action(a) => a.label().to_string(),
            Subject::External { server, tool } => tr!("quillui-ctx-subject-external", tool = tool.as_str(), server = server.as_str()),
            Subject::Web => String::new(),
        }
    }
}

/// What a waiting card shows.
#[derive(Clone, Debug)]
pub enum LiveBody {
    Plan(folio_quill::actions::Plan),
    External(ExtAsk),
    Web(WebAsk),
}

/// A card waiting for the user (only while the question runs).
#[derive(Clone, Debug)]
pub struct LiveCard {
    pub body: LiveBody,
    pub opts: CardOpts,
    pub reply: std::sync::mpsc::Sender<Decision>,
}

#[derive(Clone, Debug)]
pub struct Card {
    pub subject: Subject,
    pub live: Option<LiveCard>,
    pub resolution: Option<Resolution>,
}

/// One tool call of the turn.
#[derive(Clone, Debug)]
pub struct Step {
    /// Its tool (`folio_quill::tools`), while the turn is alive.
    pub tool: String,
    pub call_id: String,
    pub line: String,
    pub state: StepState,
    pub card: Option<Card>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeState {
    Applied,
    Undone,
    /// The thing changed after Quill touched it: nothing was undone; «Ver historial» is offered.
    Conflict,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChangeRow {
    pub id: i64,
    pub action: Action,
    pub summary: String,
    pub dest: String,
    /// `once` | `always`.
    pub permission: String,
    pub page_id: Option<String>,
    pub snapshot_id: Option<i64>,
    pub undoable: bool,
    pub state: ChangeState,
    /// Undo or redo running on the writer.
    pub busy: bool,
}

/// Everything a turn did besides the text.
#[derive(Clone, Debug, Default)]
pub struct TurnActs {
    pub steps: Vec<Step>,
    pub changes: Vec<ChangeRow>,
    /// The stored answer (to link the changes to it).
    pub msg_id: Option<i64>,
    /// External MCP servers called in the turn (name, remote), for the «salió del equipo» line.
    pub external: Vec<(String, bool)>,
    /// Search engines the turn sent a search to (by name), for the «salió del equipo» line.
    pub web_engines: Vec<String>,
    /// Web pages the turn downloaded.
    pub web_pages: usize,
    /// Google's «Search Suggestions» of a grounded answer (text, address), shown with it as chips.
    pub suggestions: Vec<(String, String)>,
    /// Grounded with Google Search (Gemini): never learnt by the memory, no «Guardar como página».
    pub grounded: bool,
    /// The steps this answer proposes (plan mode).
    pub plan: Option<folio_quill::plan::PlanCard>,
    /// What a thinking model said to itself: seen here, never kept.
    pub thought: String,
    pub thought_open: bool,
}

/// What of the thinking stays in memory (letters).
const THOUGHT_MAX: usize = 40_000;

impl TurnActs {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty() && self.changes.is_empty()
    }

    fn step(&mut self, call_id: &str) -> Option<&mut Step> {
        self.steps.iter_mut().find(|s| s.call_id == call_id)
    }

    /// Follow the loop's events.
    pub fn on_event(&mut self, ev: &AgentEvent) {
        match ev {
            // (the plan's own card says it)
            AgentEvent::ToolStarted { tool, .. } if tool == folio_quill::plan::T_STEP_DONE => {}
            AgentEvent::ToolStarted { call_id, summary, tool } => {
                self.steps.push(Step { tool: tool.clone(), call_id: call_id.clone(), line: summary.clone(), state: StepState::Running, card: None });
            }
            AgentEvent::ToolFinished { call_id, ok, summary } => {
                if let Some(s) = self.step(call_id) {
                    s.state = if *ok { StepState::Done } else { StepState::Failed(summary.clone()) };
                }
            }
            AgentEvent::Thinking(t) => {
                if self.thought.len() < THOUGHT_MAX {
                    self.thought.push_str(t);
                }
            }
            // a new round thinks again
            AgentEvent::Round(n) => {
                if *n > 1 && !self.thought.trim_end().is_empty() {
                    self.thought.truncate(self.thought.trim_end().len());
                    self.thought.push_str("\n\n");
                }
            }
            AgentEvent::Changed { .. } => {}
        }
    }

    fn put_card(&mut self, call_id: String, card: Card) {
        match self.step(&call_id) {
            Some(s) => s.card = Some(card),
            None => self.steps.push(Step { tool: String::new(), call_id, line: String::new(), state: StepState::Running, card: Some(card) }),
        }
    }

    /// A card arrives for a call.
    pub fn ask(&mut self, a: PermAsk) {
        let opts = CardOpts { can_always: a.can_always, tainted: a.tainted, from: a.from, third_is_no: super::host::third_is_no(a.plan.action, a.tainted) };
        let card = Card { subject: Subject::Action(a.plan.action), live: Some(LiveCard { body: LiveBody::Plan(a.plan), opts, reply: a.reply }), resolution: None };
        self.put_card(a.call_id, card);
    }

    /// A card arrives for an external tool.
    pub fn ask_external(&mut self, a: ExtPermAsk) {
        let opts = CardOpts { can_always: a.can_always, tainted: a.tainted, from: a.from, third_is_no: a.tainted };
        let subject = Subject::External { server: a.ask.server.clone(), tool: a.ask.tool_label.clone() };
        let card = Card { subject, live: Some(LiveCard { body: LiveBody::External(a.ask), opts, reply: a.reply }), resolution: None };
        self.put_card(a.call_id, card);
    }

    /// The card of the internet arrives.
    pub fn ask_web(&mut self, a: WebPermAsk) {
        let opts = CardOpts { can_always: false, tainted: false, from: Default::default(), third_is_no: true };
        let card = Card { subject: Subject::Web, live: Some(LiveCard { body: LiveBody::Web(a.ask), opts, reply: a.reply }), resolution: None };
        self.put_card(a.call_id, card);
    }

    /// A rule decided without a card.
    pub fn auto(&mut self, call_id: &str, action: Action, res: Resolution) {
        if let Some(s) = self.step(call_id) {
            s.card = Some(Card { subject: Subject::Action(action), live: None, resolution: Some(res) });
        }
    }

    /// An external tool's rule decided without a card.
    pub fn auto_external(&mut self, call_id: &str, ask: &ExtAsk, allowed: bool) {
        let card = Card { subject: Subject::External { server: ask.server.clone(), tool: ask.tool_label.clone() }, live: None, resolution: Some(if allowed { Resolution::AutoAlways } else { Resolution::AutoNever }) };
        self.put_card(call_id.to_string(), card);
    }

    /// An external server was called.
    pub fn used_external(&mut self, server: &str, remote: bool) {
        if !self.external.iter().any(|(s, _)| s == server) {
            self.external.push((server.to_string(), remote));
        }
    }

    /// A web search was sent or a page downloaded.
    pub fn used_web(&mut self, u: &super::web_tools::WebUse) {
        match u {
            super::web_tools::WebUse::Search(e) if !self.web_engines.contains(e) => self.web_engines.push(e.clone()),
            super::web_tools::WebUse::Search(_) => {}
            super::web_tools::WebUse::Page => self.web_pages += 1,
        }
    }

    /// Something left the computer through the web this turn.
    /// The provider searched by itself (`Answer::native_search`).
    pub fn used_native(&mut self, ns: &folio_quill::NativeSearch) {
        self.used_web(&super::web_tools::WebUse::Search(ns.engine.clone()));
        self.grounded |= ns.google_grounded;
        if let Some(html) = &ns.entry_point_html {
            self.suggestions = folio_quill::web::entry_point_links(html);
        }
    }

    pub fn used_the_web(&self) -> bool {
        !self.web_engines.is_empty() || self.web_pages > 0
    }

    /// The user answered: the card collapses and its thread goes on. Returns false if it was not waiting.
    pub fn answer(&mut self, call_id: &str, d: Decision) -> bool {
        let Some(card) = self.step(call_id).and_then(|s| s.card.as_mut()) else { return false };
        let Some(live) = card.live.take() else { return false };
        // A refused «siempre» (not offered) counts as once; a «Nunca» that cannot be kept is a «No».
        let d = match d {
            Decision::AllowAlways if !live.opts.can_always => Decision::AllowOnce,
            Decision::Never if live.opts.third_is_no => Decision::No,
            d => d,
        };
        let _ = live.reply.send(d);
        card.resolution = (card.subject != Subject::Web).then_some(Resolution::Decided(d));
        true
    }

    /// The answer was stopped: waiting cards are refused.
    pub fn cancel_cards(&mut self) {
        for s in &mut self.steps {
            if let Some(c) = &mut s.card {
                if c.live.take().is_some() && c.subject != Subject::Web {
                    c.resolution = Some(Resolution::Cancelled);
                }
            }
            if s.state == StepState::Running {
                s.state = StepState::Failed(tr!("quillui-ctx-stopped"));
            }
        }
    }

    pub fn waiting(&self) -> bool {
        self.steps.iter().any(|s| s.card.as_ref().is_some_and(|c| c.live.is_some()))
    }

    pub fn applied(&mut self, a: &super::host::AppliedMsg) {
        self.changes.push(ChangeRow {
            id: a.change_id,
            action: a.action,
            summary: a.summary.clone(),
            dest: a.dest.clone(),
            permission: a.permission.to_string(),
            page_id: a.page_id.clone(),
            snapshot_id: a.snapshot_id,
            undoable: a.undoable,
            state: ChangeState::Applied,
            busy: false,
        });
    }

    pub fn change_ids(&self) -> Vec<i64> {
        self.changes.iter().map(|c| c.id).collect()
    }

    /// What «Deshacer todo» undoes: the applied ones that can be undone, newest first.
    pub fn undo_all_targets(&self) -> Vec<i64> {
        self.changes.iter().rev().filter(|c| c.undoable && c.state == ChangeState::Applied && !c.busy).map(|c| c.id).collect()
    }

    /// The result of undoing (`redo` false) or redoing a change.
    pub fn after(&mut self, id: i64, redo: bool, out: &Result<UndoOutcome, String>) {
        let Some(c) = self.changes.iter_mut().find(|c| c.id == id) else { return };
        c.busy = false;
        match out {
            Ok(UndoOutcome::Done { .. } | UndoOutcome::Appearance(_)) => c.state = if redo { ChangeState::Applied } else { ChangeState::Undone },
            Ok(UndoOutcome::Conflict { snapshot_id, .. }) => {
                c.state = ChangeState::Conflict;
                if snapshot_id.is_some() {
                    c.snapshot_id = *snapshot_id;
                }
            }
            Ok(UndoOutcome::NotUndoable) => c.undoable = false,
            Err(_) => {}
        }
    }

    // -- kept with the answer --

    pub fn to_json(&self) -> Value {
        let steps: Vec<Value> = self
            .steps
            .iter()
            .map(|s| {
                let (ok, err) = match &s.state {
                    StepState::Done => (true, None),
                    StepState::Failed(m) => (false, Some(m.clone())),
                    StepState::Running => (false, Some(tr!("quillui-ctx-stopped"))),
                };
                let card = s.card.as_ref().filter(|c| c.subject != Subject::Web).map(|c| match &c.subject {
                    Subject::Web => Value::Null,
                    Subject::Action(a) => json!({"action": a.id(), "res": c.resolution.map(res_id)}),
                    Subject::External { server, tool } => json!({"ext": {"server": server, "tool": tool}, "res": c.resolution.map(res_id)}),
                });
                json!({"line": s.line, "ok": ok, "err": err, "card": card})
            })
            .collect();
        let external: Vec<Value> = self.external.iter().map(|(s, r)| json!({"server": s, "remote": r})).collect();
        let mut v = json!({"steps": steps, "external": external, "web": {"engines": self.web_engines, "pages": self.web_pages, "grounded": self.grounded, "suggestions": self.suggestions}});
        if let Some(p) = &self.plan {
            v["plan"] = p.to_json();
        }
        v
    }

    pub fn from_json(v: Option<&Value>) -> Self {
        let mut out = TurnActs::default();
        out.external = v
            .and_then(|v| v.get("external"))
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|e| Some((e.get("server")?.as_str()?.to_string(), e.get("remote").and_then(Value::as_bool).unwrap_or(true)))).collect())
            .unwrap_or_default();
        // turns stored before the web have none
        let web = v.and_then(|v| v.get("web"));
        out.web_engines = web.and_then(|w| w.get("engines")).and_then(Value::as_array).map(|a| a.iter().filter_map(|e| e.as_str().map(str::to_string)).collect()).unwrap_or_default();
        out.web_pages = web.and_then(|w| w.get("pages")).and_then(Value::as_u64).unwrap_or(0) as usize;
        out.grounded = web.and_then(|w| w.get("grounded")).and_then(Value::as_bool).unwrap_or(false);
        out.suggestions = web.and_then(|w| w.get("suggestions")).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
        out.plan = v.and_then(|v| v.get("plan")).and_then(folio_quill::plan::PlanCard::from_json);
        let Some(steps) = v.and_then(|v| v.get("steps")).and_then(Value::as_array) else { return out };
        for (i, s) in steps.iter().enumerate() {
            let state = if s.get("ok").and_then(Value::as_bool).unwrap_or(false) {
                StepState::Done
            } else {
                StepState::Failed(s.get("err").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| tr!("quillui-ctx-step-failed")))
            };
            let card = s.get("card").filter(|c| !c.is_null()).and_then(|c| {
                let subject = match c.get("ext") {
                    Some(e) => Subject::External { server: e.get("server")?.as_str()?.to_string(), tool: e.get("tool")?.as_str()?.to_string() },
                    None => Subject::Action(Action::from_id(c.get("action")?.as_str()?)?),
                };
                Some(Card { subject, live: None, resolution: Some(c.get("res").and_then(Value::as_str).and_then(res_from).unwrap_or(Resolution::Cancelled)) })
            });
            out.steps.push(Step { tool: String::new(), call_id: format!("stored-{i}"), line: s.get("line").and_then(Value::as_str).unwrap_or("").to_string(), state, card });
        }
        out
    }
}

/// The stored state of a change as the list shows it.
pub fn change_state(stored: &str) -> ChangeState {
    match stored {
        CHANGE_UNDONE => ChangeState::Undone,
        CHANGE_CONFLICT => ChangeState::Conflict,
        _ => ChangeState::Applied,
    }
}

/// A stored change as the list shows it (`title`: the page's title now, if it has one).
pub fn row_from_store(c: &QuillChange, title: Option<String>) -> Option<ChangeRow> {
    let action = Action::from_id(&c.action)?;
    let undo = actions::Undo::from_json(&c.undo);
    let dest = match action {
        Action::Appearance => tr!("quillui-ctx-dest-appearance"),
        Action::Calendar => tr!("quillui-ctx-dest-calendar"),
        _ => title.unwrap_or_else(|| tr!("quillui-ctx-dest-gone")),
    };
    Some(ChangeRow {
        id: c.id,
        action,
        summary: c.summary.clone(),
        dest,
        permission: c.permission.clone(),
        page_id: c.page_id.clone(),
        snapshot_id: c.snapshot_id,
        undoable: undo.as_ref().is_some_and(|u| !u.is_none()),
        state: change_state(&c.state),
        busy: false,
    })
}

// ------------------------------------------------------------------ the hub's side

impl QuillHub {
    fn acts_of(&mut self, turn: u64) -> Option<&mut TurnActs> {
        self.chat.turns.iter_mut().find(|t| t.id == turn).map(|t| &mut t.acts)
    }

    /// A message of the question's host.
    pub(crate) fn on_host_msg(&mut self, turn: u64, m: HostMsg, cx: &mut Context<Self>) {
        match m {
            HostMsg::Event(ev) => {
                if let AgentEvent::Round(n) = ev {
                    // The text streamed in an earlier round was the model's preamble to its tool calls.
                    if n > 1 {
                        if let Some(t) = self.chat.turns.iter_mut().find(|t| t.id == turn) {
                            t.text.clear();
                        }
                    }
                }
                if let Some(a) = self.acts_of(turn) {
                    a.on_event(&ev);
                }
            }
            HostMsg::Ask(a) => {
                if let Some(acts) = self.acts_of(turn) {
                    acts.ask(a);
                }
                self.scroll_to_end();
            }
            HostMsg::StepDone(i) => self.plan_step(turn, i),
            HostMsg::Auto { call_id, action } => {
                if let Some(a) = self.acts_of(turn) {
                    a.auto(&call_id, action, Resolution::AutoAlways);
                }
            }
            HostMsg::Memory(m) => self.memory_from_chat(turn, m, cx),
            HostMsg::Refused { call_id, action } => {
                if let Some(a) = self.acts_of(turn) {
                    a.auto(&call_id, action, Resolution::AutoNever);
                }
            }
            HostMsg::Applied(a) => {
                if let Some(look) = a.appearance {
                    cx.emit(QuillEvent::Appearance(look));
                }
                cx.emit(QuillEvent::Changed { page_id: a.page_id.clone(), tree_changed: a.tree_changed });
                if let Some(acts) = self.acts_of(turn) {
                    acts.applied(&a);
                }
                // a change done: the mascot is happy
                self.look_happy(cx);
            }
            HostMsg::Rule(action, rule) => {
                self.change_prefs(|p| p.set_rule(action, rule), cx);
            }
            HostMsg::AskExternal(a) => {
                if let Some(acts) = self.acts_of(turn) {
                    acts.ask_external(a);
                }
                self.scroll_to_end();
            }
            HostMsg::AskWeb(a) => {
                if let Some(acts) = self.acts_of(turn) {
                    acts.ask_web(a);
                }
                self.scroll_to_end();
            }
            HostMsg::WebAllowed(kind, refused) => self.change_prefs(|p| p.web.allow(kind, refused), cx),
            HostMsg::AutoExternal { call_id, ask, allowed } => {
                if let Some(a) = self.acts_of(turn) {
                    a.auto_external(&call_id, &ask, allowed);
                }
            }
            HostMsg::ExternalRule { server_id, tool, rule } => {
                self.change_prefs(
                    |p| {
                        if let Some(t) = p.external.get_mut(&server_id).and_then(|s| s.tools.iter_mut().find(|t| t.name == tool)) {
                            t.rule = rule;
                        }
                    },
                    cx,
                );
            }
            HostMsg::ExternalUsed { server, remote } => {
                if let Some(a) = self.acts_of(turn) {
                    a.used_external(&server, remote);
                }
            }
            HostMsg::Picture(what, shape) => {
                self.propose_picture(turn, what, shape);
                self.scroll_to_end();
            }
            HostMsg::WebUsed(u) => {
                if let Some(a) = self.acts_of(turn) {
                    a.used_web(&u);
                }
            }
        }
        cx.notify();
    }

    /// A button of a card.
    pub(crate) fn answer_card(&mut self, turn: u64, call_id: &str, d: Decision, cx: &mut Context<Self>) {
        if let Some(a) = self.acts_of(turn) {
            if a.answer(call_id, d) {
                crate::diag::info("quill: permission: card button", &[("turn", turn.into()), ("answer", match d { Decision::AllowAlways => "always", Decision::AllowOnce => "once", Decision::Never => "never", Decision::No => "no" }.into())]);
            } else {
                crate::diag::debug("quill: permission: the card was no longer waiting for an answer", &[("turn", turn.into())]);
            }
        }
        cx.notify();
    }

    /// Ajustes › Quill › Permisos.
    pub(crate) fn open_permissions(&mut self, cx: &mut Context<Self>) {
        cx.emit(QuillEvent::OpenSettingsPage(super::SettingsPage::Permissions));
    }

    /// Ajustes › Quill › Herramientas externas.
    pub(crate) fn open_external(&mut self, cx: &mut Context<Self>) {
        cx.emit(QuillEvent::OpenSettingsPage(super::SettingsPage::External));
    }

    /// Undo (`redo` false) or redo some changes of a turn, in order, on the notebook's writer.
    pub(crate) fn undo_changes(&mut self, turn: u64, ids: Vec<i64>, redo: bool, cx: &mut Context<Self>) {
        let Some(nb) = self.nb.clone() else { return };
        if ids.is_empty() {
            return;
        }
        let Some(acts) = self.acts_of(turn) else { return };
        for c in acts.changes.iter_mut().filter(|c| ids.contains(&c.id)) {
            c.busy = true;
        }
        let appearance = super::host::appearance_now(cx);
        let t_undo = web_time::Instant::now();
        let asked = ids.len();
        crate::diag::info(if redo { "quill: redoing changes" } else { "quill: undoing changes" }, &[("turn", turn.into()), ("changes", asked.into()), ("ids", crate::diag::text(ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",")))]);
        let rx = nb.writer.run_job("quill-undo", move |s| {
            let mut out = Vec::new();
            for id in ids {
                let res = (|| -> Result<UndoOutcome, String> {
                    let row = s.quill_change(id).map_err(|e| {
                        crate::diag::warn("quill: undo: could not read the change", &[("change", id.into()), ("error", crate::diag::err(&e))]);
                        tr!("quillui-ctx-undo-read")
                    })?.ok_or_else(|| tr!("quillui-ctx-undo-gone"))?;
                    let u = actions::Undo::from_json(&row.undo).ok_or_else(|| {
                        crate::diag::warn("quill: undo: the undo record is not understood", &[("change", id.into()), ("action", crate::diag::text(&row.action)), ("bytes", row.undo.to_string().len().into())]);
                        tr!("quillui-ctx-undo-unknown")
                    })?;
                    let ctx = UndoCtx { snapshot_id: row.snapshot_id, appearance };
                    let o = if redo { actions::redo(s, &u, &ctx) } else { actions::undo(s, &u, &ctx) }.inspect_err(|e| {
                        // the message may name a page: its size only
                        crate::diag::warn(if redo { "quill: could not redo a change" } else { "quill: could not undo a change" }, &[("change", id.into()), ("action", crate::diag::text(&row.action)), ("message_chars", e.chars().count().into())]);
                    })
                    // the actions' errors are written in English (they also reach the model): the detail
                    // only in an English interface, a translated line otherwise
                    .map_err(|e| if folio_i18n::lang() == folio_i18n::Lang::En { e } else if redo { tr!("quillui-ctx-toast-redo-failed") } else { tr!("quillui-ctx-toast-undo-failed") })?;
                    if let UndoOutcome::Conflict { snapshot_id, .. } = &o {
                        // kept, so reopening the conversation explains it again with «Ver historial»
                        s.quill_change_set_conflict(id, *snapshot_id).map_err(|e| {
                            crate::diag::warn("quill: undo: could not save the conflict", &[("change", id.into()), ("error", crate::diag::err(&e))]);
                            tr!("quillui-ctx-undo-state")
                        })?;
                    }
                    if matches!(o, UndoOutcome::Done { .. } | UndoOutcome::Appearance(_)) {
                        s.quill_change_set_state(id, if redo { CHANGE_APPLIED } else { CHANGE_UNDONE }).map_err(|e| {
                            crate::diag::warn("quill: undo: could not save the change state", &[("change", id.into()), ("error", crate::diag::err(&e))]);
                            tr!("quillui-ctx-undo-state")
                        })?;
                    }
                    Ok(o)
                })();
                out.push((id, res));
            }
            Ok(out)
        });
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(web_time::Duration::from_secs(60)) }).await;
            this.update(cx, |this, cx| {
                let results = match r {
                    Ok(Ok(v)) => v,
                    other => {
                        match other {
                            Ok(Err(e)) => crate::diag::error("quill: undo job failed", &[("redo", redo.into()), ("error", crate::diag::err(&e))]),
                            Err(e) => crate::diag::error("quill: undo job timed out", &[("redo", redo.into()), ("error", crate::diag::err(&e))]),
                            Ok(Ok(_)) => {}
                        }
                        cx.emit(QuillEvent::Toast { message: if redo { tr!("quillui-ctx-toast-redo-failed") } else { tr!("quillui-ctx-toast-undo-failed") }, error: true });
                        if let Some(a) = this.acts_of(turn) {
                            a.changes.iter_mut().for_each(|c| c.busy = false);
                        }
                        cx.notify();
                        return;
                    }
                };
                let mut reload: Vec<(Option<String>, bool)> = Vec::new();
                for (id, res) in &results {
                    match res {
                        Ok(UndoOutcome::Done { page_id, tree_changed }) => reload.push((page_id.clone(), *tree_changed)),
                        Ok(UndoOutcome::Appearance(look)) => cx.emit(QuillEvent::Appearance(*look)),
                        // explained on the change's own line, with «Ver historial»
                        Ok(UndoOutcome::Conflict { .. }) => {}
                        Ok(UndoOutcome::NotUndoable) => {}
                        Err(e) => cx.emit(QuillEvent::Toast { message: e.clone(), error: true }),
                    }
                    if let Some(a) = this.acts_of(turn) {
                        a.after(*id, redo, res);
                    }
                }
                for (page_id, tree_changed) in reload {
                    cx.emit(QuillEvent::Changed { page_id, tree_changed });
                }
                let word = |r: &Result<UndoOutcome, String>| match r {
                    Ok(UndoOutcome::Done { .. }) => "done",
                    Ok(UndoOutcome::Appearance(_)) => "appearance",
                    Ok(UndoOutcome::Conflict { .. }) => "conflict",
                    Ok(UndoOutcome::NotUndoable) => "cannot",
                    Err(_) => "error",
                };
                let count = |w: &str| results.iter().filter(|(_, r)| word(r) == w).count();
                crate::diag::info(
                    if redo { "quill: redone" } else { "quill: undone" },
                    &[("changes", results.len().into()), ("done", (count("done") + count("appearance")).into()), ("conflicts", count("conflict").into()), ("cannot", count("cannot").into()), ("errors", count("error").into()), ("ms", crate::diag::since(t_undo))],
                );
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    // -- drawing --

    /// The tool rows and the cards, before the answer's text.
    /// «Buscar en la web…»: the engine picker at `at`; the pick is stored (app settings) and `query` opens with it.
    fn pick_browser(&mut self, query: String, at: gpui::Point<gpui::Pixels>, window: &mut gpui::Window, cx: &mut Context<Self>) {
        use crate::settings_browser_search::{EnginePicker, PickerEvent};
        self.browser_query = query;
        if self.browser_picker.is_none() {
            let p = cx.new(EnginePicker::new);
            let sub = cx.subscribe(&p, |this: &mut Self, _, ev: &PickerEvent, cx| {
                let PickerEvent::Picked(b) = ev;
                let b = *b;
                crate::diag::info("quill: web: browser search engine chosen", &[("engine", b.id().into())]);
                cx.emit(QuillEvent::BrowserSearchChosen(b));
                let server = cx.try_global::<crate::prefs::PrefsGlobal>().and_then(|g| g.0.browser_search_server.clone());
                match b.url(&this.browser_query, server.as_deref()) {
                    Some(url) => crate::kinds::open_url(cx, &url),
                    // SearXNG with no address yet: its field is in Ajustes › General
                    None => cx.emit(QuillEvent::Toast { message: tr!("quillui-ctx-toast-searxng"), error: false }),
                }
                cx.notify();
            });
            self.browser_picker = Some((p, sub));
        }
        if let Some((p, _)) = &self.browser_picker {
            p.update(cx, |p, cx| p.open(at, None, window, cx));
        }
    }

    /// «Pensando…» / «Pensamiento»: folded, one press shows it.
    pub(crate) fn render_thought(&mut self, turn: &UiTurn, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let thought = turn.acts.thought.trim();
        if thought.is_empty() {
            return None;
        }
        let (id, open) = (turn.id, turn.acts.thought_open);
        let going = matches!(turn.state, super::service::TurnState::Working(_)) && !turn.acts.waiting();
        let head = folio_ui::tap(("quill-thought", id as usize))
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .cursor_pointer()
            .text_size(t.text_sm)
            .text_color(t.text_faint)
            .hover(|s| s.text_color(t.text_secondary))
            .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size(t.icon_xs).color(t.text_faint))
            .child(if going { tr!("quillui-chat-thinking") } else { tr!("quillui-chat-thought") })
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(a) = this.acts_of(id) {
                    a.thought_open = !a.thought_open;
                }
                cx.notify();
            }));
        let body = open.then(|| {
            // while it goes on, the end is what matters
            let shown = if going { thought.char_indices().rev().nth(1_200).map_or(thought, |(i, _)| &thought[i..]) } else { thought };
            fade_in(
                div().ml(t.space_1_5).pl(t.space_3).border_l_1().border_color(t.border).text_size(t.text_sm).line_height(relative(t.line_relaxed)).text_color(t.text_muted).child(shown.to_string()),
                replay_id("quill-thought-body", id as usize),
                t,
            )
        });
        Some(div().flex().flex_col().gap(t.space_1_5).child(head).children(body).into_any_element())
    }

    pub(crate) fn render_steps(&mut self, turn: &UiTurn, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if turn.acts.steps.is_empty() {
            return None;
        }
        let mut col = div().flex().flex_col().gap(t.space_1_5);
        for (i, s) in turn.acts.steps.iter().enumerate() {
            if !s.line.is_empty() {
                let (icon, color, spin) = match &s.state {
                    StepState::Running => (IconName::LoaderCircle, t.accent_text, true),
                    StepState::Done => (IconName::Check, t.accent, false),
                    StepState::Failed(_) => (IconName::X, t.danger, false),
                };
                let mut row = div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .text_size(t.text_sm)
                    .text_color(t.text_muted)
                    .child(Icon::new(icon).size(t.icon_sm).color(color).spin(spin))
                    .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(s.line.clone()));
                // A refused change says why on its card's line; the model's message would repeat it.
                if let (StepState::Failed(m), None) = (&s.state, &s.card) {
                    row = row.child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().text_size(t.text_xs).text_color(t.text_faint).child(format!("· {m}")));
                }
                // a web search: «Buscar en <buscador>» opens the same words in the user's browser, with the engine
                // chosen in Ajustes › General (Folio never reads that page)
                if let Some(q) = folio_quill::web::searched_query(&s.line) {
                    let (browser, server) = cx.try_global::<crate::prefs::PrefsGlobal>().map(|g| (g.0.browser_engine(), g.0.browser_search_server.clone())).unwrap_or((None, None));
                    let button = folio_ui::tap(SharedString::from(format!("quill-step-browser-{}-{i}", turn.id)))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(t.space_1)
                        .h(px(20.))
                        .px(t.space_1_5)
                        .rounded(t.radius_sm)
                        .border_1()
                        .border_color(t.border_subtle)
                        .text_size(t.text_xs)
                        .text_color(t.text_faint);
                    let live = |b: folio_ui::Tap| b.cursor_pointer().hover(|st| st.bg(t.surface_hover).text_color(t.text_secondary));
                    row = row.child(match browser {
                        // not chosen yet: a small menu picks it (stored for next time) and the search opens
                        None => {
                            let q = q.to_string();
                            live(button.child(Icon::new(IconName::Search).size(t.icon_xs).color(t.text_faint)).child(tr!("quillui-ctx-search-web")))
                                .tooltip(Tooltip::text(tr_static!("quillui-ctx-search-web-tip")))
                                .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, window, cx| this.pick_browser(q.clone(), ev.position(), window, cx)))
                        }
                        Some(browser) => {
                            let c = t.text_faint;
                            let button = button
                                .child(super::settings_web::logo_img(browser.logo(), 12., move || Icon::new(IconName::Search).size(px(12.)).color(c).into_any_element()))
                                .child(tr!("quillui-ctx-search-in", engine = browser.name()));
                            // SearXNG without a valid address: the button stays, disabled, and says why
                            match browser.url(q, server.as_deref()) {
                                Some(url) => live(button).on_click(move |_, _, cx| {
                                    crate::diag::info("quill: web: search opened in the browser", &[("engine", browser.id().into())]);
                                    crate::kinds::open_url(cx, &url);
                                }),
                                None => button.opacity(0.5).tooltip(Tooltip::text(tr_static!("quillui-ctx-searxng-missing"))),
                            }
                        }
                    });
                }
                col = col.child(fade_in(row, replay_id(SharedString::from(format!("quill-step-{}-{i}", turn.id)), 0), t));
            }
            if let Some(card) = &s.card {
                let id = format!("quill-perm-{}-{i}", turn.id);
                let el = match (&card.live, &card.resolution) {
                    (Some(live), _) => {
                        let hub = cx.entity();
                        let (tid, call) = (turn.id, s.call_id.clone());
                        let on = Rc::new(move |d: Decision, _: &mut gpui::Window, cx: &mut gpui::App| {
                            let call = call.clone();
                            hub.update(cx, |h, cx| h.answer_card(tid, &call, d, cx));
                        });
                        match &live.body {
                            LiveBody::Plan(plan) => permission_card::permission_card(&id, plan, &live.opts, t, on),
                            LiveBody::External(ask) => permission_card::external_card(&id, ask, &live.opts, t, on),
                            LiveBody::Web(ask) => permission_card::web_card(&id, ask, t, on),
                        }
                    }
                    (None, Some(r)) => {
                        let hub = cx.entity();
                        let external = matches!(card.subject, Subject::External { .. });
                        let go = Rc::new(move |_: &mut gpui::Window, cx: &mut gpui::App| {
                            hub.update(cx, |h, cx| if external { h.open_external(cx) } else { h.open_permissions(cx) })
                        });
                        let place = if external { tr_static!("quillui-ctx-place-external") } else { tr_static!("quillui-ctx-place-permissions") };
                        permission_card::resolved_line(&id, &card.subject.label(), place, r, t, Some(go))
                    }
                    (None, None) => continue,
                };
                col = col.child(el);
            }
        }
        Some(col.into_any_element())
    }

    /// The list of changes after the answer (mockup .chg).
    pub(crate) fn render_changes(&mut self, turn: &UiTurn, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let changes = &turn.acts.changes;
        if changes.is_empty() {
            return None;
        }
        let tid = turn.id;
        let n = changes.len();
        let mut head = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .text_size(t.text_md)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.text_strong)
            .child(Icon::new(IconName::CircleCheck).size(t.icon_md).color(t.accent))
            .child(div().flex_1().child(tr!("quillui-ctx-made-changes", count = n)));
        let all = turn.acts.undo_all_targets();
        if n > 1 && !all.is_empty() {
            head = head.child(Button::new(("quill-undo-all", tid as usize), tr_static!("quillui-ctx-undo-all")).sm().ghost().icon(IconName::Undo2).on_click(cx.listener(move |this, _, _, cx| this.undo_changes(tid, all.clone(), false, cx))));
        }
        let mut col = div().flex().flex_col().px(t.space_3).pt(t.space_2_5).pb(t.space_1_5).rounded(t.radius_lg).bg(t.accent_faint).border_1().border_color(t.accent_border).child(head);
        for c in changes {
            let undone = c.state == ChangeState::Undone;
            let perm = if c.permission == "always" { tr!("quillui-ctx-perm-always") } else { tr!("quillui-ctx-perm-once") };
            let id = c.id;
            let action: AnyElement = if c.busy {
                Icon::new(IconName::LoaderCircle).size(t.icon_sm).color(t.accent_text).spin(true).into_any_element()
            } else if c.state == ChangeState::Conflict {
                div().into_any_element()
            } else if !c.undoable {
                div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("quillui-ctx-cannot-undo")).into_any_element()
            } else if undone {
                Button::new(("quill-redo", id as usize), tr_static!("quillui-ctx-redo")).sm().icon(IconName::Redo2).on_click(cx.listener(move |this, _, _, cx| this.undo_changes(tid, vec![id], true, cx))).into_any_element()
            } else {
                Button::new(("quill-undo", id as usize), tr_static!("quillui-ctx-undo")).sm().icon(IconName::Undo2).on_click(cx.listener(move |this, _, _, cx| this.undo_changes(tid, vec![id], false, cx))).into_any_element()
            };
            let text = div()
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .min_w_0()
                .child({
                    let d = div().min_w_0().text_size(t.text_sm).line_height(relative(t.line_normal)).child(c.summary.clone());
                    if undone { d.text_color(t.text_faint).line_through() } else { d.text_color(t.text) }
                })
                .when(undone, |d| d.child(fade_in(div().flex_none().px(t.space_1_5).rounded(t.radius_sm).bg(t.surface).text_size(t.text_2xs).text_color(t.text_muted).child(tr!("quillui-ctx-undone")), replay_id(SharedString::from(format!("quill-undone-{id}")), 0), t)));
            let row = div()
                .flex()
                .items_start()
                .gap(t.space_2)
                .py(t.space_2)
                .border_t_1()
                .border_color(t.accent_border)
                .child(div().pt(px(2.)).child(Icon::new(permission_card::action_icon(c.action)).size(t.icon_sm).color(t.accent)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(text)
                        .child(div().text_size(t.text_xs).text_color(t.text_faint).overflow_hidden().text_ellipsis().whitespace_nowrap().child(format!("{} · {perm}", c.dest))),
                )
                .child(div().flex_none().child(action));
            if c.state == ChangeState::Conflict {
                let (page, snap) = (c.page_id.clone(), c.snapshot_id);
                let mut note = div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(t.space_1)
                    .child(div().text_size(t.text_xs).text_color(t.warning).line_height(relative(t.line_normal)).child(if c.action == Action::Calendar {
                        tr!("quillui-ctx-conflict-event")
                    } else {
                        tr!("quillui-ctx-conflict-page")
                    }));
                if let (Some(p), Some(s)) = (page, snap) {
                    note = note.child(div().child(Button::new(("quill-conflict-hist", id as usize), tr_static!("quillui-ctx-view-history")).sm().ghost().icon(IconName::History).on_click(cx.listener(move |_, _, _, cx| cx.emit(QuillEvent::OpenHistory { page_id: p.clone(), snapshot_id: s })))));
                }
                let wrapped = div().flex().flex_col().child(row).child(div().pl(t.space_6).pb(t.space_2).child(note));
                col = col.child(slide_in(wrapped, replay_id(SharedString::from(format!("quill-chg-{id}")), 1), t, Edge::Bottom, px(4.), t.motion_slow));
                continue;
            }
            col = col.child(slide_in(row, replay_id(SharedString::from(format!("quill-chg-{id}")), 0), t, Edge::Bottom, px(4.), t.motion_slow));
        }
        // «Ver historial»: the page of the first change that has one, at the snapshot Quill took.
        if let Some((p, s)) = changes.iter().find_map(|c| Some((c.page_id.clone()?, c.snapshot_id?))) {
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .pt(t.space_1)
                    .border_t_1()
                    .border_color(t.accent_border)
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .child(Icon::new(IconName::History).size(t.icon_xs).color(t.text_faint))
                    .child(div().flex_1().min_w_0().child(tr!("quillui-ctx-history-note")))
                    .child(Button::new(("quill-hist", tid as usize), tr_static!("quillui-ctx-view-history")).sm().ghost().on_click(cx.listener(move |_, _, _, cx| cx.emit(QuillEvent::OpenHistory { page_id: p.clone(), snapshot_id: s })))),
            );
        }
        Some(slide_in(col, replay_id(SharedString::from(format!("quill-chg-list-{tid}")), 0), t, Edge::Bottom, px(6.), t.motion_slow).into_any_element())
    }
}

/// The rules shown in Ajustes, for tests and the settings page.
pub fn rule_label(r: Rule) -> &'static str {
    match r {
        Rule::Ask => tr_static!("quillui-ctx-rule-ask"),
        Rule::Always => tr_static!("quillui-ctx-rule-always"),
        Rule::Never => tr_static!("quillui-ctx-rule-never"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::host::AppliedMsg;

    fn applied(id: i64, undoable: bool) -> AppliedMsg {
        AppliedMsg {
            change_id: id,
            call_id: format!("c{id}"),
            action: Action::EditPage,
            summary: format!("cambio {id}"),
            dest: "Lanzamiento".into(),
            permission: "once",
            page_id: Some("p".into()),
            snapshot_id: Some(10 + id),
            tree_changed: false,
            undoable,
            appearance: None,
        }
    }

    #[test]
    fn quill_change_list_undo_redo_and_conflict() {
        let mut a = TurnActs::default();
        a.applied(&applied(1, true));
        a.applied(&applied(2, false)); // deleted for ever
        a.applied(&applied(3, true));
        assert_eq!(a.undo_all_targets(), vec![3, 1], "newest first, only what can be undone");
        a.after(3, false, &Ok(UndoOutcome::Done { page_id: None, tree_changed: false }));
        assert_eq!(a.changes[2].state, ChangeState::Undone);
        assert_eq!(a.undo_all_targets(), vec![1]);
        a.after(3, true, &Ok(UndoOutcome::Done { page_id: None, tree_changed: false }));
        assert_eq!(a.changes[2].state, ChangeState::Applied);
        a.after(1, false, &Ok(UndoOutcome::Conflict { snapshot_id: Some(99), page_id: Some("p".into()) }));
        assert_eq!((a.changes[0].state, a.changes[0].snapshot_id), (ChangeState::Conflict, Some(99)));
        assert!(!a.undo_all_targets().contains(&1), "a conflict is not undone again by «Deshacer todo»");
        // an error leaves it as it was
        a.after(3, false, &Err("x".into()));
        assert_eq!(a.changes[2].state, ChangeState::Applied);
    }

    /// A conflict found when undoing is kept: reopening shows the explanation and «Ver historial», not «Deshacer».
    #[test]
    fn quill_change_conflict_survives_reopening() {
        let d = tempfile::TempDir::new().unwrap();
        let info = crate::opener::create_notebook(d.path(), "Cambios", "leaf", None, false).unwrap().info;
        let mut s = crate::keys::open_store(&info.db, crate::keys::opts()).unwrap();
        let page = s.page_tree().unwrap()[0].meta.id.clone();
        let id = s
            .quill_change_insert(&folio_store::QuillNewChange {
                message_id: Some(1),
                action: Action::EditPage.id().into(),
                tool: "anadir_bloques".into(),
                page_id: Some(page.clone()),
                summary: "Añadir 1 bloque".into(),
                permission: "once".into(),
                undo: format!("{{\"kind\":\"added_blocks\",\"page_id\":\"{page}\",\"blocks\":[]}}"),
                snapshot_id: Some(4),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(change_state(&s.quill_change(id).unwrap().unwrap().state), ChangeState::Applied);
        s.quill_change_set_conflict(id, Some(12)).unwrap();
        let row = row_from_store(&s.quill_change(id).unwrap().unwrap(), Some("Página".into())).unwrap();
        assert_eq!((row.state, row.snapshot_id), (ChangeState::Conflict, Some(12)));
        assert!(TurnActs { changes: vec![row], ..Default::default() }.undo_all_targets().is_empty());
    }

    #[test]
    fn quill_the_card_of_the_web_leaves_nothing() {
        let mut a = TurnActs::default();
        a.on_event(&AgentEvent::ToolStarted { call_id: "w".into(), tool: "web_search".into(), summary: "Buscando".into() });
        let (tx, rx) = std::sync::mpsc::channel();
        a.ask_web(WebPermAsk { call_id: "w".into(), ask: WebAsk { page: false, text: "horario".into(), to: "Wikipedia".into() }, reply: tx });
        assert!(a.waiting() && a.answer("w", Decision::Never));
        assert_eq!(rx.recv().unwrap(), Decision::No);
        assert!(!a.waiting() && a.steps[0].card.as_ref().unwrap().resolution.is_none());
        assert!(TurnActs::from_json(Some(&a.to_json())).steps[0].card.is_none());
    }

    #[test]
    fn quill_cards_answer_once_and_cancel() {
        let mut a = TurnActs::default();
        a.on_event(&AgentEvent::ToolStarted { call_id: "c1".into(), tool: "renombrar_pagina".into(), summary: "Renombrar a «X»".into() });
        let plan = folio_quill::actions::Plan {
            tool: "renombrar_pagina".into(),
            action: Action::OrganizePages,
            summary: "Renombrar".into(),
            preview: folio_quill::actions::Preview::Rename { page_id: "p".into(), before: "A".into(), after: "X".into() },
            page_id: Some("p".into()),
            undoable: true,
            op: folio_quill::actions::Op::Rename { page_id: "p".into(), before: "A".into(), after: "X".into() },
        };
        let (tx, rx) = std::sync::mpsc::channel();
        a.ask(PermAsk { call_id: "c1".into(), plan: plan.clone(), tainted: true, from: Default::default(), can_always: false, reply: tx });
        assert!(a.waiting());
        // a tainted card: «Nunca» becomes «No», nothing kept
        assert!(a.answer("c1", Decision::Never));
        assert_eq!(rx.recv().unwrap(), Decision::No);
        assert!(!a.answer("c1", Decision::AllowOnce), "answered only once");
        assert!(!a.waiting());
        // stopping refuses what still waits
        let (tx, _rx2) = std::sync::mpsc::channel();
        a.on_event(&AgentEvent::ToolStarted { call_id: "c2".into(), tool: "x".into(), summary: "y".into() });
        a.ask(PermAsk { call_id: "c2".into(), plan, tainted: false, from: Default::default(), can_always: true, reply: tx });
        a.cancel_cards();
        assert_eq!(a.steps[1].card.as_ref().unwrap().resolution, Some(Resolution::Cancelled));
        // kept with the answer and read back
        let back = TurnActs::from_json(Some(&a.to_json()));
        assert_eq!(back.steps.len(), 2);
        assert_eq!(back.steps[0].card.as_ref().unwrap().resolution, Some(Resolution::Decided(Decision::No)));
        assert_eq!(back.steps[1].card.as_ref().unwrap().resolution, Some(Resolution::Cancelled));
        assert_eq!(back.steps[0].line, "Renombrar a «X»");
    }

    #[test]
    fn quill_external_cards_answer_and_are_kept() {
        let mut a = TurnActs::default();
        a.on_event(&AgentEvent::ToolStarted { call_id: "e1".into(), tool: "Jira__search".into(), summary: "Usando search (Jira)".into() });
        let ask = ExtAsk {
            server_id: "s1".into(),
            server: "Jira".into(),
            place: "Remoto · jira.example".into(),
            tool: "search".into(),
            tool_label: "search".into(),
            description: "Busca".into(),
            args: vec![("q".into(), "abiertas".into())],
            read_only: true,
            destructive: false,
            via: None,
        };
        let (tx, rx) = std::sync::mpsc::channel();
        a.ask_external(ExtPermAsk { call_id: "e1".into(), ask: ask.clone(), tainted: false, from: Default::default(), can_always: true, reply: tx });
        assert!(a.waiting());
        assert!(a.answer("e1", Decision::AllowAlways));
        assert_eq!(rx.recv().unwrap(), Decision::AllowAlways);
        a.used_external("Jira", true);
        a.used_external("Jira", true);
        a.on_event(&AgentEvent::ToolStarted { call_id: "e2".into(), tool: "Jira__search".into(), summary: "Usando search (Jira)".into() });
        a.auto_external("e2", &ask, false);
        let back = TurnActs::from_json(Some(&a.to_json()));
        assert_eq!(back.external, vec![("Jira".to_string(), true)]);
        assert!(!back.used_the_web());
        // the web: engines once each, pages counted; kept with the answer
        use super::super::web_tools::WebUse;
        for u in [WebUse::Search("Brave Search".into()), WebUse::Page, WebUse::Search("Brave Search".into()), WebUse::Page] {
            a.used_web(&u);
        }
        let back = TurnActs::from_json(Some(&a.to_json()));
        assert_eq!((back.web_engines.clone(), back.web_pages), (vec!["Brave Search".to_string()], 2));
        let mut old = a.to_json();
        old.as_object_mut().unwrap().remove("web");
        assert!(!TurnActs::from_json(Some(&old)).used_the_web(), "a turn stored before the web loads without it");
        assert_eq!(back.steps[0].card.as_ref().unwrap().subject, Subject::External { server: "Jira".into(), tool: "search".into() });
        assert_eq!(back.steps[0].card.as_ref().unwrap().resolution, Some(Resolution::Decided(Decision::AllowAlways)));
        assert_eq!(back.steps[1].card.as_ref().unwrap().resolution, Some(Resolution::AutoNever));
        assert_eq!(Subject::External { server: "Jira".into(), tool: "search".into() }.label(), "search de Jira");
    }
}
