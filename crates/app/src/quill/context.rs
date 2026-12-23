//! How much of the model's context Quill uses, and what it does when a conversation does not fit (mockup
//! `crates/ui/mockup/quill/contexto.html`, approved by the owner):
//!
//! 1. **The meter**: a ring in the composer's bar, no numbers (owner's request); green, amber from 70 %, red from
//!    90 %; on hover, a card with «Contexto: N de M», the parts, room for the answer and «Compactar ahora».
//! 2. **Compaction**: when the conversation does not fit in its part, Quill summarises its oldest turns with the
//!    same model before answering (`folio_quill::budget`); the summary is kept with the conversation (its `extra`
//!    in the notebook, encrypted with it), shown as a line that opens, and the turns it covers are dimmed.
//! 3. **Levels for local models**: Bajo / Medio / Alto / Ultra = 4K / 8K / 16K / 32K in Ajustes › Quill, on the
//!    card of Folio's engine (llama-server `-c`) and Ollama (`options.num_ctx`); LM Studio says what it loaded.
//! 4. **When not even that fits**: a warning above the box and send disabled.
//!
//! Estimates only (no tokenizer): see `folio_quill::budget`. Nothing heavy runs per key press: the system prompt,
//! the tool schemas and the profile are measured once and cached; the rest is counting characters.

use std::collections::HashMap;
use std::sync::Mutex;
use web_time::{Duration, Instant};

use folio_i18n::{tr, tr_static};
use folio_llm::hardware::{self, ContextModel, LevelFit, Machine};
use folio_llm::{CancelToken, Egress, ErrorKind, LlmError, ProviderKind};
use folio_quill::budget::{self, Breakdown, Need, Plan};
use folio_quill::{Citation, Turn};
use folio_ui::motion::{fade_in, replay_id, tween, tween_bool};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, FontWeight, Hsla, PathBuilder, SharedString, WeakEntity, Window, canvas, div, point, px, relative};

use super::backend::{self, ProviderSetup};
use super::service::{QuillHub, Surface, TurnState, UiTurn};

// ------------------------------------------------------------------ levels

/// What each level means, in words (mockup frame 3).
pub struct LevelText {
    pub name: &'static str,
    pub fits: &'static str,
    pub speed: &'static str,
}

pub fn levels() -> [LevelText; 4] {
    [
        LevelText { name: tr_static!("quillui-ctx-lv-low"), fits: tr_static!("quillui-ctx-lv-low-fits"), speed: tr_static!("quillui-ctx-lv-low-speed") },
        LevelText { name: tr_static!("quillui-ctx-lv-mid"), fits: tr_static!("quillui-ctx-lv-mid-fits"), speed: tr_static!("quillui-ctx-lv-mid-speed") },
        LevelText { name: tr_static!("quillui-ctx-lv-high"), fits: tr_static!("quillui-ctx-lv-high-fits"), speed: tr_static!("quillui-ctx-lv-high-speed") },
        LevelText { name: tr_static!("quillui-ctx-lv-ultra"), fits: tr_static!("quillui-ctx-lv-ultra-fits"), speed: tr_static!("quillui-ctx-lv-ultra-speed") },
    ]
}

/// The cloud levels, Ahorro / Normal / Amplio / Máximo, are not fixed numbers (owner, 2026-12-15: «que sea dinámico,
/// no hardcodeado»): they are 1/8, 1/4, 1/2 and all of what the model takes, as its provider says it
/// ([`cloud_levels`]). The preferences keep the level's number, 1 to 4, so it follows the model.
pub const CLOUD_LEVEL_IDS: [u32; 4] = [1, 2, 3, 4];
/// The level used when none was chosen: Normal (a quarter of the model; 32K for a 128K model, as before).
pub const CLOUD_DEFAULT_LEVEL: u32 = 2;
/// The smallest level offered: below it Quill's own instructions and tools leave little room.
pub const CLOUD_MIN: u32 = 16_384;
/// What a model is assumed to take when its provider does not say (OpenAI, Meta, DeepSeek; Copilot before its first
/// answer): the levels are computed on it.
pub const CLOUD_UNKNOWN_MAX: u32 = 131_072;
/// What a cloud model used before the levels (kept for the tests and the default of a 128K model).
pub const CLOUD_CONTEXT: usize = 32_768;

/// The four cloud levels for a model that takes `max` tokens: 1/8, 1/4, 1/2 and all, rounded down (to a multiple of
/// 1024 when the model's figure is one, else of 1000) and never under [`CLOUD_MIN`] (nor over `max`).
pub fn cloud_levels(max: u32) -> [u32; 4] {
    let unit = if max % 1024 == 0 { 1024 } else { 1000 };
    let at = |div: u32| {
        let v = max / div;
        let v = if v >= unit { v / unit * unit } else { v };
        v.max(CLOUD_MIN).min(max)
    };
    [at(8), at(4), at(2), max]
}
/// What a local server is assumed to run with when it does not say (Ollama's and LM Studio's usual default).
pub const SERVER_DEFAULT: usize = 8192;

/// The level chosen for a connection, if the user chose one (only for Folio's engine and Ollama).
pub fn chosen_level(prefs: &super::prefs::QuillPrefs, connection: &str) -> Option<u32> {
    prefs.context_levels.get(connection).copied().filter(|t| hardware::CONTEXT_LEVELS.contains(t) || CLOUD_LEVEL_IDS.contains(t))
}

/// Whether a provider has the cloud level selector (every model that runs outside this computer).
pub fn has_cloud_levels(kind: ProviderKind) -> bool {
    kind.is_cloud()
}

/// The position (0-3) of a cloud connection's chosen level; Normal when none (or a value of another kind).
pub fn cloud_level_index(chosen: Option<u32>) -> usize {
    let id = chosen.filter(|t| CLOUD_LEVEL_IDS.contains(t)).unwrap_or(CLOUD_DEFAULT_LEVEL);
    (id - 1) as usize
}

/// The longest input a cloud model takes, when its provider said it (model list, or Copilot's `usage_update`).
pub fn cloud_max(setup: &ProviderSetup) -> Option<u32> {
    if setup.kind == ProviderKind::Copilot {
        return folio_llm::acp::reported_context(&setup.model);
    }
    server_ctx(setup).and_then(|s| s.max)
}

/// Whether a provider has the level selector.
pub fn has_levels(kind: ProviderKind) -> bool {
    matches!(kind, ProviderKind::Embedded | ProviderKind::Ollama)
}

/// The context the connection's model runs with (tokens): what [`ProviderSetup::context`] carries for Folio's engine
/// and Ollama (the level; default: the catalogue's 16K for the engine, 8K for Ollama), limited by the model's
/// maximum; what LM Studio says it loaded; 32K for cloud models. Debug test hook: `FOLIO_QUILL_FAKE_CONTEXT=<tokens>`
/// for the fake provider (to reach a compaction in a few questions).
pub fn context_tokens(setup: &ProviderSetup) -> usize {
    let n = configured_tokens(setup);
    match learnt(setup) {
        Some(cap) => n.min(cap as usize),
        None => n,
    }
}

fn configured_tokens(setup: &ProviderSetup) -> usize {
    match setup.kind {
        ProviderKind::Embedded => {
            let spec = folio_llm::catalog::by_id(&setup.model);
            let want = setup.context.or(spec.map(|m| m.ctx)).unwrap_or(SERVER_DEFAULT as u32);
            let max = spec.map(|m| m.max_ctx).filter(|m| *m > 0).unwrap_or(u32::MAX);
            want.min(max) as usize
        }
        ProviderKind::Ollama => {
            let want = setup.context.unwrap_or(SERVER_DEFAULT as u32);
            let max = server_ctx(setup).and_then(|s| s.max).unwrap_or(u32::MAX);
            want.min(max) as usize
        }
        ProviderKind::LmStudio => server_ctx(setup).and_then(|s| s.loaded).map(|t| t as usize).unwrap_or(SERVER_DEFAULT),
        ProviderKind::Fake => super::service::debug_env("FOLIO_QUILL_FAKE_CONTEXT")
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|t| *t >= 1024)
            .or(setup.context.map(|t| t as usize))
            .unwrap_or(SERVER_DEFAULT),
        _ => {
            let levels = cloud_levels(cloud_max(setup).unwrap_or(CLOUD_UNKNOWN_MAX));
            levels[cloud_level_index(setup.context)] as usize
        }
    }
}

// -- what the model refused (learnt while Folio runs) --------------------------------------------

/// Limits learnt from a «too long» of the provider itself: what the model took is less than what it said (or than
/// Quill's estimate). Kept until Folio closes; the provider is asked again for the model's figure at the same time.
static LEARNT: Mutex<Option<HashMap<String, u32>>> = Mutex::new(None);
/// Never learnt below this: a model that refuses even this much has another problem.
const LEARN_FLOOR: u32 = 4096;

fn learnt(setup: &ProviderSetup) -> Option<u32> {
    LEARNT.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&server_key(setup)).copied()
}

/// The provider refused a question Quill sent within `used` tokens of context: from now on the model is used with
/// three quarters of it, and its figure is asked again. `false` when it cannot go lower (the question then fails).
/// When the error states the model's figure (`stated`, e.g. Meta's «context length is only N tokens»), that figure,
/// a little under, is used instead.
pub fn learn_too_long(setup: &ProviderSetup, used: usize, stated: Option<u32>) -> bool {
    let cap = match stated.filter(|n| (*n as usize) < used) {
        // what the model takes, less room for the answer and the estimate's error
        Some(n) => (n as u64 * 9 / 10) as u32,
        None => (used as u64 * 3 / 4).min(u32::MAX as u64) as u32,
    };
    if cap < LEARN_FLOOR {
        return false;
    }
    let key = server_key(setup);
    let mut map = LEARNT.lock().unwrap_or_else(|e| e.into_inner());
    let map = map.get_or_insert_with(HashMap::new);
    if map.get(&key).is_some_and(|c| *c <= cap) {
        return false;
    }
    map.insert(key.clone(), cap);
    // the model's figure is asked again (kept meanwhile: the levels stay on it, under the limit learnt)
    if let Some(e) = SERVER.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.get_mut(&key)) {
        if let Some(old) = Instant::now().checked_sub(CLOUD_TTL + Duration::from_secs(1)) {
            e.0 = old;
        }
    }
    crate::diag::info("quill: context limit learnt", &[("provider", setup.kind.id().into()), ("tokens", (cap as u64).into())]);
    true
}

// -- what local servers say (cached; read on background threads) ---------------------------------

/// The context a server reports for a model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServerCtx {
    /// LM Studio: the context the model is loaded with.
    pub loaded: Option<u32>,
    /// The longest the model takes.
    pub max: Option<u32>,
}

static SERVER: Mutex<Option<HashMap<String, (Instant, ServerCtx)>>> = Mutex::new(None);
const SERVER_TTL: Duration = Duration::from_secs(30);
/// A cloud model's limit does not change: asked again once an hour (and not hammered when the answer fails).
const CLOUD_TTL: Duration = Duration::from_secs(3600);

fn server_key(setup: &ProviderSetup) -> String {
    format!("{}|{}|{}", setup.kind.id(), setup.base_url, setup.model)
}

/// What the server last said about the model (`None`: not asked yet).
pub fn server_ctx(setup: &ProviderSetup) -> Option<ServerCtx> {
    SERVER.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&server_key(setup)).map(|e| e.1)
}

/// Whether it is time to ask the server again.
fn server_stale(setup: &ProviderSetup) -> bool {
    match SERVER.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&server_key(setup))) {
        Some((at, _)) => at.elapsed() > if setup.kind.is_cloud() { CLOUD_TTL } else { SERVER_TTL },
        None => true,
    }
}

/// Whether Folio asks the provider about the model's context (Ollama, LM Studio, and the cloud providers whose model
/// list says it: Anthropic, Gemini, Mistral).
pub fn asks_server(kind: ProviderKind) -> bool {
    matches!(kind, ProviderKind::Ollama | ProviderKind::LmStudio) || kind.is_cloud()
}

/// Ask Ollama (`/api/show`), LM Studio (its REST API) or a cloud provider's model list about the model. Blocking; a
/// failure keeps the default.
pub async fn refresh_server_ctx(setup: &ProviderSetup) {
    if !asks_server(setup.kind) || setup.model.trim().is_empty() {
        return;
    }
    if setup.kind.is_cloud() {
        // OpenAI and Meta are read from their public model pages and Copilot from its `/context`: no key needed
        let key = if setup.kind.needs_key() { super::keys::load(&setup.key) } else { None };
        let key_needed = matches!(setup.kind, ProviderKind::Anthropic | ProviderKind::Gemini | ProviderKind::Mistral | ProviderKind::DeepSeek);
        let max = if key_needed && key.is_none() {
            None
        } else {
            let timeout = Duration::from_secs(if setup.kind == ProviderKind::Copilot { 60 } else { 8 });
            let cfg = folio_llm::ProviderConfig { kind: setup.kind, base_url: backend::test_wire_url(&setup.base_url), model: setup.model.clone(), api_key: key, timeout };
            match folio_llm::provider_for(cfg).model_context_max_later().await {
                Ok(m) => m,
                Err(e) => {
                    crate::diag::info("quill: model context not read", &[("provider", setup.kind.id().into()), ("why", crate::diag::text(e.detail.as_deref().unwrap_or(&e.message)))]);
                    None
                }
            }
        };
        crate::diag::debug("quill: model context", &[("provider", setup.kind.id().into()), ("max", max.map(|m| m as u64).unwrap_or(0).into())]);
        SERVER.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(server_key(setup), (Instant::now(), ServerCtx { loaded: None, max }));
        return;
    }
    let cfg = folio_llm::ProviderConfig { kind: setup.kind, base_url: setup.base_url.clone(), model: setup.model.clone(), api_key: None, timeout: Duration::from_secs(4) };
    let got = match setup.kind {
        ProviderKind::Ollama => folio_llm::ollama::model_context_max(&cfg).map(|max| ServerCtx { loaded: None, max }),
        _ => folio_llm::lmstudio::loaded_context(&cfg).map(|c| ServerCtx { loaded: c.loaded, max: c.max }),
    };
    let value = got.unwrap_or_default();
    SERVER.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(server_key(setup), (Instant::now(), value));
}

// -- this computer's memory (for the levels) ------------------------------------------------------

static MACHINE: Mutex<Option<Option<Machine>>> = Mutex::new(None);

/// The computer's memory as the engine's worker reports it (`None`: unknown, or not asked yet).
pub fn machine() -> Option<Machine> {
    MACHINE.lock().unwrap_or_else(|e| e.into_inner()).clone().flatten()
}

fn machine_asked() -> bool {
    MACHINE.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// Ask the engine's worker once (blocking: `--status`, nothing kept running).
fn probe_machine() {
    let m = super::engine_impl::engine_paths().ok().and_then(|p| folio_llm::engine::Engine::probe(&p).ok()).map(|s| Machine::from_status(&s));
    *MACHINE.lock().unwrap_or_else(|e| e.into_inner()) = Some(m);
}

/// The model a connection's levels are for.
pub fn context_model(setup: &ProviderSetup) -> ContextModel {
    match setup.kind {
        ProviderKind::Embedded => match folio_llm::catalog::by_id(&setup.model) {
            Some(m) => ContextModel::of(m),
            None => ContextModel { name: setup.model.clone(), max_ctx: 0, kv_bytes_per_token: 0, weights_mib: 0 },
        },
        _ => ContextModel { name: setup.model.clone(), max_ctx: server_ctx(setup).and_then(|s| s.max).unwrap_or(0), kv_bytes_per_token: 0, weights_mib: 0 },
    }
}

// ------------------------------------------------------------------ the conversation's summary

/// The summary of the oldest turns of a conversation, kept with it (`extra.summary` in the notebook; only in memory
/// for a temporary chat).
#[derive(Clone, Debug, PartialEq)]
pub struct ChatSummary {
    pub text: String,
    /// How many earlier turns (from the first) it covers.
    pub covers: usize,
    /// When it was made (ms since 1970).
    pub at: i64,
    /// Where the turns went to be summarised (a cloud provider: they left the computer).
    pub egress: Egress,
    /// Stored in the notebook already.
    pub saved: bool,
}

/// State of the meter and of compactions, in the hub.
#[derive(Default)]
pub struct CtxState {
    /// Tokens of the system prompt with tools and of the tool schemas, for a day (the date is in the prompt).
    /// (day, context, with the tools, without them)
    instructions: Option<(i64, usize, usize, usize)>,
    /// Tokens of the user's profile in the notebook (refreshed in the background).
    profile: usize,
    profile_for: Option<(std::path::PathBuf, usize)>,
    profile_task: Option<gpui::Task<()>>,
    /// Turn tokens, by turn id and text length (answers do not change once done).
    turn_cache: HashMap<u64, (usize, usize)>,
    /// A manual compaction («Compactar ahora») running.
    pub(crate) compacting: Option<(CancelToken, gpui::Task<()>)>,
    /// The summary line is open.
    pub(crate) summary_open: bool,
    pub(crate) summary_epoch: usize,
    machine_task: bool,
    server_task: bool,
}

/// What the meter shows for one surface.
#[derive(Clone, Debug, PartialEq)]
pub struct Meter {
    pub breakdown: Breakdown,
    pub plan: Plan,
    pub model: String,
    pub provider: ProviderKind,
    /// Sources are an estimate (before the question is asked, nothing was looked up yet).
    pub sources_estimated: bool,
    pub images: usize,
    pub pages: usize,
}

impl Meter {
    pub fn too_big(&self) -> bool {
        matches!(self.plan, Plan::TooBig { .. })
    }
}

/// Earlier turns that count as the conversation's history: answered ones, and stopped ones kept in the notebook
/// (a stored stopped answer loads as answered, so the counting is the same after reopening).
pub fn in_history(t: &UiTurn) -> bool {
    matches!(t.state, TurnState::Done { .. }) || (t.stored && matches!(t.state, TurnState::Cancelled))
}

pub fn turn_of(t: &UiTurn) -> Turn {
    Turn { question: t.question.clone(), answer: t.text.clone() }
}

/// The turn with its markers replaced by its sources' titles (for the summary).
pub fn titled_turn_of(t: &UiTurn) -> Turn {
    let cites: &[Citation] = match &t.state {
        TurnState::Done { citations, .. } => citations,
        _ => &[],
    };
    Turn { question: t.question.clone(), answer: budget::answer_with_titles(&t.text, cites) }
}

impl QuillHub {
    /// Ids of the turns the summary covers (dimmed on screen).
    pub(crate) fn covered_turns(&self) -> Vec<u64> {
        let Some(s) = &self.chat.summary else { return Vec::new() };
        self.chat.turns.iter().filter(|t| in_history(t)).take(s.covers).map(|t| t.id).collect()
    }

    /// The history before `turn`: every earlier turn in it, the titled copies (for a summary) and the summary.
    pub(crate) fn history_parts(&self, turn: Option<u64>) -> (Vec<Turn>, Vec<Turn>, Option<ChatSummary>) {
        let list: Vec<&UiTurn> = self.chat.turns.iter().take_while(|t| Some(t.id) != turn).filter(|t| in_history(t)).collect();
        (list.iter().map(|t| turn_of(t)).collect(), list.iter().map(|t| titled_turn_of(t)).collect(), self.chat.summary.clone())
    }

    // -- the meter ---------------------------------------------------------------------------------

    /// What the next question would take. Cheap: cached parts and character counts.
    pub(crate) fn meter(&mut self, surface: Surface, cx: &mut Context<Self>) -> Option<Meter> {
        let setup = ProviderSetup::for_task(&self.prefs, self.chat_task(surface))?;
        self.ctx_refresh(&setup, cx);
        let context = context_tokens(&setup);
        let kind = if setup.kind == ProviderKind::Fake { backend::fake_as().unwrap_or(ProviderKind::Fake) } else { setup.kind };
        let today = crate::clock::Clock::now().today();
        let (with_tools, without) = match self.ctx.instructions {
            Some((d, c, a, b)) if d == today && c == context => (a, b),
            _ => {
                let (a, b) = (instructions_tokens(true, context), instructions_tokens(false, context));
                self.ctx.instructions = Some((today, context, a, b));
                (a, b)
            }
        };
        let reserve = folio_quill::ask::AskOptions::for_context(context).max_tokens as usize;
        // as the question's thread decides (`tools_fit`): without the tools in a small context
        let instr = if with_tools + reserve + TOOLS_MIN_FREE <= context { with_tools } else { without };
        let instructions = instr + if self.chat.temporary { 0 } else { self.ctx.profile };
        let text = self.input(surface).read(cx).value().to_string();
        let question = budget::tokens(&text) + budget::tokens(&format!("<sources>\n</sources>\n\n{}: ", folio_quill::prompt::QUESTION_LABEL)) + budget::MESSAGE_OVERHEAD;
        let images = self.compose.images.len();
        let attachments = images * budget::image_tokens(kind);
        let open = self.context_page(surface).map(|p| p.page_id);
        let pages = self.chat.pages.iter().filter(|p| Some(&p.page_id) != open.as_ref()).count() + usize::from(open.is_some());
        // sources: what the last answer actually sent; before any, an estimate from the retrieval budget
        // (the last answered question's, even with nothing found: the next one usually looks alike; a stored turn from
        // before this version has 0 and no flag, so it does not count)
        let last_sent = self.chat.turns.iter().rev().find(|t| matches!(t.state, TurnState::Done { .. }) && (t.sent.sources_tokens > 0 || t.sent.passages == 0)).map(|t| t.sent.sources_tokens);
        let retrieval = budget::tokens_chars(folio_quill::retrieve::RetrieveOptions::for_context(context).budget_chars);
        let estimated = last_sent.is_none();
        let sources = last_sent.unwrap_or(if pages > 0 { retrieval * 3 / 4 } else { retrieval / 2 });
        // the conversation not covered by the summary
        let covers = self.chat.summary.as_ref().map(|s| s.covers).unwrap_or(0);
        let mut turns = Vec::new();
        for t in self.chat.turns.iter().filter(|t| in_history(t)).skip(covers) {
            let len = t.question.len() + t.text.len();
            let n = match self.ctx.turn_cache.get(&t.id) {
                Some((l, n)) if *l == len => *n,
                _ => {
                    let n = budget::turn_tokens(&turn_of(t));
                    self.ctx.turn_cache.insert(t.id, (len, n));
                    n
                }
            };
            turns.push(n);
        }
        let summary = self.chat.summary.as_ref().map(|s| budget::summary_tokens(&s.text)).unwrap_or(0);
        let need = Need { context, reserve, fixed: instructions + attachments + question, sources: vec![sources], summary, turns };
        let plan = need.plan();
        // the meter's sources part as the plan would keep them (estimate: one lump that shrinks with the room)
        let mut b = need.breakdown(&plan, instructions, attachments, question);
        if matches!(plan, Plan::Fits { sources: 0 } | Plan::Compact { sources: 0, .. }) {
            let room = context.saturating_sub(reserve + instructions + attachments + question + b.conversation);
            b.sources = sources.min(room);
        }
        Some(Meter { breakdown: b, plan, model: super::service::model_display(setup.kind, &setup.model), provider: setup.kind, sources_estimated: estimated, images, pages })
    }

    /// Keep the cached parts fresh: the profile (per notebook and conversation), the computer's memory, what a
    /// local server says about its model. All in the background.
    fn ctx_refresh(&mut self, setup: &ProviderSetup, cx: &mut Context<Self>) {
        if let Some(nb) = self.nb.clone() {
            let key = (nb.db.clone(), self.chat.epoch);
            if self.ctx.profile_for.as_ref() != Some(&key) && self.ctx.profile_task.is_none() {
                let db = nb.db.clone();
                let task = cx.background_spawn(async move {
                    crate::opener::open_reader(&db)
                        .and_then(|s| folio_quill::memory::select(&s, None, "", 0))
                        .map(|m| budget::tokens(&folio_quill::prompt::profile_block(&m.profile)) + budget::tokens(&folio_quill::prompt::reminder()))
                        .unwrap_or(0)
                });
                self.ctx.profile_task = Some(cx.spawn(async move |this, cx| {
                    let n = task.await;
                    this.update(cx, |this, cx| {
                        this.ctx.profile = n;
                        this.ctx.profile_for = Some(key);
                        this.ctx.profile_task = None;
                        cx.notify();
                    })
                    .ok();
                }));
            }
        }
        if !self.ctx.machine_task && !machine_asked() && has_levels(setup.kind) {
            self.ctx.machine_task = true;
            crate::threads::Builder::new().name("folio-quill-machine".into()).spawn(probe_machine).ok();
        }
        if asks_server(setup.kind) && !self.ctx.server_task && server_stale(setup) {
            self.ctx.server_task = true;
            let s = setup.clone();
            let task = crate::threads::job_for("folio-quill-io", move || async move { refresh_server_ctx(&s).await });
            cx.spawn(async move |this, cx| {
                task.await;
                this.update(cx, |this, cx| {
                    this.ctx.server_task = false;
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    /// The question in the composer cannot be sent: not even compacting makes it fit.
    pub(crate) fn ctx_too_big(&mut self, surface: Surface, cx: &mut Context<Self>) -> bool {
        self.meter(surface, cx).is_some_and(|m| m.too_big())
    }

    /// The ring of the composer's bar (mockup frame 1). Its hover card says what takes the context.
    pub(crate) fn render_ctx_meter(&mut self, surface: Surface, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.meter(surface, cx)?;
        let frac = m.breakdown.fraction().clamp(0., 1.);
        let (ok, warn, bad, track) = (t.accent, t.warning, t.danger, t.border_strong);
        let usage = super::settings_usage::conv_total(&self.chat.turns);
        let tip = CtxTip { meter: m.clone(), hub: cx.entity().downgrade(), local: has_levels(m.provider) || m.provider == ProviderKind::LmStudio || has_cloud_levels(m.provider), busy: self.busy() || self.ctx.compacting.is_some(), history: self.chat.turns.iter().any(in_history), usage };
        let ring = div().size(px(18.));
        let ring = tween(ring, SharedString::from(format!("quill-ctx-ring-{}", surface as usize)), t, frac, t.motion_slow, 0., move |d, v: f32| {
            let color = ring_color(v, ok, warn, bad);
            d.child(canvas(|_, _, _| {}, move |b, _, window, _| paint_ring(b, v, track, color, window)).size_full())
        });
        Some(
            folio_ui::tap(("quill-ctx-meter", surface as usize))
                .flex_none()
                .size(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .hover(|s| s.bg(t.surface_hover))
                .child(ring)
                .hoverable_tooltip(move |_, cx| {
                    let tip = tip.clone();
                    cx.new(|_| tip).into()
                })
                .into_any_element(),
        )
    }

    /// Above the box when the question does not fit (mockup frame 4).
    pub(crate) fn render_ctx_warning(&mut self, surface: Surface, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.meter(surface, cx).filter(|m| m.too_big())?;
        let row = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .px(t.space_1)
            .text_size(t.text_xs)
            .text_color(t.warning)
            .child(Icon::new(IconName::CircleAlert).size(t.icon_sm).color(t.warning))
            .child(div().flex_1().min_w_0().child(budget::too_big_message(&m.model, m.images, m.pages)));
        Some(fade_in(row, SharedString::from(format!("quill-ctx-warn-{}", surface as usize)), t).into_any_element())
    }

    // -- compaction --------------------------------------------------------------------------------

    /// A compaction made while answering (or by hand): keep it, dim the turns it covers, store it.
    pub(crate) fn summary_made(&mut self, text: String, covers: usize, egress: Egress, cx: &mut Context<Self>) {
        self.chat.summary = Some(ChatSummary { text, covers, at: now_ms(), egress, saved: false });
        self.ctx.summary_epoch += 1;
        self.save_summary(cx);
        crate::diag::info("quill: chat summarized", &[("turns", covers.into())]);
        cx.notify();
    }

    /// Store the summary with the conversation (not a temporary chat; later if the conversation is not stored yet).
    pub(crate) fn save_summary(&mut self, cx: &mut Context<Self>) {
        if self.chat.temporary {
            return;
        }
        let (Some(nb), Some(conv), Some(s)) = (self.nb.clone(), self.chat.conv_id.clone(), self.chat.summary.clone()) else { return };
        if s.saved {
            return;
        }
        let epoch = self.chat.epoch;
        let task = cx.background_spawn(async move { backend::save_summary(&nb.writer, &conv, &s) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| match res {
                Ok(()) => {
                    if this.chat.epoch == epoch {
                        if let Some(s) = &mut this.chat.summary {
                            s.saved = true;
                        }
                    }
                }
                Err(e) => {
                    crate::diag::error("quill: could not save the chat summary in the notebook", &[("error", crate::diag::err(&e))]);
                    cx.emit(super::service::QuillEvent::Toast { message: tr!("quillui-ctx-toast-summary-not-saved"), error: true });
                }
            })
            .ok();
        })
        .detach();
    }

    /// «Compactar ahora»: summarise every earlier turn but the last one (all of them if there is only one).
    pub(crate) fn compact_now(&mut self, cx: &mut Context<Self>) {
        if self.busy() || self.ctx.compacting.is_some() {
            return;
        }
        let (history, titled, summary) = self.history_parts(None);
        let covers = summary.as_ref().map(|s| s.covers).unwrap_or(0);
        let left = history.len().saturating_sub(covers);
        if left == 0 {
            cx.emit(super::service::QuillEvent::Toast { message: tr!("quillui-ctx-toast-nothing-to-summarize"), error: false });
            return;
        }
        let fold = if left > 1 { left - 1 } else { 1 };
        let surface = if self.full { super::service::Surface::Full } else { super::service::Surface::Panel };
        let Some(setup) = ProviderSetup::for_task(&self.prefs, self.chat_task(surface)) else { return };
        let kind = if setup.kind == ProviderKind::Fake { backend::fake_as().unwrap_or(setup.kind) } else { setup.kind };
        if super::service::needs_consent(kind) && !self.prefs.has_consent(kind) {
            cx.emit(super::service::QuillEvent::Toast { message: tr!("quillui-ctx-toast-consent-first", provider = kind.label()), error: false });
            return;
        }
        let to_fold: Vec<Turn> = titled[covers..covers + fold].to_vec();
        let prev = summary.map(|s| s.text);
        let cancel = CancelToken::new();
        let job_cancel = cancel.clone();
        let engine = self.engine.handle();
        let epoch = self.chat.epoch;
        let task = crate::threads::job_for("folio-quill-io", move || async move {
            let provider = backend::make_provider(&setup, &engine, &job_cancel, &mut |_| {})?;
            let ctx = context_tokens(&setup) as u32;
            let text = budget::summarize_later(provider.as_ref(), prev.as_deref(), &to_fold, Some(ctx), &job_cancel).await?;
            Ok::<_, LlmError>((text, provider.egress()))
        });
        let t = cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| {
                this.ctx.compacting = None;
                if this.chat.epoch != epoch {
                    return;
                }
                match res {
                    Ok((text, egress)) => this.summary_made(text, covers + fold, egress, cx),
                    Err(e) if e.kind == ErrorKind::Cancelled => {}
                    Err(e) => cx.emit(super::service::QuillEvent::Toast { message: tr!("quillui-ctx-toast-summary-failed", message = e.message.as_str()), error: true }),
                }
                cx.notify();
            })
            .ok();
        });
        self.ctx.compacting = Some((cancel, t));
        self.scroll_to_end();
        cx.notify();
    }

    /// Stop a manual compaction.
    pub(crate) fn cancel_compaction(&mut self, cx: &mut Context<Self>) -> bool {
        match self.ctx.compacting.take() {
            Some((c, _)) => {
                c.cancel();
                cx.notify();
                true
            }
            None => false,
        }
    }

    /// The line «Quill resumió N mensajes anteriores para seguir», which opens the summary (mockup frame 2).
    pub(crate) fn render_summary_divider(&mut self, surface: Surface, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = self.chat.summary.clone()?;
        let open = self.ctx.summary_open;
        let n = s.covers * 2;
        let sid = surface as usize;
        let line = |t: &folio_ui::Tokens| div().flex_1().h(px(1.)).bg(t.border_subtle);
        // the chevron turns as the box opens (SVG rotation on the same spring)
        let chev = Icon::new(IconName::ChevronRight).size(t.icon_xs).color(t.text_faint);
        let chev_icon = tween_bool(div().flex(), SharedString::from(format!("quill-sum-chev-{sid}")), t, open, t.motion_base, 0., move |d, p| {
            d.child(chev.rotate(0.25 * p.clamp(0., 1.)))
        });
        let pill = folio_ui::tap(("quill-sum-line", sid))
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .px(t.space_2_5)
            .py(px(3.))
            .rounded_full()
            .border_1()
            .border_color(t.border_subtle)
            .text_size(t.text_xs)
            .text_color(t.text_muted)
            .cursor_pointer()
            .hover(|st| st.border_color(t.border).text_color(t.text_secondary))
            .child(Icon::new(IconName::Layers).size(t.icon_xs).color(t.text_faint))
            .child(tr!("quillui-ctx-summarized", n = n))
            .child(chev_icon)
            .on_click(cx.listener(|this, _, _, cx| {
                this.ctx.summary_open = !this.ctx.summary_open;
                cx.notify();
            }));
        let row = div().flex().items_center().gap(t.space_2_5).child(line(t)).child(pill).child(line(t));
        let mut bullets = div().flex().flex_col().gap(t.space_1).pt(t.space_1);
        for l in s.text.lines() {
            let body = l.trim_start_matches("- ").to_string();
            bullets = bullets.child(div().flex().gap(t.space_2).child(div().flex_none().text_color(t.text_faint).child("•")).child(div().flex_1().min_w_0().child(body)));
        }
        let went = match &s.egress {
            Egress::Cloud { provider } => Some(tr!("quillui-ctx-summary-sent-cloud", provider = provider.label())),
            Egress::Network { host } => Some(tr!("quillui-ctx-summary-sent-network", host = host.as_str())),
            Egress::Local => None,
        };
        let card = div()
            .mt(t.space_2)
            .px(t.space_3)
            .py(t.space_2_5)
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border_subtle)
            .bg(t.surface_sunken)
            .text_size(t.text_xs)
            .line_height(relative(t.line_relaxed))
            .text_color(t.text_secondary)
            .child(div().child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(tr!("quillui-ctx-summary-title"))).child(div().text_color(t.text_muted).child(tr!("quillui-ctx-summary-desc"))))
            .child(bullets)
            .children(went.map(|w| div().pt(t.space_1).text_color(t.text_faint).child(w)));
        // the box opens and closes by growing its height (a spring; instant with «Reducir movimiento»)
        let boxed = div().overflow_hidden().child(card);
        let boxed = tween_bool(boxed, SharedString::from(format!("quill-sum-box-{sid}")), t, open, t.motion_slow, 0., |d, p| {
            // while it moves, a height that grows; open, its own height
            let d = d.opacity(p.clamp(0., 1.));
            if p >= 0.999 { d } else { d.max_h(px(420. * p.max(0.))) }
        });
        let col = div().flex().flex_col().child(row).child(boxed);
        Some(fade_in(col, replay_id(format!("quill-sum-{sid}"), self.ctx.summary_epoch), t).into_any_element())
    }

    /// «Resumiendo la conversación para que quepa…» while a manual compaction runs.
    pub(crate) fn render_compacting(&self, t: &folio_ui::Tokens) -> Option<AnyElement> {
        self.ctx.compacting.as_ref()?;
        Some(
            fade_in(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .text_size(t.text_sm)
                    .text_color(t.text_muted)
                    .child(Icon::new(IconName::LoaderCircle).size(t.icon_sm).color(t.accent_text).spin(true))
                    .child(compacting()),
                SharedString::from("quill-compacting"),
                t,
            )
            .into_any_element(),
        )
    }

    /// A turn the summary covers: still there, dimmed (it fades when it gets covered).
    pub(crate) fn dim_covered(&self, el: AnyElement, turn: u64, covered: bool, t: &folio_ui::Tokens) -> AnyElement {
        tween_bool(div().child(el), SharedString::from(format!("quill-dim-{turn}")), t, covered, t.motion_slow, 0., |d, p| d.opacity(1. - 0.55 * p.clamp(0., 1.))).into_any_element()
    }

    // -- Ajustes › Quill: the level of a local connection -----------------------------------------

    /// Choose the context of a connection; Folio's engine reloads with it when nothing is being answered.
    pub(crate) fn set_context_level(&mut self, connection: &str, tokens: u32, cx: &mut Context<Self>) {
        let id = connection.to_string();
        self.change_prefs(move |p| {
            p.context_levels.insert(id, tokens);
        }, cx);
        self.engine.apply_context(&self.prefs);
        crate::diag::info("quill: context level", &[("tokens", (tokens as u64).into())]);
        cx.notify();
    }

    /// The «Contexto» block of a connection's card (mockup frame 3): engine and Ollama get the four levels, LM Studio
    /// says what it loaded.
    pub(crate) fn render_context_card(&mut self, c: &super::prefs::Connection, model: &str, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if has_cloud_levels(c.kind) {
            return self.render_cloud_context_card(c, model, t, cx);
        }
        if !(has_levels(c.kind) || c.kind == ProviderKind::LmStudio) || model.trim().is_empty() {
            return None;
        }
        let setup = ProviderSetup { kind: c.kind, base_url: c.base_url(), model: model.to_string(), key: super::keys::KeyRef::of(c), context: chosen_level(&self.prefs, &c.id) };
        self.ctx_refresh(&setup, cx);
        let head = div()
            .flex()
            .flex_col()
            .gap(t.space_0_5)
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(tr!("quillui-ctx-card-title")))
            .child(div().text_size(t.text_xs).text_color(t.text_muted).child(tr!("quillui-ctx-card-desc-local")));
        let mut card = div().id(SharedString::from(format!("quill-ctx-card-{}", c.id))).flex().flex_col().gap(t.space_3).mt(t.space_1).p(t.space_3).rounded(t.radius_md).border_1().border_color(t.border_subtle).bg(t.surface_sunken).child(head);
        let shown = super::service::model_display(c.kind, model);
        if c.kind == ProviderKind::LmStudio {
            let line = match server_ctx(&setup) {
                Some(ServerCtx { loaded: Some(n), max }) => {
                    let max = max.map(|m| format!(" {}", tr!("quillui-ctx-lms-max", max = hardware::tokens_label(m).as_str()))).unwrap_or_default();
                    tr!("quillui-ctx-lms-loaded", model = shown.as_str(), ctx = hardware::tokens_label(n).as_str(), max = max.as_str())
                }
                Some(_) => tr!("quillui-ctx-lms-unknown", model = shown.as_str(), ctx = hardware::tokens_label(SERVER_DEFAULT as u32).as_str()),
                None => tr!("quillui-ctx-lms-asking"),
            };
            card = card.child(div().text_size(t.text_sm).text_color(t.text_secondary).child(line));
            return Some(card.into_any_element());
        }
        let cm = context_model(&setup);
        let mach = machine();
        let fits: Vec<LevelFit> = hardware::context_levels(&cm, mach.as_ref());
        let rec = hardware::recommended_level(&cm, mach.as_ref());
        let current = context_tokens(&setup) as u32;
        let cur_i = hardware::CONTEXT_LEVELS.iter().position(|x| *x == current).unwrap_or(2);
        // the track and its fill (a spring to the chosen stop)
        let frac = cur_i as f32 / 3.;
        let fill = tween(div().absolute().left_0().top_0().bottom_0().rounded(px(2.)).bg(t.accent), SharedString::from(format!("quill-ctx-fill-{}", c.id)), t, frac, t.motion_base, 0., |d, v: f32| d.w(relative(v.clamp(0., 1.))));
        let track = div().absolute().top(px(7.)).left(relative(0.125)).right(relative(0.125)).h(px(4.)).rounded(px(2.)).bg(t.border_strong).child(fill);
        let mut stops = div().flex().w_full();
        for (i, (lv, fit)) in levels().iter().zip(fits.iter()).enumerate() {
            let on = i == cur_i;
            let past = i < cur_i;
            let blocked = fit.blocked.clone();
            let tokens = fit.tokens;
            let dot = div().size(px(16.)).rounded_full().border_2().border_color(if on || past { t.accent } else { t.border_strong }).bg(if on { t.accent } else { t.surface_sunken });
            let dot = tween_bool(dot, SharedString::from(format!("quill-ctx-dot-{}-{i}", c.id)), t, on, t.motion_base, 0.3, |d, p| {
                let s = 16. + 3. * p;
                d.size(px(s))
            });
            let mut col = folio_ui::tap(SharedString::from(format!("quill-ctx-stop-{}-{i}", c.id)))
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .gap(t.space_1_5)
                .text_size(t.text_sm)
                .text_color(if on { t.text_strong } else { t.text_secondary })
                .child(div().h(px(19.)).flex().items_center().child(dot))
                .child(lv.name)
                .children((rec == Some(tokens)).then(|| div().px(t.space_1_5).rounded_full().border_1().border_color(t.accent_soft).text_size(t.text_2xs).text_color(t.accent_text).child(tr!("quillui-ctx-recommended"))));
            if let Some(why) = blocked {
                col = col.opacity(0.4).cursor_not_allowed().tooltip(Tooltip::text(why));
            } else if !on {
                let id = c.id.clone();
                col = col.cursor_pointer().hover(|s| s.text_color(t.text_strong)).on_click(cx.listener(move |this, _, _, cx| this.set_context_level(&id, tokens, cx)));
            }
            stops = stops.child(col);
        }
        let slider = div().relative().w_full().pt(px(2.)).child(track).child(stops);
        let lvs = levels();
        let lv = &lvs[cur_i];
        let fit = &fits[cur_i];
        let gb = |mib: u64| {
            let g = mib as f64 / 1024.;
            if g < 10. { format!("{} GB", folio_i18n::decimal(g, 1)) } else { format!("{g:.0} GB") }
        };
        let mem = {
            let mut s = tr!("quillui-ctx-mem-extra", gb = gb(fit.extra_mib).as_str());
            if let Some(m) = &mach {
                let vram = hardware::usable_vram_mib(m);
                s.push_str(&format!(" · {}", tr!("quillui-ctx-mem-machine", ram = gb(m.ram_mib).as_str())));
                if vram > 0 {
                    s.push_str(&format!(", {}", tr!("quillui-ctx-mem-gpu", vram = gb(vram).as_str())));
                }
            }
            if cm.kv_bytes_per_token == 0 {
                s.push_str(&format!(" {}", tr!("quillui-ctx-mem-estimated")));
            }
            s
        };
        let detail = if cm.max_ctx > 0 { tr!("quillui-ctx-detail-max", tokens = hardware::tokens_label(current).as_str(), model = cm.name.as_str(), max = hardware::tokens_label(cm.max_ctx).as_str()) } else { tr!("quillui-ctx-detail-tokens", tokens = hardware::tokens_label(current).as_str()) };
        let info_row = |k: &'static str, v: String, faint: bool| {
            div().flex().gap(t.space_3).child(div().w(px(76.)).flex_none().text_color(t.text_faint).child(k)).child(div().flex_1().min_w_0().text_color(if faint { t.text_faint } else { t.text_secondary }).child(v))
        };
        let info = div()
            .flex()
            .flex_col()
            .gap(t.space_1)
            .pt(t.space_2_5)
            .border_t_1()
            .border_color(t.border_subtle)
            .text_size(t.text_xs)
            .child(info_row(tr_static!("quillui-ctx-row-fits"), lv.fits.into(), false))
            .child(info_row(tr_static!("quillui-ctx-row-speed"), lv.speed.into(), false))
            .child(info_row(tr_static!("quillui-ctx-row-memory"), mem, false))
            .child(info_row(tr_static!("quillui-ctx-row-detail"), detail, true));
        let info = fade_in(info, replay_id(format!("quill-ctx-info-{}", c.id), cur_i), t);
        card = card.child(slider).child(info);
        let reserve = folio_quill::ask::AskOptions::for_context(current as usize).max_tokens as usize;
        if instructions_tokens(true, current as usize) + reserve + TOOLS_MIN_FREE > current as usize {
            card = card.child(div().text_size(t.text_xs).text_color(t.warning).child(tr!("quillui-ctx-no-tools")));
        } else if (current as usize) < folio_quill::tools::FULL_TOOLS_MIN_CONTEXT {
            card = card.child(div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("quillui-ctx-few-tools")));
        }
        if c.kind == ProviderKind::Ollama {
            card = card.child(div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("quillui-ctx-ollama-note")));
        }
        Some(card.into_any_element())
    }
}

/// What each cloud level means (mockup `consumo.html`, last frame).
pub fn cloud_level_text() -> [LevelText; 4] {
    [
        LevelText { name: tr_static!("quillui-ctx-cl-saver"), fits: tr_static!("quillui-ctx-cl-saver-fits"), speed: "" },
        LevelText { name: tr_static!("quillui-ctx-cl-normal"), fits: tr_static!("quillui-ctx-cl-normal-fits"), speed: "" },
        LevelText { name: tr_static!("quillui-ctx-cl-wide"), fits: tr_static!("quillui-ctx-cl-wide-fits"), speed: "" },
        LevelText { name: tr_static!("quillui-ctx-cl-max"), fits: tr_static!("quillui-ctx-cl-max-fits"), speed: "" },
    ]
}

/// A token count as people read it: 32K, 200K, 1M.
pub fn cloud_tokens_label(t: u32) -> String {
    if t >= 1_000_000 {
        let m = format!("{:.1}", t as f64 / 1_000_000.);
        format!("{}M", folio_i18n::pick(m.trim_end_matches(".0").replace('.', ","), m.trim_end_matches(".0").to_string()))
    } else if t >= 1024 && t % 1024 == 0 {
        format!("{}K", t / 1024)
    } else if t >= 1000 {
        format!("{}K", (t as f64 / 1000.).round() as u32)
    } else {
        t.to_string()
    }
}

impl QuillHub {
    /// The «Contexto» block of a cloud connection's card: Ahorro / Normal / Amplio / Máximo, limited by what the model
    /// takes when the provider says it (owner, 2026-12-15: before, every cloud model ran with a fixed 32K).
    fn render_cloud_context_card(&mut self, c: &super::prefs::Connection, model: &str, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let model = if model.trim().is_empty() {
            if c.kind != ProviderKind::Copilot {
                return None;
            }
            folio_llm::acp::DEFAULT_MODEL
        } else {
            model
        };
        let setup = ProviderSetup { kind: c.kind, base_url: c.base_url(), model: model.to_string(), key: super::keys::KeyRef::of(c), context: chosen_level(&self.prefs, &c.id) };
        self.ctx_refresh(&setup, cx);
        let max = cloud_max(&setup);
        let levels = cloud_levels(max.unwrap_or(CLOUD_UNKNOWN_MAX));
        let cur_i = cloud_level_index(setup.context);
        let current = context_tokens(&setup) as u32;
        let shown = super::service::model_display(c.kind, model);
        let head = div()
            .flex()
            .flex_col()
            .gap(t.space_0_5)
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(tr!("quillui-ctx-card-title")))
            .child(div().text_size(t.text_xs).text_color(t.text_muted).child(tr!("quillui-ctx-card-desc-cloud")));
        let mut card = div().id(SharedString::from(format!("quill-ctx-card-{}", c.id))).flex().flex_col().gap(t.space_3).mt(t.space_1).p(t.space_3).rounded(t.radius_md).border_1().border_color(t.border_subtle).bg(t.surface_sunken).child(head);
        let frac = cur_i as f32 / 3.;
        let fill = tween(div().absolute().left_0().top_0().bottom_0().rounded(px(2.)).bg(t.accent), SharedString::from(format!("quill-ctx-fill-{}", c.id)), t, frac, t.motion_base, 0., |d, v: f32| d.w(relative(v.clamp(0., 1.))));
        let track = div().absolute().top(px(7.)).left(relative(0.125)).right(relative(0.125)).h(px(4.)).rounded(px(2.)).bg(t.border_strong).child(fill);
        let mut stops = div().flex().w_full();
        for (i, (lv, tokens)) in cloud_level_text().iter().zip(levels).enumerate() {
            let on = i == cur_i;
            let past = i < cur_i;
            // a small model: a level that comes out the same as the next one gives nothing more
            let blocked = (!on && i < 3 && tokens == levels[i + 1]).then(|| tr!("quillui-ctx-same-level", model = shown.as_str()));
            let id_value = CLOUD_LEVEL_IDS[i];
            let dot = div().size(px(16.)).rounded_full().border_2().border_color(if on || past { t.accent } else { t.border_strong }).bg(if on { t.accent } else { t.surface_sunken });
            let dot = tween_bool(dot, SharedString::from(format!("quill-ctx-dot-{}-{i}", c.id)), t, on, t.motion_base, 0.3, |d, p| {
                let s = 16. + 3. * p;
                d.size(px(s))
            });
            let label = format!("{} · {}", lv.name, cloud_tokens_label(tokens));
            let mut col = folio_ui::tap(SharedString::from(format!("quill-ctx-stop-{}-{i}", c.id)))
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .gap(t.space_1_5)
                .text_size(t.text_sm)
                .text_color(if on { t.text_strong } else { t.text_secondary })
                .child(div().h(px(19.)).flex().items_center().child(dot))
                .child(label)
                .children((CLOUD_LEVEL_IDS[i] == CLOUD_DEFAULT_LEVEL).then(|| div().px(t.space_1_5).rounded_full().border_1().border_color(t.accent_soft).text_size(t.text_2xs).text_color(t.accent_text).child(tr!("quillui-ctx-recommended"))));
            if let Some(why) = blocked {
                col = col.opacity(0.4).cursor_not_allowed().tooltip(Tooltip::text(why));
            } else if !on {
                let id = c.id.clone();
                col = col.cursor_pointer().hover(|s| s.text_color(t.text_strong)).on_click(cx.listener(move |this, _, _, cx| this.set_context_level(&id, id_value, cx)));
            }
            stops = stops.child(col);
        }
        let slider = div().relative().w_full().pt(px(2.)).child(track).child(stops);
        let cost = tr!("quillui-ctx-cost", tokens = cloud_tokens_label(current).as_str());
        let unknown = cloud_tokens_label(CLOUD_UNKNOWN_MAX);
        let detail = match (max, c.kind) {
            (Some(m), ProviderKind::Copilot) => tr!("quillui-ctx-cloud-copilot-said", max = cloud_tokens_label(m).as_str()),
            (Some(m), k) => tr!("quillui-ctx-cloud-max", model = shown.as_str(), max = cloud_tokens_label(m).as_str(), provider = k.label()),
            (None, ProviderKind::Copilot) if server_ctx(&setup).is_none() => tr!("quillui-ctx-cloud-copilot-asking"),
            (None, ProviderKind::Copilot) => tr!("quillui-ctx-cloud-copilot-unknown", unknown = unknown.as_str()),
            (None, k) if asks_server(k) && server_ctx(&setup).is_none() => tr!("quillui-ctx-cloud-asking", provider = k.label()),
            (None, k) => tr!("quillui-ctx-cloud-unknown", provider = k.label(), unknown = unknown.as_str()),
        };
        let info_row = |k: &'static str, v: String, faint: bool| {
            div().flex().gap(t.space_3).child(div().w(px(76.)).flex_none().text_color(t.text_faint).child(k)).child(div().flex_1().min_w_0().text_color(if faint { t.text_faint } else { t.text_secondary }).child(v))
        };
        let info = div()
            .flex()
            .flex_col()
            .gap(t.space_1)
            .pt(t.space_2_5)
            .border_t_1()
            .border_color(t.border_subtle)
            .text_size(t.text_xs)
            .child(info_row(tr_static!("quillui-ctx-row-fits"), cloud_level_text()[cur_i].fits.into(), false))
            .child(info_row(tr_static!("quillui-ctx-row-cost"), cost, false))
            .child(info_row(tr_static!("quillui-ctx-row-detail"), detail, true));
        let info = fade_in(info, replay_id(format!("quill-ctx-info-{}", c.id), cur_i), t);
        let note = div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("quillui-ctx-cloud-note"));
        card = card.child(slider).child(info).child(note);
        Some(card.into_any_element())
    }
}

/// What a question takes, part by part, for the plan (`folio_quill::budget`): the system prompt with its tools and the
/// profile, the question with its images, each source, the summary and each earlier turn.
#[allow(clippy::too_many_arguments)]
pub fn need_for(context: usize, question: &str, sources: &[folio_quill::Source], images: usize, kind: ProviderKind, profile: &[folio_quill::memory::ProfileFact], summary: Option<&str>, history: &[Turn], tools: bool) -> Need {
    let mut fixed = instructions_tokens(tools, context);
    if !profile.is_empty() {
        fixed += budget::tokens(&folio_quill::prompt::profile_block(profile)) + budget::tokens(&folio_quill::prompt::reminder());
    }
    fixed += budget::tokens(question) + budget::tokens(&format!("<sources>\n</sources>\n\n{}: ", folio_quill::prompt::QUESTION_LABEL)) + budget::MESSAGE_OVERHEAD;
    let kind = if kind == ProviderKind::Fake { backend::fake_as().unwrap_or(kind) } else { kind };
    fixed += images * budget::image_tokens(kind);
    Need {
        context,
        reserve: folio_quill::ask::AskOptions::for_context(context).max_tokens as usize,
        fixed,
        sources: sources.iter().map(|s| budget::tokens(&folio_quill::prompt::source_element(s, true))).collect(),
        summary: summary.map(budget::summary_tokens).unwrap_or(0),
        turns: history.iter().map(budget::turn_tokens).collect(),
    }
}

/// The system prompt (with the descriptions of the tools a turn offers at this context, or without tools) in tokens.
/// The tools are those of `folio_quill::tools::specs_for_context`: a small context gets the compact set.
pub fn instructions_tokens(tools: bool, context: usize) -> usize {
    let today = crate::clock::Clock::now().today();
    if tools {
        budget::tokens(&folio_quill::prompt::system_prompt_tools(today)) + budget::tools_tokens(&folio_quill::tools::specs_for_context(context)) + budget::MESSAGE_OVERHEAD
    } else {
        budget::tokens(&folio_quill::prompt::system_prompt(today)) + budget::MESSAGE_OVERHEAD
    }
}

/// What must stay for sources and the conversation for the tools to be worth their room.
pub const TOOLS_MIN_FREE: usize = 1500;

/// Whether the tools fit: with them, at least [`TOOLS_MIN_FREE`] tokens stay for sources and conversation. In a
/// small context (Bajo, 4K) Quill answers without them (it cannot change anything then; the level says so).
pub fn tools_fit(need: &Need) -> bool {
    need.fixed + need.reserve + TOOLS_MIN_FREE <= need.context
}

/// A provider's «context too long» said like the meter says it (the provider's own words are technical).
pub fn too_long_message(message: &str, _question: &str) -> String {
    if message.starts_with("No cabe en ") || message.starts_with("It does not fit in ") {
        message.to_string()
    } else {
        tr!("quillui-ctx-too-long")
    }
}

/// What Quill says while it summarises.
pub const COMPACTING: &str = "Resumiendo la conversación para que quepa…";

/// The same, in the interface language (use this one for anything the user reads).
pub fn compacting() -> String {
    tr!("quillui-ctx-compacting")
}

fn now_ms() -> i64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Green up to 70 %, amber up to 90 %, red after; blended over a few points so the colour glides with the ring.
pub fn ring_color(v: f32, ok: Hsla, warn: Hsla, bad: Hsla) -> Hsla {
    let blend = folio_ui::motion::blend;
    if v < 0.67 {
        ok
    } else if v < 0.70 {
        blend(ok, warn, (v - 0.67) / 0.03)
    } else if v < 0.87 {
        warn
    } else if v < 0.90 {
        blend(warn, bad, (v - 0.87) / 0.03)
    } else {
        bad
    }
}

/// The meter's colour state, for tests: 0 green, 1 amber, 2 red.
#[cfg(test)]
pub fn ring_state(v: f32) -> u8 {
    if v < 0.70 {
        0
    } else if v < 0.90 {
        1
    } else {
        2
    }
}

/// A ring of `bounds` (18 px): the track, then the arc of `v` from the top, clockwise, with round caps.
fn paint_ring(b: gpui::Bounds<gpui::Pixels>, v: f32, track: Hsla, color: Hsla, window: &mut Window) {
    let w = 2.6f32;
    let size = f32::from(b.size.width).min(f32::from(b.size.height));
    let r = size / 2. - w / 2. - 0.5;
    let (cx_, cy_) = (f32::from(b.origin.x) + f32::from(b.size.width) / 2., f32::from(b.origin.y) + f32::from(b.size.height) / 2.);
    let arc = |from: f32, to: f32| -> Vec<gpui::Point<gpui::Pixels>> {
        let steps = ((to - from).abs() * 64.).ceil().max(2.) as usize;
        (0..=steps)
            .map(|i| {
                let a = (from + (to - from) * i as f32 / steps as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                point(px(cx_ + r * a.cos()), px(cy_ + r * a.sin()))
            })
            .collect()
    };
    let stroke = |pts: &[gpui::Point<gpui::Pixels>], c: Hsla, window: &mut Window| {
        if pts.len() < 2 {
            return;
        }
        let mut pb = PathBuilder::stroke(px(w)).with_style(gpui::PathStyle::Stroke(gpui::StrokeOptions { line_width: w, line_cap: gpui::LineCap::Round, line_join: gpui::LineJoin::Round, miter_limit: 4. }));
        pb.add_polygon(pts, false);
        if let Ok(p) = pb.build() {
            window.paint_path(p, c);
        }
    };
    stroke(&arc(0., 1.), track, window);
    if v > 0.005 {
        stroke(&arc(0., v.min(1.)), color, window);
    }
}

// ------------------------------------------------------------------ the meter's card

/// The card on hover of the ring.
#[derive(Clone)]
pub(crate) struct CtxTip {
    meter: Meter,
    hub: WeakEntity<QuillHub>,
    /// The connection has a context setting (link to Ajustes).
    local: bool,
    busy: bool,
    history: bool,
    /// What this conversation sent and received (`settings_usage.rs`; mockup `consumo.html`, frame 2).
    usage: super::usage::Tally,
}

/// «12.400».
pub fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(folio_i18n::pick('.', ','));
        }
        out.push(c);
    }
    out
}

/// The sentence at the foot of the card.
pub fn status_line(m: &Meter) -> String {
    match m.plan {
        Plan::TooBig { .. } => tr!("quillui-ctx-status-toobig"),
        Plan::Compact { .. } => tr!("quillui-ctx-status-compact"),
        Plan::Fits { .. } if m.breakdown.fraction() >= 0.7 => tr!("quillui-ctx-status-soon"),
        Plan::Fits { .. } => tr!("quillui-ctx-status-fits"),
    }
}

impl Render for CtxTip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if folio_ui::overlays::modal_shown(window, cx) {
            return div().into_any_element();
        }
        let t = tokens(cx).clone();
        let b = self.meter.breakdown;
        let parts: [(&str, usize, Hsla); 4] = [
            (tr_static!("quillui-ctx-brk-instructions"), b.instructions + b.question, gpui::hsla(220. / 360., 0.25, 0.60, 1.)),
            (if self.meter.sources_estimated { tr_static!("quillui-ctx-brk-sources-est") } else { tr_static!("quillui-ctx-brk-sources") }, b.sources, t.accent),
            (tr_static!("quillui-ctx-brk-conversation"), b.conversation, gpui::hsla(38. / 360., 0.45, 0.60, 1.)),
            (tr_static!("quillui-ctx-brk-attachments"), b.attachments, gpui::hsla(292. / 360., 0.30, 0.65, 1.)),
        ];
        let total = b.context.max(1) as f32;
        let mut stack = div().flex().w_full().h(px(8.)).rounded(px(4.)).overflow_hidden().bg(t.border_subtle);
        for (i, (_, n, c)) in parts.iter().enumerate() {
            let frac = (*n as f32 / total).clamp(0., 1.);
            stack = stack.child(tween(div().h_full().bg(*c), SharedString::from(format!("quill-ctx-stack-{i}")), &t, frac, t.motion_base, 0., |d, v: f32| d.w(relative(v.max(0.)))));
        }
        let mut legend = div().flex().flex_col().gap(px(3.));
        for (label, n, c) in parts.iter() {
            legend = legend.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(div().size(px(8.)).rounded(px(2.)).bg(*c))
                    .child(div().flex_1().text_color(t.text_secondary).child(*label))
                    .child(div().text_color(t.text_faint).child(thousands(*n))),
            );
        }
        legend = legend.child(
            div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .child(div().size(px(8.)))
                .child(div().flex_1().text_color(t.text_faint).child(tr!("quillui-ctx-brk-free")))
                .child(div().text_color(t.text_faint).child(thousands(b.free()))),
        );
        let who = format!("{} · {}", self.meter.model, self.meter.provider.label());
        let hub = self.hub.clone();
        let compact = Button::new("quill-ctx-compact", tr_static!("quillui-ctx-compact-now")).sm().disabled(self.busy || !self.history).on_click(move |_, _, cx| {
            if let Some(h) = hub.upgrade() {
                h.update(cx, |h, cx| h.compact_now(cx));
            }
        });
        let hub2 = self.hub.clone();
        let settings = self.local.then(|| {
            Button::new("quill-ctx-settings", tr_static!("quillui-ctx-adjust")).sm().ghost().on_click(move |_, _, cx| {
                if let Some(h) = hub2.upgrade() {
                    h.update(cx, |_, cx| cx.emit(super::service::QuillEvent::OpenSettingsPage(super::SettingsPage::Model)));
                }
            })
        });
        // «Esta conversación: N tokens enviados · M recibidos» (only once something was counted)
        let kind = super::settings_usage::shown_kind(self.meter.provider);
        let usage = super::settings_usage::meter_line(&self.usage, kind).map(|line| {
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .mt(t.space_1)
                .pt(t.space_2)
                .border_t_1()
                .border_color(t.border_subtle)
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(t.space_2)
                        .text_color(t.text_secondary)
                        .child(div().pt(px(2.)).child(Icon::new(if kind.is_cloud() { IconName::Cloud } else { IconName::ShieldCheck }).size(t.icon_xs).color(t.text_faint)))
                        .child(div().flex_1().min_w_0().child(line)),
                )
                .child(div().text_color(t.text_faint).child(super::settings_usage::bill_note(kind)))
        });
        let foot = div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .mt(t.space_1)
            .pt(t.space_2)
            .border_t_1()
            .border_color(t.border_subtle)
            .child(div().text_color(if self.meter.too_big() { t.warning } else { t.text_muted }).child(status_line(&self.meter)))
            .child(div().flex().justify_end().gap(t.space_2).children(settings).child(compact));
        div()
            .flex()
            .flex_col()
            .gap(t.space_1_5)
            .w(px(330.))
            .px(t.space_3_5)
            .py(t.space_3)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_raised)
            .shadow(t.shadow_raised())
            .font_family(t.sans.clone())
            .text_size(t.text_xs)
            .line_height(relative(t.line_normal))
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .child(div().font_weight(FontWeight::SEMIBOLD).text_size(t.text_sm).text_color(t.text_strong).child(tr!("quillui-ctx-tip-title", used = thousands(b.used()).as_str(), total = thousands(b.context).as_str())))
            .child(div().text_color(t.text_faint).child(who))
            .child(div().pt(t.space_1).child(stack))
            .child(legend)
            .children(usage)
            .child(foot)
            .into_any_element()
    }
}

/// Keep `Entity` in scope for the tooltip builder's type.
#[allow(dead_code)]
fn _types(_: Entity<CtxTip>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_colours_change_at_70_and_90() {
        assert_eq!((ring_state(0.1), ring_state(0.69), ring_state(0.7), ring_state(0.89), ring_state(0.9), ring_state(1.2)), (0, 0, 1, 1, 2, 2));
        let (g, a, r) = (gpui::hsla(0.3, 0.5, 0.5, 1.), gpui::hsla(0.1, 0.5, 0.5, 1.), gpui::hsla(0.0, 0.5, 0.5, 1.));
        assert_eq!(ring_color(0.5, g, a, r), g);
        assert_eq!(ring_color(0.8, g, a, r), a);
        assert_eq!(ring_color(0.95, g, a, r), r);
    }

    #[test]
    fn numbers_have_spanish_thousands() {
        assert_eq!(thousands(12_400), "12.400");
        assert_eq!(thousands(32_768), "32.768");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_000_000), "1.000.000");
    }

    fn setup(kind: ProviderKind, model: &str, context: Option<u32>) -> ProviderSetup {
        ProviderSetup { kind, base_url: String::new(), model: model.into(), key: super::super::keys::KeyRef { id: String::new(), kind, legacy: false }, context }
    }

    #[test]
    fn the_context_follows_the_level_and_the_model() {
        let gemma = folio_llm::catalog::DEFAULT_CHAT;
        assert_eq!(context_tokens(&setup(ProviderKind::Embedded, gemma, None)), 16_384, "the catalogue's default");
        assert_eq!(context_tokens(&setup(ProviderKind::Embedded, gemma, Some(32_768))), 32_768);
        assert_eq!(context_tokens(&setup(ProviderKind::Ollama, "llama3", None)), 8192);
        assert_eq!(context_tokens(&setup(ProviderKind::Ollama, "llama3", Some(4096))), 4096);
        assert_eq!(context_tokens(&setup(ProviderKind::LmStudio, "x", None)), 8192, "nothing said yet");
        assert_eq!(context_tokens(&setup(ProviderKind::Anthropic, "claude", Some(4096))), CLOUD_CONTEXT);
        // a server that says its model takes only 2K... the level is limited to it
        let s = setup(ProviderKind::Ollama, "tiny", Some(8192));
        SERVER.lock().unwrap().get_or_insert_with(HashMap::new).insert(server_key(&s), (Instant::now(), ServerCtx { loaded: None, max: Some(2048) }));
        assert_eq!(context_tokens(&s), 2048);
        let l = setup(ProviderKind::LmStudio, "loaded", None);
        SERVER.lock().unwrap().get_or_insert_with(HashMap::new).insert(server_key(&l), (Instant::now(), ServerCtx { loaded: Some(12_000), max: Some(32_768) }));
        assert_eq!(context_tokens(&l), 12_000);
    }

    #[test]
    fn cloud_models_use_their_level_within_what_they_take() {
        assert_eq!(cloud_levels(1_000_000), [125_000, 250_000, 500_000, 1_000_000]);
        assert_eq!(cloud_levels(200_000), [25_000, 50_000, 100_000, 200_000]);
        assert_eq!(cloud_levels(131_072), [16_384, 32_768, 65_536, 131_072]);
        assert_eq!(cloud_levels(32_000), [16_384, 16_384, 16_384, 32_000], "a small model: the floor repeats");
        assert_eq!(cloud_levels(1_048_576), [131_072, 262_144, 524_288, 1_048_576]);
        // nothing chosen: Normal, 32K for a model nobody describes (as before)
        assert_eq!(context_tokens(&setup(ProviderKind::OpenAi, "gpt-x", None)), CLOUD_CONTEXT);
        assert_eq!(context_tokens(&setup(ProviderKind::OpenAi, "gpt-x", Some(3))), 65_536);
        assert_eq!(context_tokens(&setup(ProviderKind::OpenAi, "gpt-x", Some(4))), CLOUD_UNKNOWN_MAX as usize);
        // a local level stored by mistake on a cloud connection: the default
        assert_eq!(context_tokens(&setup(ProviderKind::OpenAi, "gpt-x", Some(8192))), CLOUD_CONTEXT);
        // the provider said 1M / 200K
        let big = setup(ProviderKind::Anthropic, "claude-big", Some(4));
        SERVER.lock().unwrap().get_or_insert_with(HashMap::new).insert(server_key(&big), (Instant::now(), ServerCtx { loaded: None, max: Some(1_000_000) }));
        assert_eq!(context_tokens(&big), 1_000_000);
        let small = setup(ProviderKind::Mistral, "small", Some(2));
        SERVER.lock().unwrap().get_or_insert_with(HashMap::new).insert(server_key(&small), (Instant::now(), ServerCtx { loaded: None, max: Some(200_000) }));
        assert_eq!(context_tokens(&small), 50_000);
        // Copilot: what its `usage_update` said
        let cop = setup(ProviderKind::Copilot, "test-model-ctx", Some(4));
        assert_eq!(context_tokens(&cop), CLOUD_UNKNOWN_MAX as usize, "before any answer");
        folio_llm::acp::record_usage("test-model-ctx", &serde_json::json!({"sessionUpdate":"usage_update","used":1200,"size":264_000,"cost":{"amount":1.0,"currency":"credits"}}));
        assert_eq!(context_tokens(&cop), 264_000);
        assert_eq!(context_tokens(&setup(ProviderKind::Copilot, "test-model-ctx", None)), 66_000);
        // the provider refuses a length it said it took: three quarters from then on, down to a floor
        let shrink = setup(ProviderKind::Gemini, "shrinks", Some(4));
        SERVER.lock().unwrap().get_or_insert_with(HashMap::new).insert(server_key(&shrink), (Instant::now(), ServerCtx { loaded: None, max: Some(1_000_000) }));
        assert_eq!(context_tokens(&shrink), 1_000_000);
        assert!(learn_too_long(&shrink, 1_000_000, None));
        assert_eq!(context_tokens(&shrink), 750_000);
        assert!(server_stale(&shrink), "the figure is asked again");
        assert!(!learn_too_long(&shrink, 1_000_000, None), "not higher than what was learnt");
        assert!(learn_too_long(&shrink, 750_000, None));
        assert_eq!(context_tokens(&shrink), 562_500);
        assert!(!learn_too_long(&shrink, 5000, None), "never under the floor");
        // the error says the figure: 9/10 of it
        assert!(learn_too_long(&shrink, 562_500, Some(400_000)));
        assert_eq!(context_tokens(&shrink), 360_000);
        assert_eq!(cloud_tokens_label(200_000), "200K");
        assert_eq!(cloud_tokens_label(131_072), "128K");
        assert_eq!(cloud_tokens_label(1_048_576), "1M");
    }

    #[test]
    fn levels_are_kept_per_connection() {
        let mut p = super::super::prefs::QuillPrefs::default();
        p.context_levels.insert("engine".into(), 32_768);
        p.context_levels.insert("ollama-1".into(), 5000); // not a level: ignored
        let back = super::super::prefs::QuillPrefs::from_json(&p.to_json());
        assert_eq!(chosen_level(&back, "engine"), Some(32_768));
        assert_eq!(chosen_level(&back, "ollama-1"), None);
        assert_eq!(chosen_level(&back, "other"), None);
    }

    /// The summary is kept in the conversation's `extra` and read back as it was (a reopened conversation shows it).
    #[test]
    fn the_summary_is_stored_with_the_conversation() {
        let d = tempfile::TempDir::new().unwrap();
        let info = crate::opener::create_notebook(d.path(), "Resumen", "leaf", None, false).unwrap().info;
        let writer = crate::writer::WriterHandle::spawn(&info.db, crate::writer::WriterOptions::default()).unwrap();
        let id = backend::create_conversation(&writer, "Charla", None, &[]).unwrap();
        assert_eq!(backend::conversation_summary(&info.db, &id).unwrap(), None);
        let s = ChatSummary { text: "- Decidimos el jueves.\n- Prefieres respuestas cortas.".into(), covers: 3, at: 42, egress: Egress::Cloud { provider: ProviderKind::Mistral }, saved: false };
        backend::save_summary(&writer, &id, &s).unwrap();
        let back = backend::conversation_summary(&info.db, &id).unwrap().unwrap();
        assert_eq!(back, ChatSummary { saved: true, ..s.clone() });
        // a new compaction on top replaces it; the conversation's pages stay
        let s2 = ChatSummary { text: "- Todo lo anterior.".into(), covers: 5, ..s };
        backend::save_summary(&writer, &id, &s2).unwrap();
        assert_eq!(backend::conversation_summary(&info.db, &id).unwrap().unwrap().covers, 5);
        assert!(backend::summary_from_json(Some(&serde_json::json!({ "text": "", "turns": 2 }))).is_none());
    }

    /// The plan of a real question: a long conversation in a small context is compacted, oldest turns first.
    #[test]
    fn a_long_conversation_in_a_small_context_is_compacted() {
        let turn = |i: usize| Turn { question: format!("Pregunta {i} {}", "palabra ".repeat(40)), answer: "respuesta ".repeat(150) };
        let history: Vec<Turn> = (0..12).map(turn).collect();
        let need = need_for(8192, "¿Y ahora?", &[], 0, ProviderKind::Fake, &[], None, &history, true);
        match need.plan() {
            Plan::Compact { fold, .. } => assert!(fold >= 1 && fold < 12, "{fold}"),
            p => panic!("{p:?}"),
        }
        let short: Vec<Turn> = (0..2).map(turn).collect();
        assert!(matches!(need_for(8192, "¿Y ahora?", &[], 0, ProviderKind::Fake, &[], None, &short, true).plan(), Plan::Fits { .. }));
        // the lowest level still takes a question, with room for some sources
        // (without the tools: their descriptions alone take most of 4K; from 8K they fit)
        assert!(!tools_fit(&need_for(4096, "¿Cuándo es la demo?", &[], 0, ProviderKind::Fake, &[], None, &[], true)));
        let need = need_for(4096, "¿Cuándo es la demo?", &[], 0, ProviderKind::Fake, &[], None, &[], false);
        assert!(need.fixed + need.reserve + 1500 < 4096, "fixed {} reserve {}", need.fixed, need.reserve);
        assert!(tools_fit(&need_for(8192, "¿Cuándo es la demo?", &[], 0, ProviderKind::Fake, &[], None, &[], true)));
        // twenty pictures do not fit in 4K whatever is summarised
        assert!(matches!(need_for(4096, "¿Qué ves?", &[], 20, ProviderKind::Fake, &[], None, &short, false).plan(), Plan::TooBig { .. }));
    }

    #[test]
    fn status_lines() {
        let m = |plan: Plan, used: usize| Meter {
            breakdown: Breakdown { context: 1000, reserve: 100, instructions: used, ..Default::default() },
            plan,
            model: "m".into(),
            provider: ProviderKind::Fake,
            sources_estimated: false,
            images: 0,
            pages: 0,
        };
        assert_eq!(status_line(&m(Plan::Fits { sources: 1 }, 300)), "Cabe de sobra.");
        assert_eq!(status_line(&m(Plan::Fits { sources: 1 }, 750)), "Pronto resumirá lo más antiguo.");
        assert_eq!(status_line(&m(Plan::Compact { fold: 2, sources: 1 }, 900)), "Al enviar, resumirá lo más antiguo.");
        assert!(m(Plan::TooBig { over: 5 }, 900).too_big());
    }
}
