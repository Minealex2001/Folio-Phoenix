//! A question answered: what the notebook says about it, what the model is given, and the tools it uses (the
//! desktop's `ask_thread` and `ChatHost`). It runs on a thread of its own.

use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use folio_i18n::tr;
use folio_llm::{CancelToken, ErrorKind, LlmError, ProviderKind, ToolCall};
use folio_quill::agent::{AgentEvent, ChangeRef, ToolHost, ToolOutcome};
use folio_quill::ask::{self, AskOptions};
use folio_quill::budget::{self, Plan};
use folio_quill::cloud;
use folio_quill::index::Indexer;
use folio_quill::memory::{self, Remember};
use folio_quill::permits::{Gate, Resolution, TaintFrom, after_decision, gate, memory_refusal};
use folio_quill::providers::error_word;
use folio_quill::read_tools::ReadCtx;
use folio_quill::retrieve::RetrieveOptions;
use folio_quill::wide::{self, Far, Other, Why};
use folio_quill::plan::{self, PlanCard, PlanState};
use folio_quill::tools::{self, Action, Decision, Rule, Taint};
use folio_quill::web_need;
use folio_quill::web_turn::{self, WebTurn};
use folio_quill::ext_mcp::{self, TurnTools};
use folio_quill::{Answer, actions, external, levels};
use folio_store::QuillNewChange;

use super::chat::{Asks, End, QuillChat, QuillShut, Sent, ShutWhy, Step, StepLook, Summary, Waiting, card_of, change_of};
use super::{Prefs, keep_rule, setup};
use crate::calendar::offset_at;
use crate::{Inner, lock};

/// How often the app is told of new letters.
const LETTERS: Duration = Duration::from_millis(60);

fn today() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    (now + offset_at(now)).div_euclid(86_400_000)
}

/// Nothing of what failed goes to the log but its kind and what the server said of it.
fn broken(what: &'static str) -> impl Fn(crate::Problem) -> LlmError {
    move |_| LlmError::new(ErrorKind::Server, tr!("quillset-backend-read-failed")).with_detail(what)
}

fn shut(e: anyhow::Error) -> LlmError {
    match e.downcast::<LlmError>() {
        Ok(e) => e,
        Err(e) => LlmError::new(ErrorKind::Server, tr!("quillset-backend-search-failed")).with_detail(format!("{e:#}")),
    }
}

pub(super) fn answer(chat: &Arc<QuillChat>, at: usize, cancel: &CancelToken) {
    let t0 = Instant::now();
    let mut shrunk = false;
    let mut r = ask_it(chat, at, cancel, &mut shrunk);
    // The model takes less than was thought: again, with less, while nothing was done.
    for _ in 0..3 {
        if !std::mem::take(&mut shrunk) || !chat.turn(at, |t| (t.steps.is_empty() && t.changes.is_empty()).then(|| t.text.clear()).is_some()).unwrap_or(false) {
            break;
        }
        r = ask_it(chat, at, cancel, &mut shrunk);
    }
    match &r {
        Ok(a) => folio_log::info("phone: quill: answered", &[("provider", a.provider.id().into()), ("cites", a.citations.len().into()), ("ms", folio_log::since(t0))]),
        Err(e) => folio_log::warn("phone: quill: not answered", &[("kind", error_word(e.kind).into()), ("detail", e.detail.as_deref().map(folio_log::text).into()), ("ms", folio_log::since(t0))]),
    }
    let carried = chat.quietly(at, |t| t.asks).unwrap_or_default();
    let mut well = r.is_ok();
    chat.turn(at, |t| {
        t.waiting = None;
        match r {
            Ok(a) => {
                if let Some(n) = &a.native_search {
                    t.web.native(n);
                }
                if t.asks == Asks::Plan {
                    t.plan = plan::parse(&a.text).map(|(_, steps)| PlanCard::new(steps));
                }
                (t.text, t.cites, t.unknown, t.truncated) = (a.text, a.citations, a.unknown, a.truncated);
                (t.model, t.egress) = (a.model, Some(a.egress));
                t.end = End::Done;
            }
            Err(e) if e.kind == ErrorKind::Cancelled => t.end = End::Stopped,
            Err(e) => t.end = End::Failed(Some(e)),
        }
        for s in t.steps.iter_mut().filter(|s| s.look == StepLook::Going) {
            (s.look, s.why) = (StepLook::Failed, Some(tr!("quillui-ctx-stopped")));
            // Its card was never answered.
            if s.action.is_some() && s.res.is_none() {
                s.res = Some(Resolution::Cancelled);
            }
        }
    });
    if let Asks::Carry { of, .. } = carried {
        well &= !cancel.is_cancelled();
        chat.turn(of, |t| {
            if let Some(p) = &mut t.plan {
                p.ended(well);
            }
        });
        if chat.keep_plan(of).is_err() {
            folio_log::warn("phone: quill: the plan was not kept", &[]);
        }
    }
    if let Err(e) = chat.finish(at) {
        folio_log::warn("phone: quill: the answer was not kept", &[("error", folio_log::err(&e))]);
    }
    // How much its model takes, for the next one.
    if well && let Some(c) = lock(&chat.asked).take() {
        levels::ask(c);
    }
}

/// What was written since the last question can be found too.
fn index(chat: &QuillChat, cancel: &CancelToken) -> Result<(), LlmError> {
    let ix = Indexer::with_offset(offset_at);
    let mut first = true;
    loop {
        if cancel.is_cancelled() {
            return Err(LlmError::cancelled());
        }
        // A few pages at a time: meanwhile the app reads and writes. It is this phone's own: nothing to synchronise.
        let left = chat.notebook().map_err(shut)?.here(|s| {
            if std::mem::take(&mut first) {
                ix.ensure(s)?;
            }
            let r = ix.step(s, 8)?;
            Ok(r.sources > 0 && r.remaining > 0)
        });
        if !left.map_err(broken("index"))? {
            return Ok(());
        }
    }
}

/// What reading them for the first time may add to a question; the next one goes on from there.
const PATIENCE: Duration = Duration::from_secs(12);

/// The other notebooks: those without a password that let their words go to `kind`.
fn others(chat: &QuillChat, folio: &Inner, here: &str, kind: ProviderKind, cancel: &CancelToken) -> (Vec<Other>, Vec<(Far, Why)>) {
    let (mut open, mut shut) = (Vec::new(), Vec::new());
    if !chat.wide.load(std::sync::atomic::Ordering::Relaxed) {
        return (open, shut);
    }
    let until = Instant::now() + PATIENCE;
    let ix = Indexer::with_offset(offset_at);
    for n in folio_store::notebooks::list(&folio.data).into_iter().filter(|n| n.id != here) {
        if cancel.is_cancelled() {
            break;
        }
        let far = Far { id: n.id, name: n.name };
        if crate::is_encrypted(&n.db) {
            shut.push((far, Why::Password));
            continue;
        }
        let read = || -> anyhow::Result<Option<folio_store::Store>> {
            let mut s = folio_store::Store::open(&n.db, crate::notebook::opts("folio-phone"))?;
            if !super::allowed(folio, &s, kind)? {
                return Ok(None);
            }
            wide::index(&mut s, &ix, until, cancel)?;
            Ok(Some(s))
        };
        match read() {
            Ok(Some(store)) => open.push(Other { far, store }),
            Ok(None) => shut.push((far, Why::Provider)),
            Err(e) => {
                folio_log::warn("phone: quill: another notebook could not be read", &[("error", folio_log::err(&e))]);
                shut.push((far, Why::Failed));
            }
        }
    }
    folio_log::info("phone: quill: the other notebooks", &[("read", open.len().into()), ("not_read", shut.len().into())]);
    (open, shut)
}

/// Show a card until it is answered. `None`: nobody will.
fn asked(chat: &QuillChat, at: usize, cancel: &CancelToken, card: super::chat::QuillCard) -> Option<Decision> {
    let (reply, said) = channel();
    chat.turn(at, |t| t.waiting = Some(Waiting { call: card.call.clone(), card, reply }));
    loop {
        if cancel.is_cancelled() || chat.notebook.strong_count() == 0 {
            cancel.cancel();
            return None;
        }
        match said.recv_timeout(Duration::from_millis(100)) {
            Ok(d) => return Some(d),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Some(Decision::No),
        }
    }
}

/// What a question may do with the web. `apart`: its own search is asked as another question, because the one that goes
/// has begun without it or, in Gemini, cannot search and use tools at once.
fn web_of(folio: &Arc<Inner>, kind: ProviderKind, given: &[String], apart: bool) -> WebTurn {
    let prefs = Prefs::read(folio);
    let mark = super::web_mark(&prefs, kind);
    let mut web = WebTurn::resolve(&prefs.web, kind, web_turn::search_refused(&mark), |e| super::web_key(folio, e));
    if web.native.is_some() && (apart || kind == ProviderKind::Gemini) {
        web.grounded_key = mark;
        web.grounded_by = setup(folio, folio_quill::tasks::Task::Chat, given).ok().map(|s| s.provider);
    }
    web
}

/// Ask whether the internet may be used, and remember a yes. What was chosen in the settings meanwhile stays.
fn allow_web(chat: &QuillChat, at: usize, cancel: &CancelToken, folio: &Arc<Inner>, kind: ProviderKind, call: &ToolCall) -> bool {
    let prefs = Prefs::read(folio);
    let refused = web_turn::search_refused(&super::web_mark(&prefs, kind));
    let card = super::chat::web_card(call, prefs.web.would_ask(kind, refused), super::reach::city(folio).as_deref());
    let d = asked(chat, at, cancel, card);
    let yes = matches!(d, Some(Decision::AllowOnce | Decision::AllowAlways));
    folio_log::info("phone: quill: web asked for", &[("allowed", yes.into())]);
    if !yes {
        return false;
    }
    if let Err(e) = super::keep(folio, |p| p.web.allow(kind, refused)) {
        folio_log::warn("phone: quill: the permission was not kept", &[("error", folio_log::err(&e))]);
        return false;
    }
    folio.settings_sync();
    true
}

/// For a model without tools: it says whether the question needs the internet, and Folio searches once.
#[allow(clippy::too_many_arguments)]
fn look_first(chat: &QuillChat, at: usize, cancel: &CancelToken, folio: &Arc<Inner>, set: &super::Setup, question: &str, before: Option<&str>, today: i64, heard: bool) -> Result<Vec<folio_quill::Source>, LlmError> {
    let kind = set.kind;
    let mut web = web_of(folio, kind, &[], false);
    if !web.asks && web.search.is_none() {
        return Ok(Vec::new());
    }
    let city = super::reach::city(folio);
    let Some(need) = web_need::ask(set.provider.as_ref(), question, before, city.as_deref(), today, cancel)? else { return Ok(Vec::new()) };
    let call = need.call();
    let id = call.id.clone();
    let step = |look, why| {
        chat.turn(at, |t| {
            if let Some(s) = t.step(&id) {
                (s.look, s.why) = (look, why);
            }
        });
    };
    let line = folio_quill::web::describe_call(&call);
    chat.turn(at, |t| t.steps.push(Step { kind: tools::step_kind(&call.name).into(), call: call.id.clone(), line, look: StepLook::Going, why: None, action: None, res: None, other: None }));
    if web.asks || heard {
        if !allow_web(chat, at, cancel, folio, kind, &call) {
            if cancel.is_cancelled() {
                return Err(LlmError::cancelled());
            }
            step(StepLook::Failed, None);
            return Ok(Vec::new());
        }
        web = web_of(folio, kind, &[], false);
    }
    // (it may have been said on the card)
    let call = folio_quill::web::near(&call, super::reach::city(folio).as_deref().filter(|_| need.place).unwrap_or(""));
    let query = call.arguments["query"].as_str().unwrap_or_default();
    let found = web.search.as_ref().map(|cfg| {
        web_turn::search_once(cfg, query, web_need::MOST, web_need::CHARS, cancel, &mut |u| {
            chat.quietly(at, |t| t.web.used(u));
        })
    });
    if cancel.is_cancelled() {
        return Err(LlmError::cancelled());
    }
    match found {
        Some(Ok(l)) => {
            step(StepLook::Done, None);
            Ok(l)
        }
        Some(Err(e)) => {
            step(StepLook::Failed, Some(e.message()));
            Ok(Vec::new())
        }
        None => {
            step(StepLook::Failed, None);
            Ok(Vec::new())
        }
    }
}

/// `shrunk`: the model refused what it was given, and with less it may not.
fn ask_it(chat: &Arc<QuillChat>, at: usize, cancel: &CancelToken, shrunk: &mut bool) -> Result<Answer, LlmError> {
    let nb = chat.notebook().map_err(shut)?;
    let folio = nb.folio().ok_or_else(|| LlmError::new(ErrorKind::Server, ""))?;
    let given = nb.read(super::given).map_err(broken("consent"))?;
    let set = setup(&folio, folio_quill::tasks::Task::Chat, &given)?;
    let kind = set.kind;
    chat.turn(at, |t| (t.provider, t.region, t.model) = (Some(kind), set.region, set.model.clone()));
    if !nb.read(|s| super::allowed(&folio, s, kind)).map_err(broken("consent"))? {
        return Err(LlmError::new(ErrorKind::BadRequest, "").with_detail("this notebook's words may not go there"));
    }
    index(chat, cancel)?;
    let (others, left_out) = others(chat, &folio, &nb.info().id, kind, cancel);
    let notebooks = wide::rule(&others.iter().map(|o| &o.far).collect::<Vec<_>>(), &left_out);
    chat.turn(at, |t| {
        t.shut = left_out
            .into_iter()
            .map(|(f, w)| QuillShut { id: f.id, name: f.name, why: match w { Why::Password => ShutWhy::Password, Why::Provider => ShutWhy::Provider, Why::Failed => ShutWhy::Failed } })
            .collect()
    });

    let Some((mut question, open, images, asks, heard)) = chat.quietly(at, |t| (t.question.clone(), t.open.clone(), t.images.clone(), t.asks, t.heard)) else { return Err(LlmError::cancelled()) };
    let attached = lock(&chat.pages).clone();
    let mut steps = 0;
    if let Asks::Carry { of, from } = asks {
        let left = chat.turn(of, |t| {
            let p = t.plan.as_mut()?;
            p.state = PlanState::Running;
            Some(p.steps[from.min(p.steps.len())..].to_vec())
        });
        let left = left.flatten().unwrap_or_default();
        (question, steps) = (plan::carry_out(&left), left.len());
    }
    // It was changed after the photograph was taken.
    let sees = if kind == ProviderKind::Cloud { cloud::sees(&set.model) } else { kind.sees_images() };
    if !images.is_empty() && !sees {
        return Err(LlmError::new(ErrorKind::BadRequest, tr!("quillui-ctx-no-vision", name = super::short_label(kind))));
    }
    let context = set.context;
    let mut refused = |e: &LlmError| {
        let stated = folio_llm::model_docs::context_from_error(&format!("{} {}", e.message, e.detail.as_deref().unwrap_or_default()));
        *shrunk = e.kind == ErrorKind::ContextTooLong && set.asked.as_ref().is_some_and(|c| levels::refused(c, context, stated));
    };
    *lock(&chat.asked) = set.asked.as_ref().map(|c| folio_llm::ProviderConfig { timeout: Duration::from_secs(8), ..c.clone() });
    let (mut sources, memory) = nb
        .read(|s| {
            let found = match wide::retrieve(s, &others, None, None, &question, open.as_ref(), &attached, &RetrieveOptions::for_context(context), cancel) {
                Ok(f) => f,
                Err(e) => return Ok(Err(shut(e))),
            };
            let budget = (context * 4 / 10 / 4).clamp(800, 4000);
            Ok(Ok((found, if chat.temporary { Default::default() } else { memory::select(s, None, &question, budget)? })))
        })
        .map_err(broken("retrieve"))??;
    sources.extend(memory.sources);
    if steps > 0 {
        // What comes by itself from a meeting does not make every step ask again.
        sources.retain(|s| s.from_open_page || attached.iter().any(|p| Some(&p.page_id) == s.page_id.as_ref()) || s.kind != folio_quill::SourceKind::Meeting);
    }
    drop(nb);

    let today = today();
    let mut past = chat.past(at);
    let mut results = false;
    if kind == ProviderKind::Nano && asks == Asks::default() {
        let before = past.history.last().map(|t| t.question.clone());
        let mut found = look_first(chat, at, cancel, &folio, &set, &question, before.as_deref(), today, heard)?;
        results = !found.is_empty();
        // First: if not all fits, it is the last that is left out.
        found.append(&mut sources);
        sources = found;
    }
    folio_quill::renumber(&mut sources);

    // What fits: the passages give way to the conversation, and a long conversation is summed up.
    let mut summary = past.summary.as_ref().map(|s| s.text.clone());
    let prefs = super::Prefs::read(&folio);
    let own = prefs.own.clone();
    let need = |tools: bool| {
        let mut n = budget::need_for(context, &question, &sources, images.len(), kind, &memory.profile, summary.as_deref(), &past.history, tools, today);
        n.fixed += budget::tokens(&folio_quill::prompt::own_block(&own)) + budget::tokens(&notebooks);
        n
    };
    let with = need(true);
    // Gemini Nano has no room for them, and Folio does not give them to it.
    let tools = kind != folio_llm::ProviderKind::Nano && budget::tools_fit(&with);
    if steps > 0 && !tools {
        return Err(LlmError::new(ErrorKind::ToolsUnsupported, tr!("quillui-chat-plan-small")));
    }
    let plan = if tools { with } else { need(false) }.plan();
    let mut compacted = 0;
    match plan {
        Plan::TooBig { over } => return Err(LlmError::new(ErrorKind::ContextTooLong, budget::too_big_message(&set.model, images.len(), attached.len() + usize::from(open.is_some()))).with_detail(format!("{over} tokens too many for {context}"))),
        Plan::Compact { fold, sources: fit } => {
            chat.turn(at, |t| t.end = End::Going(tr!("mobile-quill-summing")));
            let fold = fold.min(past.titled.len());
            let text = budget::summarize(set.provider.as_ref(), summary.as_deref(), &past.titled[..fold], Some(context as u32), cancel)?;
            chat.summed(Summary { text: text.clone(), covers: past.summary.as_ref().map_or(0, |s| s.covers) + fold, egress: set.provider.egress() });
            summary = Some(text);
            past.history.drain(..fold);
            compacted = fold;
            sources.truncate(fit);
        }
        Plan::Fits { sources: fit } => sources.truncate(fit),
    }
    let doing = match sources.as_slice() {
        [] => tr!("quillset-service-nothing-found"),
        [s] => tr!("quillset-service-reading-one", title = s.title.as_str()),
        l => tr!("quillset-service-reading-many", count = l.len()),
    };
    let sent = Sent {
        passages: sources.len(),
        open_page: sources.iter().any(|s| s.from_open_page),
        sources_tokens: sources.iter().map(|s| budget::tokens(&folio_quill::prompt::source_element(s, true))).sum(),
        with_summary: summary.is_some(),
        compacted,
    };
    chat.turn(at, |t| (t.sent, t.egress, t.end) = (sent, Some(set.provider.egress()), End::Going(doing)));

    // The web, for whoever can use tools.
    let web = if tools { web_of(&folio, kind, &given, false) } else { WebTurn::default() };
    let native = web.native.is_some() && kind != ProviderKind::Gemini;
    let mode = if results { web_need::RULE } else if asks == Asks::Plan { plan::propose_rule() } else { "" }.to_string() + &notebooks;
    let opts = AskOptions { mode, native_web_search: native, city: super::reach::city(&folio), images, profile: memory.profile, own, summary, context_tokens: Some(context as u32), ..AskOptions::for_context(context) };
    let mut told = Instant::now();
    let mut on_token = |s: &str| {
        // Whoever was asking closed the notebook.
        if chat.notebook.strong_count() == 0 {
            cancel.cancel();
        }
        if told.elapsed() >= LETTERS {
            told = Instant::now();
            chat.turn(at, |t| t.text.push_str(s));
        } else {
            chat.quietly(at, |t| t.text.push_str(s));
        }
    };
    if !tools {
        let r = ask::answer_with_more(set.provider.as_ref(), &question, &past.history, &sources, today, &opts, &Vec::new, cancel, &mut on_token);
        by(chat, at, set.provider.as_ref());
        return r.inspect_err(&mut refused);
    }
    // How this phone looks is not Quill's.
    let mut specs: Vec<_> = tools::specs_for_context(context).into_iter().filter(|t| tools::find(&t.name).and_then(|t| t.action) != Some(Action::Appearance)).collect();
    specs.extend(web.specs());
    if steps > 0 {
        specs.push(plan::step_done_spec(steps));
    }
    if asks != Asks::Plan && chat.notebook().ok().and_then(|n| n.folio()).is_some_and(|f| super::pictures::offered(&f)) {
        specs.push(folio_quill::pictures::spec());
    }
    // What other apps offer. Not while planning: what they do cannot be told from what they read.
    let apps = if asks == Asks::Plan { Default::default() } else { chat.notebook().map_err(shut)?.read(|s| super::apps::offered(&prefs, s)).map_err(broken("apps"))? };
    specs.extend(apps.specs.iter().cloned());
    let mut host = Host { chat: chat.clone(), at, cancel: cancel.clone(), today, asks, web, heard, web_no: false, apps, folio, kind, given, others };
    let mut on_event = |ev: AgentEvent| {
        chat.turn(at, |t| match ev {
            // What came before was said on the way to its tools.
            AgentEvent::Round(n) if n > 1 => t.text.clear(),
            AgentEvent::ToolStarted { tool, .. } if tool == plan::T_STEP_DONE => {}
            AgentEvent::ToolStarted { call_id, tool, summary } => t.steps.push(Step { kind: tools::step_kind(&tool).into(), call: call_id, line: summary, look: StepLook::Going, why: None, action: None, res: None, other: None }),
            AgentEvent::ToolFinished { call_id, ok, summary } => {
                if let Some(s) = t.step(&call_id) {
                    (s.look, s.why) = if ok { (StepLook::Done, None) } else { (StepLook::Failed, Some(summary)) };
                }
            }
            AgentEvent::Round(_) | AgentEvent::Changed { .. } | AgentEvent::Thinking(_) => {}
        });
    };
    let r = ask::answer_with_tools(set.provider.as_ref(), &question, &past.history, &sources, today, &opts, &specs, &mut host, cancel, &mut on_token, &mut on_event);
    by(chat, at, set.provider.as_ref());
    let mut a = r.inspect_err(&mut refused)?.answer;
    if kind == ProviderKind::Gemini
        && let Some(g) = host.web.grounded.take()
    {
        // Google asks for the pages its search used to be always listed.
        let mut next = a.citations.iter().map(|c| c.n).chain(sources.iter().map(|s| s.n)).max().unwrap_or(0) + 1;
        for p in g.pages {
            if !a.citations.iter().any(|c| c.source.web_url() == p.web_url()) {
                a.citations.push(folio_quill::Citation { n: next, source: folio_quill::Source { n: next, ..p } });
                next += 1;
            }
        }
        a.native_search = Some(folio_quill::NativeSearch { engine: host.web.native.take().unwrap_or_default(), searches: g.searches.max(1), entry_point_html: g.entry_point_html, google_grounded: true });
    }
    Ok(a)
}

/// Who answered, of Quill Cloud: where the desktop keeps it.
fn by(chat: &QuillChat, at: usize, p: &dyn folio_llm::ChatProvider) {
    if let Some(who) = p.answered_by() {
        chat.quietly(at, |t| t.extra.insert("via".into(), who.into()));
    }
}

/// Quill's tools on the open notebook.
struct Host {
    chat: Arc<QuillChat>,
    at: usize,
    cancel: CancelToken,
    today: i64,
    asks: Asks,
    web: WebTurn,
    /// See `Turn::heard`; no longer, after a yes.
    heard: bool,
    /// It was, and it was said no: not in this question.
    web_no: bool,
    apps: TurnTools,
    folio: Arc<Inner>,
    kind: ProviderKind,
    given: Vec<String>,
    /// Those that are read too.
    others: Vec<Other>,
}

const NO_READ: &str = "Could not read the notebook.";

impl ToolHost for Host {
    fn describe(&self, call: &ToolCall) -> Option<String> {
        self.apps.targets.get(&call.name).map(|t| external::describe(&t.server.label(), &t.tool.label()))
    }

    fn call(&mut self, call: &ToolCall, taint: Taint) -> ToolOutcome {
        if call.name == plan::T_STEP_DONE {
            let (Some(i), Asks::Carry { of, from }) = (plan::step_of(call), self.asks) else { return ToolOutcome::error("Say the number of the step.") };
            self.chat.turn(of, |t| {
                if let Some(p) = &mut t.plan {
                    p.step_done(from + i);
                }
            });
            return ToolOutcome::ok("Noted.");
        }
        if folio_quill::web::is_web(&call.name) {
            if self.web_no {
                return self.web.refuse();
            }
            let asks = self.heard || self.web.needs_ok(call);
            if asks {
                if !allow_web(&self.chat, self.at, &self.cancel, &self.folio, self.kind, call) {
                    self.web_no = self.heard;
                    return self.web.refuse();
                }
                self.heard = false;
                self.web = web_of(&self.folio, self.kind, &self.given, true);
            }
            let city = super::reach::city(&self.folio);
            let call = &match self.web.placed(call, city.as_deref()) {
                Ok(c) => c,
                // (its card already asked for the city)
                Err(_) if asks => call.clone(),
                Err(out) => return out,
            };
            let (chat, at) = (self.chat.clone(), self.at);
            let mut used = |u| {
                chat.quietly(at, |t| t.web.used(u));
            };
            return folio_llm::at_once(self.web.call_later(call, &self.cancel, &mut used)).unwrap_or_else(|| ToolOutcome::error("Not available now."));
        }
        if self.apps.targets.contains_key(&call.name) {
            return self.app(call, taint);
        }
        let changes = tools::is_memory_write(&call.name) || tools::find(&call.name).and_then(|t| t.action).is_some();
        if self.asks == Asks::Plan && changes {
            return ToolOutcome::error("Plan mode: nothing can be changed yet. Answer with the numbered steps of the plan.");
        }
        if folio_quill::pictures::is_picture(&call.name) {
            return match folio_quill::pictures::asked(call) {
                Ok((what, shape)) => {
                    self.chat.propose(self.at, what, shape);
                    ToolOutcome::ok(folio_quill::pictures::PROPOSED)
                }
                Err(e) => ToolOutcome::error(e),
            };
        }
        if tools::is_memory_write(&call.name) {
            return self.remember(call, taint);
        }
        match tools::find(&call.name).map(|t| t.action) {
            Some(None) => self.look(call),
            Some(Some(Action::Appearance)) | None => ToolOutcome::error("There is no such tool here."),
            Some(Some(a)) => self.change(call, a, taint),
        }
    }
}

impl Host {
    fn look(&self, call: &ToolCall) -> ToolOutcome {
        let ctx = ReadCtx { embedder: None, today: self.today, offset_at: &offset_at, can_read: None, cancel: &self.cancel };
        let Ok(nb) = self.chat.notebook() else { return ToolOutcome::error(NO_READ) };
        nb.read(|s| Ok(wide::read(s, &self.others, call, &ctx))).unwrap_or_else(|_| ToolOutcome::error(NO_READ))
    }

    fn asked(&self, card: super::chat::QuillCard) -> Option<Decision> {
        asked(&self.chat, self.at, &self.cancel, card)
    }

    /// A tool of another app: its rule or a card, then the call there. What it answers is another app's: from then on
    /// nothing goes without asking.
    fn app(&mut self, call: &ToolCall, taint: Taint) -> ToolOutcome {
        let Some(t) = self.apps.targets.get(&call.name).cloned() else { return ToolOutcome::error("There is no such tool here.") };
        if let Err(e) = folio_quill::agent::object_args(call) {
            return ToolOutcome::error(e);
        }
        let (server, tool) = (t.server.label(), t.tool.label());
        let was = |res| {
            self.chat.turn(self.at, |x| {
                if let Some(s) = x.step(&call.id) {
                    (s.other, s.res) = (Some(serde_json::json!({ "ext": { "server": server, "tool": tool } })), res);
                }
            });
        };
        match ext_mcp::gate(t.tool.rule, &tool, &server, taint) {
            Gate::Refuse(m) => {
                was(Some(Resolution::AutoNever));
                return ToolOutcome::error(m);
            }
            Gate::Apply(_) => was(Some(Resolution::AutoAlways)),
            Gate::Ask { can_always, tainted } => {
                was(None);
                let Some(d) = self.asked(super::chat::app_card(&call.id, &t, &call.arguments, can_always, tainted, TaintFrom::of(taint))) else {
                    return ToolOutcome::error(ext_mcp::refused(&tool, &server, true));
                };
                let (rule, allowed) = ext_mcp::after(d, tainted);
                if let Some(r) = rule {
                    if let Some(t) = self.apps.targets.get_mut(&call.name) {
                        t.tool.rule = r;
                    }
                    if self.chat.notebook().ok().and_then(|n| n.folio()).is_none_or(|f| super::apps::keep_tool(&f, &t.server.id, &t.tool.name, r).is_err()) {
                        folio_log::warn("phone: quill: the rule of a tool was not kept", &[]);
                    }
                }
                if !allowed {
                    return ToolOutcome::error(ext_mcp::refused(&tool, &server, rule.is_none()));
                }
            }
        }
        self.chat.turn(self.at, |x| {
            if !x.apps.contains(&server) {
                x.apps.push(server.clone());
            }
        });
        let t0 = Instant::now();
        let r = ext_mcp::call(&t.server, &t.tool.name, call.arguments.clone(), &self.cancel);
        folio_log::info("phone: quill: external tool used", &[("server", folio_log::text(&t.server.id)), ("ok", r.as_ref().is_ok_and(|r| !r.is_error).into()), ("ms", folio_log::since(t0))]);
        match r {
            Ok(r) => ToolOutcome { content: folio_quill::prompt::external_block(&server, &t.tool.name, &r.to_text(external::MAX_RESULT_CHARS)), ok: !r.is_error, sources: Vec::new(), taint: Taint::app(), change: None },
            Err(e) => ToolOutcome::error(format!("Could not use \"{tool}\" from {server}: {}", ext_mcp::error_text(&e))),
        }
    }

    fn change(&self, call: &ToolCall, action: Action, taint: Taint) -> ToolOutcome {
        let (Ok(nb), at) = (self.chat.notebook(), self.at) else { return ToolOutcome::error(NO_READ) };
        let Some(folio) = nb.folio() else { return ToolOutcome::error(NO_READ) };
        let plan = match nb.read(|s| Ok(actions::plan(s, call, &Default::default()))) {
            Ok(Ok(p)) => p,
            Ok(Err(e)) => return ToolOutcome::error(e),
            Err(_) => return ToolOutcome::error(NO_READ),
        };
        let was = |res| {
            self.chat.turn(at, |t| {
                if let Some(s) = t.step(&call.id) {
                    (s.action, s.res) = (Some(action), res);
                }
            });
        };
        let rule = Prefs::read(&folio).rule(action);
        // «Hacerlo» is «Permitir una vez» for each step; what always asks still does, and so does what comes after
        // reading something that cannot give orders.
        let granted = matches!(self.asks, Asks::Carry { .. }) && rule != Rule::Never && action.can_always() && !taint.any();
        let permission = match gate(rule, action, taint) {
            Gate::Ask { .. } if granted => "once",
            Gate::Refuse(m) => {
                was(Some(Resolution::AutoNever));
                return ToolOutcome::error(m);
            }
            Gate::Apply(p) => {
                was(Some(Resolution::AutoAlways));
                p
            }
            Gate::Ask { can_always, tainted } => {
                let card = card_of(&call.id, &plan, can_always, tainted, TaintFrom::of(taint));
                self.chat.quietly(at, |t| {
                    if let Some(s) = t.step(&call.id) {
                        s.action = Some(action);
                    }
                });
                // The notebook may be closed while nobody answers.
                drop(nb);
                let Some(d) = self.asked(card) else { return ToolOutcome::error(tools::refused_message(action, true)) };
                let (rule, res) = after_decision(action, d, tainted);
                if let Some(r) = rule
                    && let Err(e) = keep_rule(&folio, action, r)
                {
                    folio_log::warn("phone: quill: the permission was not kept", &[("error", folio_log::err(&e))]);
                }
                folio_log::info("phone: quill: permission answered", &[("action", action.id().into()), ("kept", rule.map(|r| if r == Rule::Always { "always" } else { "never" }).into())]);
                match res {
                    Ok(p) => p,
                    Err(m) => return ToolOutcome::error(m),
                }
            }
        };
        let Ok(nb) = self.chat.notebook() else { return ToolOutcome::error(NO_READ) };
        let conversation_id = self.chat.conversation();
        let done = nb.write(|s| {
            let a = match actions::apply(s, &plan) {
                Ok(a) => a,
                Err(e) => return Ok(Err(e)),
            };
            let id = s.quill_change_insert(&QuillNewChange {
                conversation_id,
                message_id: None,
                client: None,
                action: action.id().into(),
                tool: call.name.clone(),
                page_id: a.page_id.clone(),
                summary: a.summary.clone(),
                permission: permission.into(),
                undo: a.undo.to_json(),
                snapshot_id: a.snapshot_id,
            })?;
            let told = s.quill_change(id)?.and_then(|c| change_of(s, &c));
            Ok(Ok((id, a, told)))
        });
        let (id, a, told) = match done {
            Ok(Ok(d)) => d,
            Ok(Err(e)) => return ToolOutcome::error(format!("Could not make the change: {e}")),
            Err(_) => return ToolOutcome::error("Could not make the change."),
        };
        self.chat.turn(at, |t| t.changes.extend(told));
        folio.listener.changed(a.page_id.iter().cloned().collect(), a.tree_changed);
        let mut out = ToolOutcome::ok(a.for_model);
        out.change = Some(ChangeRef { change_id: id, action, summary: a.summary });
        out
    }

    /// Quill's memory, not the notebook: the person just said it, so there is no card.
    fn remember(&self, call: &ToolCall, taint: Taint) -> ToolOutcome {
        const NOT: &str = "Could not change the memory.";
        if let Some(m) = memory_refusal(self.chat.temporary, taint) {
            return ToolOutcome::error(m);
        }
        let Ok(nb) = self.chat.notebook() else { return ToolOutcome::error(NOT) };
        if call.name == tools::T_FORGET_MEMORY {
            let id = match memory::to_forget(call) {
                Ok(id) => id,
                Err(m) => return ToolOutcome::error(m),
            };
            return match nb.write(|s| memory::forget(s, id)) {
                Ok(Some(text)) => ToolOutcome::ok(format!("Forgotten: \"{text}\".")),
                Ok(None) => ToolOutcome::error("There is no memory with that id."),
                Err(_) => ToolOutcome::error(NOT),
            };
        }
        let new = match Remember::of(call) {
            Ok(n) => n,
            Err(m) => return ToolOutcome::error(m),
        };
        match nb.write(|s| new.save(s, self.chat.conversation())) {
            Ok((id, old)) => ToolOutcome::ok(Remember::saved(id, old.as_deref())),
            Err(_) => ToolOutcome::error(NOT),
        }
    }
}
