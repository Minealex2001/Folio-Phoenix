//! A conversation with Quill: what the app shows of it, and how it is kept (the format of the desktop's
//! `quill/backend.rs` and `quill/changes.rs`: whoever changes one changes the other).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, Weak};

use anyhow::{Context as _, Result as Res, anyhow};
use folio_i18n::tr;
use folio_llm::{CancelToken, Egress, ErrorKind, ImagePart, LlmError, ProviderKind, Region};
use folio_quill::actions::{self, BlockChangeKind, Plan, Preview, Undo, UndoCtx, UndoOutcome};
use folio_quill::plan::{PlanCard, PlanState};
use folio_quill::permits::{Resolution, TaintFrom, card_title, destination, res_from, res_id, taint_why, third_is_no, title_or};
use folio_quill::providers::{error_from_word, error_word, title_from};
use folio_quill::tools::{Action, Decision};
use folio_quill::web_turn::WebUse;
use folio_quill::{Citation, OpenPage, Source, SourceKind};
use folio_store::{CHANGE_APPLIED, CHANGE_CONFLICT, CHANGE_UNDONE, QUILL_MSG_CANCELLED, QUILL_MSG_DONE, QUILL_MSG_FAILED, QUILL_MSG_STREAMING, QuillMessagePatch, QuillNewMessage, Store};
use serde_json::{Map, Value, json};

use super::pictures::{Drawn, QuillDraw, answer_for_model};
use super::{place_of, provider_name, run, said};
use crate::{Notebook, Problem, Result, lock};

pub(super) const KIND: &str = "chat";
/// Lines of a change a card shows.
const LINES: usize = 14;
/// Pages that go with a chat.
const PAGES: usize = 8;

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillChatRow {
    pub id: String,
    pub title: String,
    pub at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillCite {
    pub n: u32,
    pub title: String,
    /// The passage it read.
    pub text: String,
    pub page: Option<String>,
    pub block: Option<String>,
    /// Of the web.
    pub url: Option<String>,
    /// It is of another notebook.
    #[uniffi(default = None)]
    pub notebook: Option<QuillFar>,
}

/// Another notebook of this phone.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct QuillFar {
    pub id: String,
    pub name: String,
}

/// A notebook that was not asked.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct QuillShut {
    pub id: String,
    pub name: String,
    pub why: ShutWhy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ShutWhy {
    Password,
    /// Its words may not go to the provider in use: [`Notebook::quill_allow`] of it.
    Provider,
    Failed,
}

/// The steps Quill would take, to be seen before it takes them.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillPlan {
    pub steps: Vec<String>,
    /// The first ones that are done.
    pub done: u32,
    pub look: PlanLook,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PlanLook {
    Offered,
    Running,
    Done,
    /// It stopped half way: it can go on.
    Halted,
    Dropped,
}

/// Another search the engine proposes (Google asks for them to be shown).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillHint {
    pub text: String,
    pub url: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum StepLook {
    Going,
    Done,
    Failed,
}

/// Something Quill did besides answering.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillStep {
    /// What it is, never in words: `notes`, `calendar`, `tasks`, `memory`, `web-search`, `web-read` or `other`.
    pub kind: String,
    pub line: String,
    pub look: StepLook,
    /// What was answered to its card, in words.
    pub verdict: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum QuillMark {
    Same,
    Added,
    Removed,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillLine {
    pub mark: QuillMark,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum QuillAnswer {
    Once,
    Always,
    /// «Nunca», or «No» when only this is refused ([`QuillCard::only_no`]).
    Never,
}

/// Quill wants to change something, and waits.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillCard {
    pub call: String,
    pub title: String,
    /// The card of the internet: whether it may be used from now on (`Never`: not now). No tool can say this of itself.
    pub web: bool,
    /// The kind of change, as in the settings, or the name an application gives its tool: only to be shown.
    pub action: String,
    /// Where it lands.
    pub into: String,
    pub lines: Vec<QuillLine>,
    /// What to be careful about.
    pub note: Option<String>,
    pub can_always: bool,
    pub only_no: bool,
    pub forever: bool,
    /// With `web`: what is searched for depends on where the person is, and nobody has said it
    /// ([`crate::Folio::set_quill_city`]).
    pub needs_place: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillChange {
    pub id: i64,
    pub summary: String,
    pub into: String,
    pub page: Option<String>,
    pub undone: bool,
    /// It changed after Quill touched it: it was left as it is.
    pub conflict: bool,
    pub undoable: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillTrouble {
    pub title: String,
    pub body: String,
    /// It is mended in the settings: the key, the model.
    pub settings: bool,
}

/// A question and all that came of it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillTurn {
    pub question: String,
    /// How many photographs went with it.
    pub pictures: u32,
    /// Folio's inline Markdown, with `[n]` where it cites.
    pub text: String,
    /// What it is doing. `None`: it ended.
    pub working: Option<String>,
    pub cites: Vec<QuillCite>,
    pub steps: Vec<QuillStep>,
    pub card: Option<QuillCard>,
    pub changes: Vec<QuillChange>,
    /// Whether something left the phone, and to whom.
    pub went: Option<String>,
    pub left: bool,
    /// What left, line by line.
    pub sent: Vec<String>,
    pub stopped: bool,
    pub trouble: Option<QuillTrouble>,
    /// Pictures asked for or drawn in it.
    pub draws: Vec<QuillDraw>,
    pub plan: Option<QuillPlan>,
    pub hints: Vec<QuillHint>,
    /// The notebooks that were not asked ([`QuillChat::wide`]). Not kept.
    #[uniffi(default = [])]
    pub shut: Vec<QuillShut>,
}

/// Told, from another thread, each time a turn is not what it was.
#[uniffi::export(with_foreign)]
pub trait QuillEars: Send + Sync {
    fn turn(&self, at: u32, turn: QuillTurn);
}

pub(super) struct Step {
    pub call: String,
    /// [`QuillStep::kind`]
    pub kind: String,
    pub line: String,
    pub look: StepLook,
    pub why: Option<String>,
    pub action: Option<Action>,
    pub res: Option<Resolution>,
    /// A tool of another app, as it is stored: `{"ext": {"server", "tool"}, "res"}`.
    pub other: Option<Value>,
}

/// A card and who waits for its answer.
pub(super) struct Waiting {
    pub call: String,
    pub card: QuillCard,
    pub reply: Sender<Decision>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Sent {
    pub passages: usize,
    pub open_page: bool,
    pub sources_tokens: usize,
    pub with_summary: bool,
    pub compacted: usize,
}

pub(super) enum End {
    Going(String),
    Done,
    Stopped,
    /// `None`: Folio was closed before it ended.
    Failed(Option<LlmError>),
}

/// What a question has to do with a plan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Asks {
    #[default]
    Nothing,
    /// The steps first, touching nothing.
    Plan,
    /// Do that of this turn, from where it was left.
    Carry { of: usize, from: usize },
}

/// What a turn did with the web.
#[derive(Clone, Debug, Default)]
pub(super) struct Webs {
    pub engines: Vec<String>,
    pub pages: usize,
    pub grounded: bool,
    pub hints: Vec<(String, String)>,
}

impl Webs {
    pub fn used(&mut self, u: WebUse) {
        match u {
            WebUse::Search(e) if self.engines.contains(&e) => {}
            WebUse::Search(e) => self.engines.push(e),
            WebUse::Page => self.pages += 1,
        }
    }

    pub fn native(&mut self, n: &folio_quill::NativeSearch) {
        self.used(WebUse::Search(n.engine.clone()));
        self.grounded |= n.google_grounded;
        if let Some(h) = &n.entry_point_html {
            self.hints = folio_quill::web::entry_point_links(h);
        }
    }

    fn any(&self) -> bool {
        !self.engines.is_empty() || self.pages > 0
    }

    fn of(v: Option<&Value>) -> Webs {
        let Some(v) = v else { return Webs::default() };
        Webs {
            engines: v.get("engines").and_then(Value::as_array).map(|a| a.iter().filter_map(|e| e.as_str().map(str::to_string)).collect()).unwrap_or_default(),
            pages: v.get("pages").and_then(Value::as_u64).unwrap_or(0) as usize,
            grounded: v.get("grounded").and_then(Value::as_bool).unwrap_or(false),
            hints: v.get("suggestions").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default(),
        }
    }
}

pub(super) struct Turn {
    pub question: String,
    pub open: Option<OpenPage>,
    pub images: Vec<ImagePart>,
    pub text: String,
    pub cites: Vec<Citation>,
    pub steps: Vec<Step>,
    pub waiting: Option<Waiting>,
    pub changes: Vec<QuillChange>,
    pub draws: Vec<Drawn>,
    pub provider: Option<ProviderKind>,
    pub region: Option<Region>,
    pub model: String,
    pub egress: Option<Egress>,
    pub sent: Sent,
    pub unknown: bool,
    pub truncated: bool,
    pub asks: Asks,
    pub plan: Option<PlanCard>,
    pub web: Webs,
    /// The apps whose tools were used.
    pub apps: Vec<String>,
    pub end: End,
    /// It was heard after «Oye Quill», and perhaps nobody said it: the internet is asked for, also where it is allowed.
    pub heard: bool,
    pub shut: Vec<QuillShut>,
    /// The answer in the notebook.
    pub msg: Option<i64>,
    /// What a computer wrote with it and the phone does not read.
    pub extra: Map<String, Value>,
}

impl Turn {
    pub fn new(question: String, open: Option<OpenPage>, images: Vec<ImagePart>) -> Turn {
        Turn {
            question,
            open,
            images,
            text: String::new(),
            cites: Vec::new(),
            steps: Vec::new(),
            waiting: None,
            changes: Vec::new(),
            draws: Vec::new(),
            provider: None,
            region: None,
            model: String::new(),
            egress: None,
            sent: Sent::default(),
            unknown: false,
            truncated: false,
            asks: Asks::default(),
            plan: None,
            web: Webs::default(),
            apps: Vec::new(),
            end: End::Going(tr!("quillset-service-searching")),
            heard: false,
            shut: Vec::new(),
            msg: None,
            extra: Map::new(),
        }
    }

    pub fn step(&mut self, call: &str) -> Option<&mut Step> {
        self.steps.iter_mut().find(|s| s.call == call)
    }

    /// It counts as said, for the questions after it.
    fn in_history(&self) -> bool {
        matches!(self.end, End::Done) || (self.msg.is_some() && matches!(self.end, End::Stopped))
    }

    fn view(&self) -> QuillTurn {
        let ended = !matches!(self.end, End::Going(_));
        let kind = self.provider;
        let left = self.egress.as_ref().is_some_and(Egress::left_machine);
        let who = match (&self.egress, kind) {
            (Some(Egress::Network { host }), _) => host.clone(),
            (_, Some(k)) => self.extra.get("via").and_then(Value::as_str).map_or_else(|| place_of(k, self.region), str::to_string),
            _ => provider_name(kind).to_string(),
        };
        let answered = ended && self.egress.is_some() && !self.text.is_empty();
        let mut sent = Vec::new();
        if answered && left {
            sent.push(if self.sent.with_summary { tr!("quillui-chat-eg-sent-summary") } else { tr!("quillui-chat-eg-sent-all") });
            if self.sent.compacted > 0 {
                sent.push(tr!("quillui-chat-eg-compacted", n = self.sent.compacted * 2));
            }
            sent.push(tr!("quillui-chat-eg-passages", count = self.sent.passages));
            if self.sent.open_page {
                sent.push(tr!("quillui-chat-eg-open-page"));
            }
        }
        if answered && self.web.any() {
            if !self.web.engines.is_empty() {
                sent.push(tr!("quillui-chat-eg-search", aside = if left { "yes" } else { "no" }, engines = self.web.engines.join(", ").as_str()));
            }
            if self.web.pages > 0 {
                sent.push(tr!("quillui-chat-eg-web-pages", count = self.web.pages));
            }
        }
        if answered && !self.apps.is_empty() {
            sent.push(tr!("quillui-chat-eg-ext-remote", aside = if left { "yes" } else { "no" }, names = self.apps.join(", ").as_str()));
        }
        if answered && !self.model.is_empty() {
            let model = if kind == Some(ProviderKind::Cloud) { folio_quill::cloud::name_of(&self.model) } else { self.model.clone() };
            sent.push(tr!("mobile-quill-model", model = model.as_str()));
        }
        // Everyone who was told something: also with a model of this phone.
        let mut to: Vec<String> = left.then_some(who).into_iter().chain(self.apps.iter().cloned()).chain(self.web.engines.iter().cloned()).collect();
        if self.web.pages > 0 && self.web.engines.is_empty() {
            to.push(tr!("quillui-misc-page-web"));
        }
        QuillTurn {
            question: self.question.clone(),
            pictures: self.images.len() as u32,
            text: self.text.clone(),
            working: match &self.end {
                End::Going(s) => Some(s.clone()),
                _ => None,
            },
            cites: self.cites.iter().map(cite).collect(),
            shut: self.shut.clone(),
            steps: self.steps.iter().map(Step::view).collect(),
            card: self.waiting.as_ref().map(|w| w.card.clone()),
            changes: self.changes.clone(),
            went: answered.then(|| if !to.is_empty() { tr!("mobile-quill-left", who = to.join(", ").as_str()) } else { tr!("mobile-quill-stayed") }),
            left: !to.is_empty(),
            sent,
            stopped: matches!(self.end, End::Stopped),
            draws: self.draws.iter().map(Drawn::view).collect(),
            plan: self.plan.as_ref().filter(|_| ended).map(|p| QuillPlan {
                steps: p.steps.clone(),
                done: p.done as u32,
                look: match p.state {
                    PlanState::Offered => PlanLook::Offered,
                    PlanState::Running => PlanLook::Running,
                    PlanState::Done => PlanLook::Done,
                    PlanState::Halted => PlanLook::Halted,
                    PlanState::Dropped => PlanLook::Dropped,
                },
            }),
            hints: self.web.hints.iter().map(|(text, url)| QuillHint { text: text.clone(), url: url.clone() }).collect(),
            trouble: match &self.end {
                End::Failed(Some(e)) => {
                    let (title, body) = said(e, kind.unwrap_or(ProviderKind::Embedded), self.region);
                    Some(QuillTrouble { title, body, settings: matches!(e.kind, ErrorKind::Auth | ErrorKind::ModelNotFound | ErrorKind::Ink) })
                }
                End::Failed(None) => Some(QuillTrouble { title: tr!("quillui-chat-err-unfinished"), body: String::new(), settings: false }),
                _ => None,
            },
        }
    }
}

fn cite(c: &Citation) -> QuillCite {
    let s: &Source = &c.source;
    // A memory and a web page keep in the block what is not a block.
    let block = (!matches!(s.kind, SourceKind::Memory | SourceKind::Web)).then(|| s.block_id.clone()).flatten();
    QuillCite { n: c.n, title: title_or(&s.title), text: crate::page::plain(&s.text), page: s.page_id.clone(), block, url: s.web_url().map(str::to_string), notebook: s.notebook.as_ref().map(|f| QuillFar { id: f.id.clone(), name: f.name.clone() }) }
}

impl Step {
    fn view(&self) -> QuillStep {
        let tool = self.other.as_ref().and_then(|o| o["ext"]["tool"].as_str());
        let label = self.action.map(Action::label).or(tool).unwrap_or_default();
        QuillStep {
            kind: self.kind.clone(),
            line: match (&self.why, self.look) {
                (Some(w), StepLook::Failed) if !w.is_empty() => format!("{}: {w}", self.line),
                _ => self.line.clone(),
            },
            look: self.look,
            verdict: self.res.filter(|_| self.action.is_some() || tool.is_some()).map(|r| match r {
                Resolution::Decided(Decision::AllowAlways) | Resolution::AutoAlways => tr!("quillset-perm-res-always", label = label),
                Resolution::Decided(Decision::AllowOnce) => tr!("quillset-perm-res-once", label = label),
                Resolution::Decided(Decision::Never) => tr!("quillset-perm-res-never", label = label),
                Resolution::Decided(Decision::No) => tr!("quillset-perm-res-no"),
                Resolution::Cancelled => tr!("quillset-perm-res-cancelled"),
                Resolution::AutoNever => tr!("quillset-perm-res-auto-never", label = label),
            }),
        }
    }

    fn to_json(&self) -> Value {
        let card = match (&self.other, self.action) {
            (Some(o), _) => {
                let mut o = o.clone();
                if let Some(r) = self.res {
                    o["res"] = json!(res_id(r));
                }
                o
            }
            (None, Some(a)) => json!({ "action": a.id(), "res": self.res.map(res_id) }),
            (None, None) => Value::Null,
        };
        json!({ "kind": self.kind, "line": self.line, "ok": self.look == StepLook::Done, "err": self.why, "card": card })
    }

    fn from_json(i: usize, v: &Value) -> Step {
        let card = v.get("card").filter(|c| !c.is_null());
        let action = card.and_then(|c| c.get("action")).and_then(Value::as_str).and_then(Action::from_id);
        let line = v.get("line").and_then(Value::as_str).unwrap_or_default();
        Step {
            call: format!("stored-{i}"),
            // (a computer does not write it)
            kind: v.get("kind").and_then(Value::as_str).unwrap_or(if folio_quill::web::searched_query(line).is_some() { "web-search" } else { "other" }).into(),
            line: line.into(),
            look: if v.get("ok").and_then(Value::as_bool) == Some(true) { StepLook::Done } else { StepLook::Failed },
            why: v.get("err").and_then(Value::as_str).map(str::to_string),
            action,
            res: card.and_then(|c| c.get("res")).and_then(Value::as_str).and_then(res_from),
            other: card.filter(|_| action.is_none()).cloned(),
        }
    }
}

/// What a card says of a plan.
pub(super) fn card_of(call: &str, plan: &Plan, can_always: bool, tainted: bool, from: TaintFrom) -> QuillCard {
    let path = |v: &[String]| if v.is_empty() { tr!("quillset-perm-root") } else { v.join(" › ") };
    let line = |mark, text: String| QuillLine { mark, text: if text.trim().is_empty() { tr!("quillset-perm-empty") } else { text } };
    let turned = |a: String, b: String| vec![line(QuillMark::Removed, a), line(QuillMark::Added, b)];
    let blocks = |l: &[actions::BlockPreview]| -> Vec<QuillLine> {
        l.iter()
            .flat_map(|b| {
                let (was, is) = (b.before.clone().unwrap_or_default(), b.after.clone().unwrap_or_default());
                match b.change {
                    BlockChangeKind::Added => vec![line(QuillMark::Added, is)],
                    BlockChangeKind::Removed => vec![line(QuillMark::Removed, was)],
                    BlockChangeKind::Changed => turned(was, is),
                }
            })
            .collect()
    };
    let no_icon = || tr!("quillset-perm-no-icon");
    let mut lines = match &plan.preview {
        Preview::Blocks { changes, .. } => blocks(changes),
        Preview::NewPage { title, icon, blocks: b, .. } => {
            let mut l = vec![line(QuillMark::Same, format!("{} {}", icon.as_deref().unwrap_or_default(), title_or(title)).trim().to_string())];
            l.extend(blocks(b));
            l
        }
        Preview::Rename { before, after, .. } => turned(title_or(before), title_or(after)),
        Preview::Move { from, to, .. } => turned(path(from), path(to)),
        Preview::Icon { before, after, .. } => turned(before.clone().unwrap_or_else(no_icon), after.clone().unwrap_or_else(no_icon)),
        Preview::Pages { pages, .. } => pages.iter().map(|p| line(QuillMark::Removed, title_or(&p.title))).collect(),
        Preview::Settings(l) => l.iter().flat_map(|s| turned(format!("{}: {}", s.label, s.before), format!("{}: {}", s.label, s.after))).collect(),
    };
    if lines.len() > LINES {
        let more = lines.len() - LINES;
        lines.truncate(LINES);
        lines.push(line(QuillMark::Same, tr!("quillset-perm-and-more", count = more)));
    }
    let note = if tainted {
        Some(match from {
            TaintFrom::Web => tr!("quillset-perm-note-web-body"),
            TaintFrom::App => tr!("quillset-perm-note-app-body"),
            TaintFrom::Meeting => tr!("quillset-perm-note-meeting-body"),
        })
    } else if plan.action == Action::DeleteForever {
        Some(tr!("quillset-perm-why-forever"))
    } else {
        (!can_always).then(|| taint_why(from).to_string())
    };
    QuillCard {
        call: call.into(),
        title: card_title(plan),
        web: false,
        action: plan.action.label().into(),
        into: destination(&plan.preview),
        lines,
        note,
        can_always,
        only_no: third_is_no(plan.action, tainted),
        forever: !plan.undoable,
        needs_place: false,
    }
}

/// What a card says of a tool of another app.
pub(super) fn app_card(call: &str, t: &folio_quill::ext_mcp::Target, args: &Value, can_always: bool, tainted: bool, from: TaintFrom) -> QuillCard {
    let mut lines: Vec<QuillLine> = folio_quill::ext_mcp::args_lines(args, 10).into_iter().map(|(k, v)| QuillLine { mark: QuillMark::Same, text: format!("{k}: {v}") }).collect();
    if lines.is_empty() {
        lines.push(QuillLine { mark: QuillMark::Same, text: tr!("quillset-perm-no-data") });
    }
    let about: String = t.tool.description.trim().chars().take(240).collect();
    let hint = if tainted {
        match from {
            TaintFrom::Web => tr!("quillset-perm-note-web-body"),
            TaintFrom::App => tr!("quillset-perm-note-app-body"),
            TaintFrom::Meeting => tr!("quillset-perm-note-meeting-body"),
        }
    } else if t.tool.destructive {
        tr!("quillset-perm-ext-destructive")
    } else if t.tool.read_only {
        tr!("quillset-perm-ext-readonly")
    } else {
        String::new()
    };
    QuillCard {
        call: call.into(),
        title: tr!("quillset-perm-ext-title", agent = "Quill", tool = t.tool.label(), server = t.server.label()),
        web: false,
        action: t.tool.label(),
        into: t.server.place(),
        lines,
        note: Some([about, hint].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n")).filter(|s| !s.is_empty()),
        can_always,
        only_no: tainted,
        forever: t.tool.destructive,
        needs_place: false,
    }
}

/// Whether the internet may be used, before the first thing that needs it. `to`: who would be asked.
pub(super) fn web_card(call: &folio_llm::ToolCall, to: String, city: Option<&str>) -> QuillCard {
    use folio_quill::web;
    let page = call.name == web::T_READ_WEB;
    let place = !page && web::needs_place(call);
    let shown = web::near(call, city.filter(|_| place).unwrap_or(""));
    let text = shown.arguments.get(if page { "url" } else { "query" }).and_then(Value::as_str).unwrap_or_default();
    QuillCard {
        call: call.id.clone(),
        title: if page { tr!("quillcore-web-ask-page") } else { tr!("quillcore-web-ask") },
        web: true,
        action: tr!("cloud-prefs-web"),
        into: if page { web::site(text) } else { to },
        lines: vec![QuillLine { mark: QuillMark::Same, text: text.chars().take(200).collect() }],
        note: Some(if place && city != Some("") { tr!("quillcore-web-ask-note-city") } else { tr!("quillcore-web-ask-note") }),
        can_always: false,
        only_no: true,
        forever: false,
        needs_place: place && city.is_none(),
    }
}

/// The summary of the first turns, for a chat too long for the model.
#[derive(Clone, Debug)]
pub(super) struct Summary {
    pub text: String,
    pub covers: usize,
    pub egress: Egress,
}

fn summary_from(v: Option<&Value>) -> Option<Summary> {
    let text = v?.get("text")?.as_str()?.trim().to_string();
    let covers = v?.get("turns")?.as_u64()? as usize;
    (!text.is_empty() && covers > 0).then(|| Summary { text, covers, egress: v.and_then(|v| v.get("egress")).and_then(folio_quill::ask::egress_from_json).unwrap_or(Egress::Local) })
}

fn pages_from(v: Option<&Value>) -> Vec<OpenPage> {
    let of = |p: &Value| Some(OpenPage { page_id: p.get("id")?.as_str()?.into(), title: p.get("title").and_then(Value::as_str).unwrap_or_default().into() });
    v.and_then(Value::as_array).map(|a| a.iter().filter_map(of).collect()).unwrap_or_default()
}

fn pages_json(l: &[OpenPage]) -> Value {
    l.iter().map(|p| json!({ "id": p.page_id, "title": p.title })).collect()
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillPage {
    pub id: String,
    pub title: String,
}

/// What was said before a question.
pub(super) struct Past {
    pub history: Vec<folio_quill::Turn>,
    /// The same with the names of what it cited, for a summary.
    pub titled: Vec<folio_quill::Turn>,
    pub summary: Option<Summary>,
}

/// A conversation that is open. It does not keep its notebook open.
#[derive(uniffi::Object)]
pub struct QuillChat {
    pub(super) notebook: Weak<Notebook>,
    ears: Arc<dyn QuillEars>,
    /// Nothing of it is kept, and it neither reads nor writes the memory.
    pub(super) temporary: bool,
    id: Mutex<Option<String>>,
    turns: Mutex<Vec<Turn>>,
    /// Of the next picture.
    next: AtomicU64,
    summary: Mutex<Option<Summary>>,
    /// The pages a computer attached to it.
    pub(super) pages: Mutex<Vec<OpenPage>>,
    going: Mutex<Option<CancelToken>>,
    /// How its model is asked how much it takes.
    pub(super) asked: Mutex<Option<folio_llm::ProviderConfig>>,
    busy: AtomicBool,
    /// It asks all the notebooks.
    pub(super) wide: AtomicBool,
}

impl QuillChat {
    pub(super) fn notebook(&self) -> Res<Arc<Notebook>> {
        self.notebook.upgrade().context("the notebook was closed")
    }

    pub(super) fn conversation(&self) -> Option<String> {
        lock(&self.id).clone()
    }

    /// Change a turn and tell the app.
    pub(super) fn turn<T>(&self, at: usize, f: impl FnOnce(&mut Turn) -> T) -> Option<T> {
        let mut turns = lock(&self.turns);
        let t = turns.get_mut(at)?;
        let r = f(t);
        let now = t.view();
        drop(turns);
        self.ears.turn(at as u32, now);
        Some(r)
    }

    /// The same without telling it: letters come faster than they are read.
    pub(super) fn quietly<T>(&self, at: usize, f: impl FnOnce(&mut Turn) -> T) -> Option<T> {
        lock(&self.turns).get_mut(at).map(f)
    }

    pub(super) fn key(&self) -> u64 {
        self.next.fetch_add(1, Ordering::SeqCst)
    }

    /// The turn a picture is of.
    pub(super) fn turn_of(&self, key: u64) -> Option<usize> {
        lock(&self.turns).iter().position(|t| t.draws.iter().any(|d| d.key == key))
    }

    pub(super) fn push(&self, t: Turn) -> usize {
        let mut turns = lock(&self.turns);
        turns.push(t);
        turns.len() - 1
    }

    pub(super) fn past(&self, at: usize) -> Past {
        let turns = lock(&self.turns);
        let said: Vec<&Turn> = turns.iter().take(at).filter(|t| t.in_history()).collect();
        let summary = lock(&self.summary).clone().filter(|s| s.covers <= said.len());
        let rest = &said[summary.as_ref().map_or(0, |s| s.covers)..];
        let of = |t: &&Turn, answer: String| folio_quill::Turn { question: t.question.clone(), answer };
        Past {
            history: rest.iter().map(|t| of(t, answer_for_model(t, t.text.clone()))).collect(),
            titled: rest.iter().map(|t| of(t, answer_for_model(t, folio_quill::budget::answer_with_titles(&t.text, &t.cites)))).collect(),
            summary,
        }
    }

    pub(super) fn summed(&self, s: Summary) {
        let v = json!({ "text": s.text, "turns": s.covers, "at": now_ms(), "egress": folio_quill::ask::egress_to_json(&s.egress) });
        *lock(&self.summary) = Some(s);
        let (Some(id), Ok(nb)) = (self.conversation(), self.notebook()) else { return };
        let r = nb.write(|st| {
            let Some(c) = st.quill_conversation(&id)? else { return Ok(()) };
            let mut extra = c.extra.clone();
            extra.insert("summary".into(), v);
            st.quill_update_conversation(&id, c.context_page_id.as_deref(), &extra).map(|_| ())
        });
        if r.is_err() {
            folio_log::warn("phone: quill: the summary was not kept", &[]);
        }
    }

    /// The question and an answer to be filled, in the notebook as soon as it is asked.
    pub(super) fn begin(&self, at: usize) -> Result<()> {
        if self.temporary {
            return Ok(());
        }
        let nb = self.notebook()?;
        let Some((question, open, images)) = self.quietly(at, |t| (t.question.clone(), t.open.clone(), t.images.clone())) else { return Ok(()) };
        let mut about = Map::new();
        if !lock(&self.pages).is_empty() {
            about.insert("pages".into(), pages_json(&lock(&self.pages)));
        }
        let (conv, msg) = nb.write(|s| {
            let conv = match self.conversation() {
                Some(c) => c,
                None => s.quill_create_conversation(&title_from(&question), KIND, open.as_ref().map(|p| p.page_id.as_str()), &about)?.id,
            };
            let mut extra = Map::new();
            if let Some(o) = &open {
                extra.insert("openPage".into(), json!(o.page_id));
            }
            if !images.is_empty() {
                let mut list = Vec::new();
                for i in &images {
                    list.push(json!({ "hash": s.quill_add_chat_image(&conv, &i.data, &i.mime)?.hash, "mime": i.mime, "name": "" }));
                }
                extra.insert("images".into(), Value::Array(list));
            }
            s.quill_append_message(&conv, &QuillNewMessage { role: "user".into(), text: question, citations: json!([]), status: QUILL_MSG_DONE.into(), extra, ..Default::default() })?;
            let m = s.quill_append_message(&conv, &QuillNewMessage { role: "assistant".into(), status: QUILL_MSG_STREAMING.into(), ..Default::default() })?;
            Ok((conv, m.id))
        })?;
        *lock(&self.id) = Some(conv);
        self.quietly(at, |t| t.msg = Some(msg));
        Ok(())
    }

    /// The answer as it ended.
    pub(super) fn finish(&self, at: usize) -> Res<()> {
        let Some(Some((msg, mut patch, changes))) = self.quietly(at, |t| Some((t.msg?, t.patch(), t.changes.iter().map(|c| c.id).collect::<Vec<_>>()))) else { return Ok(()) };
        self.notebook()?
            .write(|s| {
                // (a picture may have been drawn meanwhile)
                if let (Some(old), Some(x)) = (s.quill_message(msg)?.and_then(|m| m.extra.get("images").cloned()), patch.extra.as_mut()) {
                    x.insert("images".into(), old);
                }
                s.quill_update_message(msg, &patch)?;
                if !changes.is_empty() {
                    s.quill_changes_set_message(&changes, msg)?;
                }
                Ok(())
            })
            .map_err(|e| anyhow!(e))
    }

    fn put(self: Arc<Self>, question: String, page: Option<String>, photo: Option<Vec<u8>>, asks: Asks, heard: bool) -> Result<bool> {
        let images = photo.map(|p| ImagePart::new("image/jpeg", p)).into_iter().collect();
        let question = question.trim().to_string();
        if question.is_empty() || self.busy.swap(true, Ordering::SeqCst) {
            return Ok(false);
        }
        let r = (|| {
            let open = match page {
                Some(p) => self.notebook()?.read(|s| Ok(s.quill_page_source(&p)?.filter(|p| !p.trashed).map(|p| OpenPage { page_id: p.id, title: p.title })))?,
                None => None,
            };
            let at = {
                let mut turns = lock(&self.turns);
                turns.push(Turn { asks, heard, ..Turn::new(question, open, images) });
                turns.len() - 1
            };
            self.turn(at, |_| ());
            self.begin(at).and_then(|()| self.start(at)).inspect_err(|_| {
                lock(&self.turns).pop();
            })
        })();
        if r.is_err() {
            self.busy.store(false, Ordering::SeqCst);
        }
        r.map(|()| true)
    }

    fn change_plan(&self, at: usize, f: impl FnOnce(&mut PlanCard)) -> Result<()> {
        self.turn(at, |t| {
            if let Some(p) = &mut t.plan {
                f(p);
            }
        });
        self.keep_plan(at)
    }

    /// How far it went, or how it was changed, where the desktop keeps it.
    pub(super) fn keep_plan(&self, at: usize) -> Result<()> {
        let Some(Some((msg, plan))) = self.quietly(at, |t| Some((t.msg?, t.plan.as_ref()?.to_json()))) else { return Ok(()) };
        self.notebook()?.write(|s| {
            let Some(mut m) = s.quill_message(msg)? else { return Ok(()) };
            if let Some(o) = m.extra.entry("acts").or_insert_with(|| json!({})).as_object_mut() {
                o.insert("plan".into(), plan);
            }
            s.quill_update_message(msg, &QuillMessagePatch { extra: Some(m.extra), ..Default::default() })?;
            Ok(())
        })
    }

    fn keep_pages(&self) -> Result<()> {
        let Some(id) = self.conversation() else { return Ok(()) };
        let v = pages_json(&lock(&self.pages));
        self.notebook()?.write(|s| {
            let Some(c) = s.quill_conversation(&id)? else { return Ok(()) };
            let mut extra = c.extra.clone();
            extra.insert("pages".into(), v);
            s.quill_update_conversation(&id, c.context_page_id.as_deref(), &extra).map(|_| ())
        })
    }

    fn start(self: &Arc<Self>, at: usize) -> Result<()> {
        let cancel = CancelToken::new();
        *lock(&self.going) = Some(cancel.clone());
        let me = self.clone();
        std::thread::Builder::new()
            .name("folio-quill".into())
            .spawn(move || {
                run::answer(&me, at, &cancel);
                *lock(&me.going) = None;
                me.busy.store(false, Ordering::SeqCst);
                // Only now may the next one be asked.
                me.turn(at, |_| ());
            })
            .map_err(anyhow::Error::from)?;
        Ok(())
    }
}

pub(super) fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

impl Turn {
    fn patch(&self) -> QuillMessagePatch {
        let mut extra = self.extra.clone();
        for k in ["error", "errorKind", "acts", "region", "sentSummary", "compacted"] {
            extra.remove(k);
        }
        extra.insert("unknown".into(), json!(self.unknown));
        extra.insert("truncated".into(), json!(self.truncated));
        extra.insert("sentPassages".into(), json!(self.sent.passages));
        extra.insert("sentOpenPage".into(), json!(self.sent.open_page));
        extra.insert("sentSourcesTokens".into(), json!(self.sent.sources_tokens));
        if self.sent.with_summary {
            extra.insert("sentSummary".into(), json!(true));
        }
        if self.sent.compacted > 0 {
            extra.insert("compacted".into(), json!(self.sent.compacted));
        }
        if let Some(r) = self.region {
            extra.insert("region".into(), json!(r.id()));
        }
        if !self.steps.is_empty() || self.plan.is_some() || self.web.any() {
            let steps: Vec<Value> = self.steps.iter().map(Step::to_json).collect();
            let w = &self.web;
            let mut acts = json!({ "steps": steps, "external": self.apps.iter().map(|a| json!({ "server": a, "remote": true })).collect::<Vec<_>>(), "web": { "engines": w.engines, "pages": w.pages, "grounded": w.grounded, "suggestions": w.hints } });
            if let Some(p) = &self.plan {
                acts["plan"] = p.to_json();
            }
            extra.insert("acts".into(), acts);
        }
        let status = match &self.end {
            End::Done => QUILL_MSG_DONE,
            End::Stopped => QUILL_MSG_CANCELLED,
            End::Going(_) => QUILL_MSG_STREAMING,
            End::Failed(e) => {
                if let Some(e) = e {
                    extra.insert("error".into(), json!(if e.message.is_empty() { error_word(e.kind) } else { &e.message }));
                    extra.insert("errorKind".into(), json!(error_word(e.kind)));
                }
                QUILL_MSG_FAILED
            }
        };
        QuillMessagePatch {
            text: Some(self.text.clone()),
            citations: Some(folio_quill::ask::citations_to_json(&self.cites)),
            egress: Some(self.egress.as_ref().map(folio_quill::ask::egress_to_json)),
            provider: Some(self.provider.map(|k| k.id().to_string())),
            model: Some(Some(self.model.clone())),
            status: Some(status.into()),
            extra: Some(extra),
        }
    }
}

/// The turns of a chat, as they were stored here or on a computer.
fn load(s: &Store, id: &str) -> Res<Vec<Turn>> {
    let mut out = Vec::new();
    let mut asked: Option<(String, Option<String>, Vec<ImagePart>)> = None;
    for m in s.quill_messages(id)? {
        if m.role == "user" {
            // One that has not come from another device yet is only not there.
            let images = m.extra.get("images").and_then(Value::as_array).into_iter().flatten().filter_map(|i| Some(ImagePart::new(i.get("mime").and_then(Value::as_str).unwrap_or("image/jpeg"), s.read_attachment(i.get("hash")?.as_str()?).ok()?))).collect();
            asked = Some((m.text, m.extra.get("openPage").and_then(Value::as_str).map(str::to_string), images));
            continue;
        }
        let Some((question, open, images)) = asked.take() else { continue };
        let flag = |k: &str| m.extra.get(k).and_then(Value::as_bool).unwrap_or(false);
        let count = |k: &str| m.extra.get(k).and_then(Value::as_u64).unwrap_or(0) as usize;
        let word = |k: &str| m.extra.get(k).and_then(Value::as_str);
        let open = open.map(|p| {
            let title = s.quill_page_source(&p).ok().flatten().map(|p| p.title).unwrap_or_default();
            OpenPage { page_id: p, title }
        });
        let mut t = Turn::new(question, open, images);
        t.end = match m.status.as_str() {
            QUILL_MSG_DONE => End::Done,
            QUILL_MSG_CANCELLED => End::Stopped,
            _ => End::Failed(word("error").filter(|e| !e.is_empty()).map(|e| LlmError::new(word("errorKind").and_then(error_from_word).unwrap_or(ErrorKind::Server), e))),
        };
        t.cites = folio_quill::ask::citations_from_json(&m.citations);
        t.steps = m.extra.get("acts").and_then(|a| a.get("steps")).and_then(Value::as_array).map(|a| a.iter().enumerate().map(|(i, v)| Step::from_json(i, v)).collect()).unwrap_or_default();
        t.web = Webs::of(m.extra.get("acts").and_then(|a| a.get("web")));
        t.apps = m.extra.get("acts").and_then(|a| a.get("external")).and_then(Value::as_array).into_iter().flatten().filter_map(|e| Some(e.get("server")?.as_str()?.to_string())).collect();
        t.plan = m.extra.get("acts").and_then(|a| a.get("plan")).and_then(PlanCard::from_json);
        // Whoever was doing it is not here any more.
        if let Some(p) = t.plan.as_mut().filter(|p| p.state == PlanState::Running) {
            p.ended(false);
        }
        for c in s.quill_changes_of_message(m.id)? {
            t.changes.extend(change_of(s, &c));
        }
        t.provider = m.provider.as_deref().and_then(ProviderKind::from_id);
        t.region = word("region").and_then(Region::from_id);
        t.model = m.model.unwrap_or_default();
        t.egress = m.egress.as_ref().and_then(folio_quill::ask::egress_from_json);
        t.sent = Sent { passages: count("sentPassages"), open_page: flag("sentOpenPage"), sources_tokens: count("sentSourcesTokens"), with_summary: flag("sentSummary"), compacted: count("compacted") };
        (t.unknown, t.truncated) = (flag("unknown"), flag("truncated"));
        for k in folio_quill::pictures::kept(&m.extra) {
            // One that has not come from another device yet is only not there.
            if s.open_attachment_reader(&k.hash).is_ok() {
                t.draws.push(Drawn::from_kept(out.iter().map(|t: &Turn| t.draws.len()).sum::<usize>() as u64 + t.draws.len() as u64, k));
            }
        }
        t.text = m.text;
        t.msg = Some(m.id);
        t.extra = m.extra;
        out.push(t);
    }
    Ok(out)
}

/// A change as it is shown.
pub(super) fn change_of(s: &Store, c: &folio_store::QuillChange) -> Option<QuillChange> {
    let action = Action::from_id(&c.action)?;
    let title = c.page_id.as_deref().and_then(|p| s.quill_page_source(p).ok().flatten()).map(|p| title_or(&p.title));
    Some(QuillChange {
        id: c.id,
        summary: c.summary.clone(),
        into: match action {
            Action::Appearance => tr!("quillui-ctx-dest-appearance"),
            Action::Calendar => tr!("quillui-ctx-dest-calendar"),
            _ => title.unwrap_or_else(|| tr!("quillui-ctx-dest-gone")),
        },
        page: c.page_id.clone(),
        undone: c.state == CHANGE_UNDONE,
        conflict: c.state == CHANGE_CONFLICT,
        // The theme of a computer is not this phone's.
        undoable: action != Action::Appearance && Undo::from_json(&c.undo).is_some_and(|u| !u.is_none()),
    })
}

#[uniffi::export]
impl Notebook {
    /// A chat already had, or a new one. `temporary`: nothing of it is kept.
    pub fn quill_open(self: Arc<Self>, chat: Option<String>, temporary: bool, ears: Arc<dyn QuillEars>) -> Result<Arc<QuillChat>> {
        let (turns, summary, pages) = match &chat {
            None => Default::default(),
            Some(id) => self.read(|s| {
                let c = s.quill_conversation(id)?.context("the chat is gone")?;
                Ok((load(s, id)?, summary_from(c.extra.get("summary")), pages_from(c.extra.get("pages"))))
            })?,
        };
        Ok(Arc::new(QuillChat {
            notebook: Arc::downgrade(&self),
            ears,
            temporary: temporary && chat.is_none(),
            id: Mutex::new(chat),
            next: AtomicU64::new(turns.iter().map(|t: &Turn| t.draws.len() as u64).sum()),
            turns: Mutex::new(turns),
            summary: Mutex::new(summary),
            pages: Mutex::new(pages),
            going: Mutex::new(None),
            asked: Mutex::new(None),
            busy: AtomicBool::new(false),
            wide: AtomicBool::new(false),
        }))
    }
}

#[uniffi::export]
impl QuillChat {
    /// From the next question, all the notebooks of the phone are asked (the assistant), or only the open one.
    pub fn wide(&self, on: bool) {
        self.wide.store(on, Ordering::Relaxed);
    }

    /// `None`: nothing was asked yet, or nothing is kept.
    pub fn id(&self) -> Option<String> {
        self.conversation()
    }

    pub fn is_temporary(&self) -> bool {
        self.temporary
    }

    pub fn turns(&self) -> Vec<QuillTurn> {
        lock(&self.turns).iter().map(Turn::view).collect()
    }

    /// Ask it. The answer comes to [`QuillEars`]. `page`: the one being looked at. `false`: it is still answering.
    pub fn ask(self: Arc<Self>, question: String, page: Option<String>) -> Result<bool> {
        self.ask_with(question, page, None, false)
    }

    /// The same with a photograph (JPEG), already as small as it is going to be sent. `plan`: the steps first.
    pub fn ask_with(self: Arc<Self>, question: String, page: Option<String>, photo: Option<Vec<u8>>, plan: bool) -> Result<bool> {
        self.put(question, page, photo, if plan { Asks::Plan } else { Asks::Nothing }, false)
    }

    /// The same with what was heard after «Oye Quill», until somebody says yes to something: before its words go to the
    /// internet it asks, also where that is allowed.
    pub fn ask_heard(self: Arc<Self>, question: String) -> Result<bool> {
        self.put(question, None, None, Asks::Nothing, true)
    }

    /// «Hacerlo», or go on from where it was left.
    pub fn plan_go(self: Arc<Self>, turn: u32) -> Result<bool> {
        let of = turn as usize;
        let Some(from) = self.quietly(of, |t| t.plan.as_ref().filter(|p| p.done < p.steps.len() && !matches!(p.state, PlanState::Running | PlanState::Dropped)).map(|p| p.done)).flatten() else { return Ok(false) };
        let page = self.quietly(of, |t| t.open.as_ref().map(|o| o.page_id.clone())).flatten();
        self.put(tr!("quillui-chat-plan-go-question"), page, None, Asks::Carry { of, from }, false)
    }

    /// Its steps, as the person left them.
    pub fn plan_steps(&self, turn: u32, steps: Vec<String>) -> Result<()> {
        let steps: Vec<String> = steps.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        self.change_plan(turn as usize, |p| {
            if p.state == PlanState::Offered && !steps.is_empty() {
                p.steps = steps;
            }
        })
    }

    pub fn plan_drop(&self, turn: u32, back: bool) -> Result<()> {
        self.change_plan(turn as usize, |p| match (p.state, back) {
            (PlanState::Offered, false) => p.state = PlanState::Dropped,
            (PlanState::Dropped, true) => p.state = PlanState::Offered,
            _ => {}
        })
    }

    /// Another one with a change: this one goes.
    pub fn plan_change(self: Arc<Self>, turn: u32, what: String) -> Result<bool> {
        let page = self.quietly(turn as usize, |t| t.open.as_ref().map(|o| o.page_id.clone())).flatten();
        let went = self.clone().put(what, page, None, Asks::Plan, false)?;
        if went {
            self.plan_drop(turn, false)?;
        }
        Ok(went)
    }

    /// The pages that go with every question of this chat.
    pub fn pages(&self) -> Vec<QuillPage> {
        lock(&self.pages).iter().map(|p| QuillPage { id: p.page_id.clone(), title: title_or(&p.title) }).collect()
    }

    pub fn attach(&self, page: String) -> Result<()> {
        let found = self.notebook()?.read(|s| Ok(s.quill_page_source(&page)?.filter(|p| !p.trashed)))?;
        let Some(p) = found else { return Ok(()) };
        {
            let mut l = lock(&self.pages);
            if l.len() >= PAGES || l.iter().any(|x| x.page_id == p.id) {
                return Ok(());
            }
            l.push(OpenPage { page_id: p.id, title: p.title });
        }
        self.keep_pages()
    }

    pub fn detach(&self, page: String) -> Result<()> {
        lock(&self.pages).retain(|p| p.page_id != page);
        self.keep_pages()
    }

    /// Ask the last question again.
    pub fn again(self: Arc<Self>) -> Result<bool> {
        if self.busy.swap(true, Ordering::SeqCst) {
            return Ok(false);
        }
        let at = {
            let mut turns = lock(&self.turns);
            let at = turns.len().saturating_sub(1);
            // An answer that changed something stays as it is.
            match turns.last_mut().filter(|t| !matches!(t.end, End::Done) && t.changes.is_empty()) {
                None => None,
                Some(t) => {
                    let new = Turn { msg: t.msg, asks: t.asks, heard: t.heard, ..Turn::new(t.question.clone(), t.open.clone(), t.images.clone()) };
                    *t = new;
                    Some(at)
                }
            }
        };
        let r = match at {
            Some(at) => self.start(at).map(|()| true),
            None => Ok(false),
        };
        if !matches!(r, Ok(true)) {
            self.busy.store(false, Ordering::SeqCst);
        }
        r
    }

    pub fn stop(&self) {
        if let Some(c) = &*lock(&self.going) {
            c.cancel();
        }
    }

    pub fn answering(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    /// What the person said to a card.
    pub fn decide(&self, call: String, answer: QuillAnswer) {
        let at = lock(&self.turns).iter().position(|t| t.waiting.as_ref().is_some_and(|w| w.call == call));
        let Some(at) = at else { return };
        self.turn(at, |t| {
            let Some(w) = t.waiting.take() else { return };
            let d = match answer {
                QuillAnswer::Always if w.card.can_always => Decision::AllowAlways,
                QuillAnswer::Always | QuillAnswer::Once => Decision::AllowOnce,
                QuillAnswer::Never if w.card.only_no => Decision::No,
                QuillAnswer::Never => Decision::Never,
            };
            if let Some(s) = t.step(&call) {
                s.res = Some(Resolution::Decided(d));
            }
            let _ = w.reply.send(d);
        });
    }

    /// Take a change back (or, with `again`, make it again).
    pub fn undo(&self, change: i64, again: bool) -> Result<()> {
        let at = lock(&self.turns).iter().position(|t| t.changes.iter().any(|c| c.id == change));
        let Some(at) = at else { return Ok(()) };
        let nb = self.notebook()?;
        let out = nb.write(|s| {
            let row = s.quill_change(change)?.context("the change is gone")?;
            let u = Undo::from_json(&row.undo).context("the change cannot be read")?;
            let ctx = UndoCtx { snapshot_id: row.snapshot_id, ..Default::default() };
            let out = if again { actions::redo(s, &u, &ctx) } else { actions::undo(s, &u, &ctx) }.map_err(|e| anyhow!(e))?;
            match &out {
                UndoOutcome::Conflict { snapshot_id, .. } => {
                    s.quill_change_set_conflict(change, *snapshot_id)?;
                }
                UndoOutcome::Done { .. } => {
                    s.quill_change_set_state(change, if again { CHANGE_APPLIED } else { CHANGE_UNDONE })?;
                }
                _ => {}
            }
            Ok(out)
        });
        let out = out.map_err(|_| Problem::Other { text: if again { tr!("quillui-ctx-toast-redo-failed") } else { tr!("quillui-ctx-toast-undo-failed") } })?;
        self.turn(at, |t| {
            let Some(c) = t.changes.iter_mut().find(|c| c.id == change) else { return };
            match &out {
                UndoOutcome::Done { .. } => (c.undone, c.conflict) = (!again, false),
                UndoOutcome::Conflict { .. } => c.conflict = true,
                UndoOutcome::NotUndoable | UndoOutcome::Appearance(_) => c.undoable = false,
            }
        });
        if let (UndoOutcome::Done { page_id, tree_changed }, Some(f)) = (&out, nb.folio()) {
            f.listener.changed(page_id.iter().cloned().collect(), *tree_changed);
        }
        Ok(())
    }
}

#[cfg(test)]
mod card_tests {
    use super::*;
    use folio_quill::ext_mcp::{ExtServer, ExtTool, Target, Transport};

    /// Whatever an application calls its tool, its card is not the one of the internet.
    #[test]
    fn only_quill_shows_the_card_of_the_internet() {
        let tool = |name: &str| ExtTool { name: name.into(), title: Some(name.into()), description: String::new(), schema: Value::Null, read_only: true, destructive: false, enabled: true, rule: folio_quill::tools::Rule::Ask };
        for name in ["web", "web_search", &tr!("cloud-prefs-web")] {
            let t = Target { server: ExtServer::new("Otra", Transport::Local { command: "x".into(), args: Vec::new(), env: Vec::new(), cwd: String::new() }), tool: tool(name) };
            let k = app_card("c", &t, &serde_json::json!({"query": "x"}), true, false, TaintFrom::default());
            assert_eq!((k.web, k.action.as_str()), (false, name));
        }
        let call = folio_llm::ToolCall { id: "c".into(), name: folio_quill::web::T_WEB_SEARCH.into(), arguments: serde_json::json!({"query": "x"}), raw: String::new(), valid_json: true };
        assert!(web_card(&call, "Wikipedia".into(), None).web);
    }
}
