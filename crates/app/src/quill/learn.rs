//! Quill's automatic memory: when it learns (docs/QUILL_ARQUITECTURA.md, «Memoria» › «Fuentes» y «Quién aprende»).
//!
//! A thread per open notebook looks every half minute for sources that are ready and learns from them with
//! `folio_quill::memory::learn` (the store is touched only in short jobs through the notebook's writer, never
//! while the model runs):
//! - **chats**: a stored conversation idle for 5 minutes, or the one the user just left (another conversation,
//!   a new one, closing the notebook). Temporary chats are never stored, so never learnt.
//! - **notes**: a page not edited for 10 minutes (half an hour with a cloud model). `quill_learnt` keeps the hash of what was learnt, so an
//!   unchanged page is not sent again. Meeting blocks are left out of a page (they are learnt as meetings).
//! - **meetings**: a `meeting_note` block whose transcript is finished (`meetingNoteDurationMs` set, text
//!   present) and whose page has been quiet for 2 minutes (the speakers may still be relabelled after stopping).
//!
//! Only sources edited in the last three days are looked at, so switching memory on in an old notebook does
//! not send years of notes to a model at once. Nothing runs while a meeting records, with Quill off, without
//! a model, or while the computer is busy with something else (`crate::pc_load`: a game, a render, a program at full
//! screen…): then the pass in progress is cancelled (it is repeated later), Folio's engine lets go of the graphics
//! card, and learning goes on once the computer has been calm for a while. Per-source switches live in Quill's preferences ([`MemoryPrefs`]); the user accepts,
//! per notebook, source and provider, before anything is sent to a cloud one.
//!
//! **With a cloud model** (owner, 2026-12-29: «hay PCs que no pueden, que la memoria pueda funcionar también en la
//! nube»; chosen for Memory in «Qué usa cada cosa», never by following the chat) every request costs money and none
//! of them loads the computer. So it does not wait for a busy computer, learns at most [`CLOUD_PER_DAY`] sources a
//! day, and after a failure (no credit, no network, a bad key…) it says why and waits [`CLOUD_HOLD`].
//!
//! Nothing with notebook text is logged: only counts, sizes, ids and source kinds. The log says why a look learnt
//! nothing (switch off, no model, nothing due) at `debug`, and why a pass failed (with the provider's detail).
//!
//! Debug-only test hook: `FOLIO_QUILL_LEARN_FAST=1` shortens the waits to seconds (chat 5 s, note 10 s,
//! meeting 2 s, a look every 2 s). With `FOLIO_QUILL_FAKE` the model is a deterministic stand-in
//! ([`FakeExtractor`]) that turns each sentence of the text into a memory; `FOLIO_QUILL_FAKE_LEARN_MS` sets how long
//! each of its answers takes (300 ms by default; cancelling cuts it short).

use folio_i18n::tr;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use web_time::Duration;

use anyhow::anyhow;
use folio_llm::{CancelToken, ChatDone, ChatEvent, ChatProvider, ChatRequest, Egress, ErrorKind, LlmError, ProviderKind, Role};
use folio_quill::memory::{self, LearnReport, LearnSource, MemorySourceKind, StoreAccess};
use folio_store::Store;
use folio_ui::motion::{replay_id, slide_in, Edge};
use folio_ui::prelude::*;
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::prelude::*;
use gpui::{AnyElement, Context, Task, div, px};
use serde_json::{Value, json};

use super::backend::{self, ProviderSetup};
use super::engine_glue::EngineHandle;
use super::prefs::QuillPrefs;
use super::service::QuillHub;
use crate::opener::open_reader;
use crate::writer::WriterHandle;

const WAIT: Duration = Duration::from_secs(30);
/// Sources learnt at most in one look (the rest wait for the next one).
const MAX_PER_LOOK: usize = 4;
/// Sources a cloud model learns at most in a day: a notebook just imported must not empty the user's account.
const CLOUD_PER_DAY: usize = 60;
/// After a cloud provider failed, how long nothing is asked of it.
const CLOUD_HOLD: Duration = Duration::from_secs(30 * 60);
/// A page shorter than this has nothing to learn.
const MIN_PAGE_CHARS: usize = 40;

// ------------------------------------------------------------------ preferences

/// The memory switches of Ajustes › Quill and Quill › Memoria (kept in `quill.json`, key `memory`).
#[derive(Clone, Debug, PartialEq)]
pub struct MemoryPrefs {
    /// Learn from chats. With a cloud provider it also needs that provider in `cloud_chats`.
    pub chats: bool,
    /// Learn from notes. With a cloud provider it also needs that provider in `cloud_pages`.
    pub pages: bool,
    /// Learn from meetings. With a cloud provider it also needs that provider in `cloud_meetings`.
    pub meetings: bool,
    /// Cloud providers (ids) the user accepted to send chats to, after the warning.
    pub cloud_chats: Vec<String>,
    /// The same for notes.
    pub cloud_pages: Vec<String>,
    /// The same for meeting transcripts.
    pub cloud_meetings: Vec<String>,
}

pub const SOURCES: [MemorySourceKind; 3] = [MemorySourceKind::Chat, MemorySourceKind::Page, MemorySourceKind::Meeting];

impl Default for MemoryPrefs {
    fn default() -> Self {
        Self { chats: true, pages: true, meetings: true, cloud_chats: Vec::new(), cloud_pages: Vec::new(), cloud_meetings: Vec::new() }
    }
}

impl MemoryPrefs {
    pub fn from_json(v: Option<&Value>) -> Self {
        let d = Self::default();
        let Some(v) = v else { return d };
        let b = |k: &str, def: bool| v.get(k).and_then(Value::as_bool).unwrap_or(def);
        let list = |k: &str| v.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
        Self { chats: b("chats", d.chats), pages: b("pages", d.pages), meetings: b("meetings", d.meetings), cloud_chats: list("cloudChats"), cloud_pages: list("cloudPages"), cloud_meetings: list("cloudMeetings") }
    }

    pub fn to_json(&self) -> Value {
        json!({"chats": self.chats, "pages": self.pages, "meetings": self.meetings, "cloudChats": self.cloud_chats, "cloudPages": self.cloud_pages, "cloudMeetings": self.cloud_meetings})
    }

    fn cloud_list(&self, kind: MemorySourceKind) -> &Vec<String> {
        match kind {
            MemorySourceKind::Chat => &self.cloud_chats,
            MemorySourceKind::Page => &self.cloud_pages,
            MemorySourceKind::Meeting => &self.cloud_meetings,
        }
    }

    /// The switch as the user left it (whatever the provider).
    pub fn wanted(&self, kind: MemorySourceKind) -> bool {
        match kind {
            MemorySourceKind::Chat => self.chats,
            MemorySourceKind::Page => self.pages,
            MemorySourceKind::Meeting => self.meetings,
        }
    }

    /// Whether Quill learns from `kind` with `provider` (the effective one; `None`: no model, never).
    pub fn source_on(&self, kind: MemorySourceKind, provider: Option<ProviderKind>) -> bool {
        let Some(p) = provider else { return false };
        self.wanted(kind) && !self.needs_warning(kind, Some(p))
    }

    /// Turning `kind` on with `provider` first needs the «sale del equipo» warning.
    pub fn needs_warning(&self, kind: MemorySourceKind, provider: Option<ProviderKind>) -> bool {
        provider.is_some_and(|p| !is_local(p) && !self.cloud_list(kind).iter().any(|x| x == p.id()))
    }

    /// The sources Quill learns from with `provider`.
    pub fn sources(&self, provider: ProviderKind) -> impl Iterator<Item = MemorySourceKind> + '_ {
        SOURCES.into_iter().filter(move |k| self.source_on(*k, Some(provider)))
    }

    /// Switch `kind` on or off with `provider`. On with a cloud provider records that it was accepted (call it
    /// after the warning); off forgets that acceptance.
    pub fn set(&mut self, kind: MemorySourceKind, on: bool, provider: Option<ProviderKind>) {
        match kind {
            MemorySourceKind::Chat => self.chats = on,
            MemorySourceKind::Page => self.pages = on,
            MemorySourceKind::Meeting => self.meetings = on,
        }
        let cloud = provider.filter(|p| !is_local(*p));
        let list = match kind {
            MemorySourceKind::Chat => &mut self.cloud_chats,
            MemorySourceKind::Page => &mut self.cloud_pages,
            MemorySourceKind::Meeting => &mut self.cloud_meetings,
        };
        if let Some(p) = cloud {
            list.retain(|x| x != p.id());
            if on {
                list.push(p.id().to_string());
            }
        }
    }
}

impl MemoryPrefs {
    /// `provider` may no longer have any source.
    pub fn withdraw(&mut self, provider: ProviderKind) {
        for list in [&mut self.cloud_chats, &mut self.cloud_pages, &mut self.cloud_meetings] {
            list.retain(|x| x != provider.id());
        }
    }
}

/// A provider that runs on this computer (Folio's engine, Ollama, LM Studio, the test stand-in).
pub fn is_local(kind: ProviderKind) -> bool {
    !super::service::needs_consent(kind)
}

/// The provider really in use (the debug stand-in may be playing a cloud one).
pub fn effective_kind(p: &QuillPrefs) -> Option<ProviderKind> {
    match p.provider {
        Some(ProviderKind::Fake) => backend::fake_as().or(Some(ProviderKind::Fake)),
        k => k,
    }
}

/// The provider `task` really uses (`None`: switched off or nothing configured).
pub fn task_kind(p: &QuillPrefs, task: super::prefs::Task) -> Option<ProviderKind> {
    if p.task_is_chat(task) {
        return effective_kind(p).filter(|_| p.configured());
    }
    p.task_target(task).map(|(c, _)| super::prefs::effective_kind_of(&c))
}

/// The provider memory learns with (`None`: «No aprender», or no model on this computer and none chosen in the cloud).
pub fn memory_kind(p: &QuillPrefs) -> Option<ProviderKind> {
    task_kind(p, super::prefs::Task::Memory)
}

// ------------------------------------------------------------------ timing (pure, tested)

/// The waits of the scheduler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub chat_idle_ms: i64,
    pub page_idle_ms: i64,
    pub meeting_settle_ms: i64,
    /// A source changed on another device waits this long here.
    pub elsewhere_ms: i64,
    /// Sources last edited before `now - lookback_ms` are not looked at.
    pub lookback_ms: i64,
    pub tick: Duration,
}

impl Timing {
    pub const NORMAL: Timing = Timing { chat_idle_ms: 5 * 60_000, page_idle_ms: 10 * 60_000, meeting_settle_ms: 2 * 60_000, elsewhere_ms: 30 * 60_000, lookback_ms: 3 * 86_400_000, tick: Duration::from_secs(30) };
    /// With a cloud model a note is sent whole each time it is learnt: wait until it is really finished.
    pub const CLOUD: Timing = Timing { page_idle_ms: 30 * 60_000, ..Self::NORMAL };
    pub const FAST: Timing = Timing { chat_idle_ms: 5_000, page_idle_ms: 10_000, meeting_settle_ms: 2_000, elsewhere_ms: 30_000, lookback_ms: 3 * 86_400_000, tick: Duration::from_secs(2) };

    pub fn current(cloud: bool) -> Timing {
        if super::service::debug_env("FOLIO_QUILL_LEARN_FAST").is_some_and(|v| v.trim() != "0") {
            Self::FAST
        } else if cloud {
            Self::CLOUD
        } else {
            Self::NORMAL
        }
    }
}

/// A source that may be learnt: its kind, id, title and the time of its last change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub kind: MemorySourceKind,
    pub id: String,
    pub label: String,
    pub stamp: i64,
    /// The page a meeting is in.
    pub page: Option<String>,
}

/// Whether a source changed at `stamp` is ready at `now`. `left`: the user left that conversation.
pub fn is_due(kind: MemorySourceKind, stamp: i64, now: i64, left: bool, t: &Timing) -> bool {
    if now - stamp > t.lookback_ms {
        return false;
    }
    let quiet = now - stamp;
    match kind {
        MemorySourceKind::Chat => left || quiet >= t.chat_idle_ms,
        MemorySourceKind::Page => quiet >= t.page_idle_ms,
        MemorySourceKind::Meeting => quiet >= t.meeting_settle_ms,
    }
}

/// What the scheduler remembers between looks (in memory only: `quill_learnt` is the lasting record).
#[derive(Default, Debug)]
pub struct Sched {
    /// The stamp each source had when it was last tried.
    attempted: HashMap<(MemorySourceKind, String), i64>,
    /// Conversations the user left since the last look.
    left: HashSet<String>,
    /// Sources another device changed, and until when they wait: that device learns them first, and what it learnt
    /// comes too.
    elsewhere: HashMap<String, i64>,
}

impl Sched {
    /// Changed on another device (page or conversation ids), seen now.
    pub fn changed_elsewhere(&mut self, ids: impl IntoIterator<Item = String>, now: i64, t: &Timing) {
        self.elsewhere.retain(|_, until| *until > now);
        self.elsewhere.extend(ids.into_iter().map(|id| (id, now + t.elsewhere_ms)));
    }

    pub fn leave(&mut self, conv: String) {
        self.left.insert(conv);
    }

    /// The candidates to learn now, oldest change first: due, switched on, and not tried at this stamp.
    pub fn pick(&self, cands: Vec<Candidate>, now: i64, t: &Timing, on: impl Fn(MemorySourceKind) -> bool) -> Vec<Candidate> {
        let mut v: Vec<Candidate> = cands
            .into_iter()
            .filter(|c| on(c.kind))
            .filter(|c| self.attempted.get(&(c.kind, c.id.clone())) != Some(&c.stamp))
            .filter(|c| ![Some(&c.id), c.page.as_ref()].into_iter().flatten().any(|id| self.elsewhere.get(id).is_some_and(|until| *until > now)))
            .filter(|c| is_due(c.kind, c.stamp, now, c.kind == MemorySourceKind::Chat && self.left.contains(&c.id), t))
            .collect();
        v.sort_by_key(|c| c.stamp);
        v
    }

    pub fn tried(&mut self, c: &Candidate) {
        self.attempted.insert((c.kind, c.id.clone()), c.stamp);
        if c.kind == MemorySourceKind::Chat {
            self.left.remove(&c.id);
        }
    }

    /// Try it again next time (the attempt was cancelled).
    pub fn untry(&mut self, c: &Candidate) {
        self.attempted.remove(&(c.kind, c.id.clone()));
    }
}

// ------------------------------------------------------------------ sources (blocking, on the learner's thread)

/// A finished meeting: transcript written and its length known.
pub fn meeting_finished(b: &folio_core::Block) -> bool {
    b.extra.get("meetingNoteDurationMs").is_some_and(|v| !v.is_null()) && !b.text.trim().is_empty()
}

fn scan(store: &Store, now: i64, t: &Timing) -> anyhow::Result<Vec<Candidate>> {
    let mut out = Vec::new();
    let since = now - t.lookback_ms;
    for c in store.quill_list_conversations(Some("chat"), 200)? {
        if c.updated_at >= since {
            out.push(Candidate { kind: MemorySourceKind::Chat, id: c.id, label: c.title, stamp: c.updated_at, page: None });
        }
    }
    for p in store.recent_pages(300)? {
        if p.last_edit_ms < since {
            break;
        }
        out.push(Candidate { kind: MemorySourceKind::Page, id: p.page_id, label: p.title, stamp: p.last_edit_ms, page: None });
    }
    for m in store.meeting_blocks()? {
        let stamp = m.page_edited_ms.unwrap_or(0);
        if stamp >= since && meeting_finished(&m.block) {
            let title = m.block.extra.get("meetingNoteTitle").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(str::to_string).unwrap_or(m.page_title);
            out.push(Candidate { kind: MemorySourceKind::Meeting, id: m.block.id, label: title, stamp, page: Some(m.page_id) });
        }
    }
    Ok(out)
}

/// The conversation as `User: …` / `Quill: …` lines. `None` when it is empty.
pub fn chat_text(msgs: &[folio_store::QuillMessage]) -> Option<String> {
    // Answers grounded with Google Search may only stay in the user's chat history (Gemini API terms): neither
    // they nor their question are learnt.
    let grounded = |m: &folio_store::QuillMessage| m.extra.get("acts").and_then(|a| a.get("web")).and_then(|w| w.get("grounded")).and_then(serde_json::Value::as_bool).unwrap_or(false);
    let skip: Vec<bool> = (0..msgs.len()).map(|i| grounded(&msgs[i]) || (msgs[i].role == "user" && msgs.get(i + 1).is_some_and(grounded))).collect();
    let mut out = String::new();
    for m in msgs.iter().enumerate().filter(|(i, m)| m.status == folio_store::QUILL_MSG_DONE && !skip[*i]).map(|(_, m)| m) {
        // labels for the model (English, like the prompt); the messages keep their own language
        let who = if m.role == "user" { "User" } else { "Quill" };
        out.push_str(&format!("{who}: {}\n", m.text.trim()));
    }
    (!out.trim().is_empty()).then_some(out)
}

fn source_for(store: &Store, c: &Candidate) -> anyhow::Result<Option<LearnSource>> {
    let text = match c.kind {
        MemorySourceKind::Chat => chat_text(&store.quill_messages(&c.id)?),
        MemorySourceKind::Page => store.quill_page_source(&c.id)?.filter(|p| !p.trashed).and_then(|p| {
            let body: Vec<String> =
                p.blocks.iter().filter(|b| b.kind != "meeting_note").map(folio_quill::read_tools::block_readable).filter(|s| !s.trim().is_empty()).collect();
            let text = format!("{}\n{}", p.title.trim(), body.join("\n"));
            (text.trim().chars().count() >= MIN_PAGE_CHARS).then_some(text)
        }),
        MemorySourceKind::Meeting => store.meeting_blocks()?.into_iter().find(|m| m.block.id == c.id).map(|m| m.block.text),
    };
    Ok(text.map(|text| LearnSource { kind: c.kind, id: c.id.clone(), label: c.label.clone(), text }))
}

/// `StoreAccess` through the notebook's writer: each step is one short job (the editor's saves go between).
pub struct WriterAccess(pub WriterHandle);

impl StoreAccess for WriterAccess {
    fn with_store<T: Send + 'static>(&self, f: Box<dyn FnOnce(&mut Store) -> anyhow::Result<T> + Send + 'static>) -> anyhow::Result<T> {
        self.0.run_job_now("quill-memory", move |s| f(s)).recv_timeout(WAIT).map_err(|_| anyhow!("the notebook did not respond in time"))?.map_err(|e| anyhow!(e))
    }
}

// ------------------------------------------------------------------ the test stand-in

/// Debug test mode (`FOLIO_QUILL_FAKE`): answers an extraction with one `add` per sentence of the text
/// (the user's lines of a chat; list markers removed), so the whole path can be tried without a model.
pub struct FakeExtractor {
    pub kind: ProviderKind,
}

impl FakeExtractor {
    /// The JSON this stand-in answers for one extraction prompt.
    pub fn answer_for(user: &str) -> String {
        let body = user.split_once("<text").and_then(|(_, r)| r.split_once('>')).map(|(_, r)| r).unwrap_or("");
        let body = body.rsplit_once("</text>").map(|(b, _)| b).unwrap_or(body);
        let mut ops = Vec::new();
        for line in body.lines() {
            let l = line.trim();
            if l.starts_with("Quill:") {
                continue;
            }
            let l = l.strip_prefix("Usuario:").or_else(|| l.strip_prefix("User:")).unwrap_or(l).trim();
            let l = l.trim_start_matches(['-', '*', '•', ' ']).trim();
            let l = l.trim_start_matches(|c: char| c.is_ascii_digit()).trim_start_matches(['.', ')', ' ']).trim();
            let n = l.chars().count();
            if (12..=200).contains(&n) && !l.ends_with(':') && !l.ends_with('?') {
                ops.push(json!({"op": "add", "text": l}));
            }
            if ops.len() >= 8 {
                break;
            }
        }
        Value::Array(ops).to_string()
    }
}

impl ChatProvider for FakeExtractor {
    fn kind(&self) -> ProviderKind {
        self.kind
    }
    fn egress(&self) -> Egress {
        if is_local(self.kind) { Egress::Local } else { Egress::Cloud { provider: self.kind } }
    }
    fn model(&self) -> &str {
        "fake"
    }
    fn chat(&self, req: &ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError> {
        // `FOLIO_QUILL_FAKE_LEARN_MS` (debug): a slower pass, to see «aprendiendo» and cancel one halfway.
        let ms = super::service::debug_env("FOLIO_QUILL_FAKE_LEARN_MS").and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(300);
        let t0 = std::time::Instant::now();
        while t0.elapsed() < Duration::from_millis(ms) && !cancel.is_cancelled() {
            std::thread::sleep(Duration::from_millis(50));
        }
        if cancel.is_cancelled() {
            return Err(LlmError::cancelled());
        }
        let user = req.messages.iter().rev().find(|m| m.role == Role::User).map(|m| m.content.as_str()).unwrap_or("");
        on_event(ChatEvent::Token(Self::answer_for(user)));
        Ok(ChatDone::default())
    }
    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        Ok(vec!["fake".into()])
    }
}

/// The model memory uses: the configured provider (the stand-in in the debug test mode).
pub fn make_provider(setup: &ProviderSetup, engine: &EngineHandle, cancel: &CancelToken) -> Result<Box<dyn ChatProvider>, LlmError> {
    if setup.kind == ProviderKind::Fake {
        if !super::service::fake_mode() {
            return Err(LlmError::new(ErrorKind::ModelNotFound, tr!("quillset-service-no-provider")));
        }
        return Ok(Box::new(FakeExtractor { kind: backend::fake_as().unwrap_or(ProviderKind::Fake) }));
    }
    backend::make_provider(setup, engine, cancel, &mut |_| {})
}

// ------------------------------------------------------------------ the learner

/// What the learner needs to know of the preferences.
#[derive(Clone, Debug)]
pub struct LearnConfig {
    pub setup: ProviderSetup,
    /// The provider really in use (decides local / cloud).
    pub kind: ProviderKind,
    pub mem: MemoryPrefs,
    pub embed: bool,
}

/// In this notebook the user let `kind` have what Quill learns from (a model on this computer needs no permission).
fn accepted(p: &QuillPrefs, kind: ProviderKind) -> bool {
    is_local(kind) || (p.has_consent(kind) && p.memory.sources(kind).next().is_some())
}

/// The config for these preferences (`None`: Quill off, without a model, or with one in the cloud the user has not
/// accepted in this notebook: nothing is learnt).
pub fn learn_config(p: &QuillPrefs) -> Option<LearnConfig> {
    let task = super::prefs::Task::Memory;
    let kind = task_kind(p, task).filter(|k| accepted(p, *k))?;
    Some(LearnConfig { setup: ProviderSetup::for_task(p, task)?, kind, mem: p.memory.clone(), embed: p.local_embeddings })
}

/// Why [`learn_config`] says no, in a few words for the log.
pub fn why_not_learning(p: &QuillPrefs) -> &'static str {
    let task = super::prefs::Task::Memory;
    match task_kind(p, task) {
        None => "the Memory task has no model (Don't learn, or no provider)",
        Some(k) if !accepted(p, k) => "the memory model is in the cloud and is not accepted in this notebook",
        Some(_) if ProviderSetup::for_task(p, task).is_none() => "could not resolve the memory model connection",
        Some(_) => "none",
    }
}

/// What a look learnt from one source.
#[derive(Clone, Debug)]
pub struct Learnt {
    pub kind: MemorySourceKind,
    pub id: String,
    pub label: String,
    pub report: LearnReport,
    /// Text of the first new memory (the notice shows it).
    pub first: Option<String>,
}

enum LearnMsg {
    Busy(bool),
    Learnt(Learnt),
    /// The cloud model could not be asked (why, for the user), or it answers again.
    Trouble(Option<String>),
    /// The computer became busy with something else, or calm again (`crate::pc_load`).
    Pc(Option<crate::pc_load::Busy>),
}

#[derive(Default)]
struct SharedState {
    config: Option<LearnConfig>,
    /// Why `config` is `None` (for the log).
    why_off: &'static str,
    left: Vec<String>,
    /// Pages and conversations another device changed since the last look.
    elsewhere: Vec<String>,
    cancel: Option<CancelToken>,
    wake: bool,
    /// The model or its permission changed: a wait after a failure is over.
    fresh: bool,
}

struct Shared {
    stop: AtomicBool,
    recording: AtomicBool,
    /// The computer is busy with something else (`crate::pc_load`).
    pc_busy: AtomicBool,
    /// The watcher gave its first verdict: until then nothing is learnt (a game may already be running).
    pc_known: AtomicBool,
    state: Mutex<SharedState>,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, SharedState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn cancel_running(&self) {
        if let Some(c) = self.lock().cancel.take() {
            c.cancel();
        }
    }
}

/// «Quill aprendió N cosas · Ver» under a conversation.
#[derive(Clone, Debug, PartialEq)]
pub struct LearnNotice {
    pub count: usize,
    /// The whole sentence, when it is not «Quill aprendió N cosas…» (a memory saved, updated or forgotten in the chat).
    pub message: Option<String>,
    pub first: Option<String>,
    pub ids: Vec<i64>,
    /// Bumped each time it grows (replays its entrance).
    pub epoch: usize,
}

/// The learner of the open notebook (owned by the hub).
#[derive(Default)]
pub struct Learner {
    db: Option<PathBuf>,
    shared: Option<Arc<Shared>>,
    task: Option<Task<()>>,
    /// Watches how busy the computer is while the learner lives.
    pc_watch: Option<crate::pc_load::Watcher>,
    /// The computer is busy with something else: learning (and the index's vectors) wait. The memory screen says so.
    pub pc_busy: Option<crate::pc_load::Busy>,
    /// The watcher gave its first verdict.
    pub pc_known: bool,
    /// Learning right now (Ajustes and the memory screen say so).
    pub busy: bool,
    /// Why the cloud model could not be asked the last time.
    pub trouble: Option<String>,
    /// Per conversation, what was learnt from it in this session.
    pub notices: HashMap<String, LearnNotice>,
    /// Learnt from somewhere else (another chat, a note, a meeting) since the user last saw it: shown under the
    /// conversation on screen, whichever it is, until «Ver» or a new learning replaces it.
    pub elsewhere: Option<LearnNotice>,
}

impl Learner {
    pub(crate) fn stop(&mut self) {
        if let Some(s) = self.shared.take() {
            s.stop.store(true, Ordering::SeqCst);
            s.cancel_running();
        }
        self.task = None;
        self.pc_watch = None;
        self.pc_busy = None;
        self.pc_known = false;
        self.db = None;
        self.busy = false;
        self.trouble = None;
    }

    /// Heavy background work (the index's vectors) waits: the computer is busy, or its first reading is still to
    /// come. `false` while the learner does not run (Quill off: the index then makes no vectors anyway).
    pub fn pc_hold(&self) -> bool {
        self.shared.is_some() && (!self.pc_known || self.pc_busy.is_some())
    }

    /// The notice of a conversation, if Quill learnt from it.
    pub fn notice_for(&self, conv_id: &str) -> Option<&LearnNotice> {
        self.notices.get(conv_id)
    }
}

impl Drop for Learner {
    fn drop(&mut self) {
        self.stop();
    }
}

impl QuillHub {
    /// Hook (service.rs: after the notebook, the preferences or the recording state changed): start, update or
    /// stop the learner to match.
    pub(crate) fn learn_sync(&mut self, cx: &mut Context<Self>) {
        let want = self.nb.clone().filter(|_| self.prefs.enabled && !self.locked && cfg!(not(target_arch = "wasm32"))); // (in a browser nothing learns yet)
        let Some(nb) = want else {
            self.learner.stop();
            self.learner.notices.clear();
            self.learner.elsewhere = None;
            self.pc_pause_index(false);
            return;
        };
        if self.learner.db.as_ref() != Some(&nb.db) {
            self.learner.stop();
            self.learner.notices.clear();
            self.learner.elsewhere = None;
            let shared = Arc::new(Shared { stop: AtomicBool::new(false), recording: AtomicBool::new(self.recording), pc_busy: AtomicBool::new(false), pc_known: AtomicBool::new(false), state: Mutex::new(SharedState::default()) });
            let (tx, mut rx) = unbounded::<LearnMsg>();
            let engine = self.engine.handle();
            let (eng_w, tx_w) = (engine.clone(), tx.clone());
            self.learner.pc_watch = Some(crate::pc_load::Watcher::start(Arc::new(move || eng_w.working()), move |b| {
                let _ = tx_w.unbounded_send(LearnMsg::Pc(b));
            }));
            let (s2, db, writer) = (shared.clone(), nb.db.clone(), nb.writer.clone());
            crate::threads::Builder::new().name("folio-quill-learn".into()).spawn(move || learn_loop(db, writer, engine, s2, tx)).ok();
            let task = cx.spawn(async move |this, cx| {
                while let Some(msg) = rx.next().await {
                    if this.update(cx, |this, cx| this.on_learn_msg(msg, cx)).is_err() {
                        break;
                    }
                }
            });
            self.learner.db = Some(nb.db.clone());
            self.learner.shared = Some(shared);
            self.learner.task = Some(task);
            // The index's vectors wait for the first reading too.
            self.pc_pause_index(true);
        }
        if let Some(s) = &self.learner.shared {
            let was = s.recording.swap(self.recording, Ordering::SeqCst);
            if self.recording && !was {
                s.cancel_running();
            }
            let cfg = learn_config(&self.prefs);
            let mut st = s.lock();
            if st.config.is_some() != cfg.is_some() || (cfg.is_none() && st.why_off.is_empty()) {
                match &cfg {
                    Some(c) => crate::diag::info(
                        "quill: memory: learning enabled",
                        &[("provider", c.kind.id().into()), ("model", crate::diag::text(&c.setup.model)), ("vectors", c.embed.into()), ("chats", c.mem.chats.into()), ("notes", c.mem.pages.into()), ("meetings", c.mem.meetings.into())],
                    ),
                    None => crate::diag::info("quill: memory: learning disabled", &[("reason", crate::diag::text(why_not_learning(&self.prefs)))]),
                }
            }
            st.why_off = if cfg.is_none() { why_not_learning(&self.prefs) } else { "" };
            if cfg.is_none()
                && let Some(c) = st.cancel.take()
            {
                c.cancel();
            }
            // Another model, or another permission: what failed before says nothing of it.
            let same = |a: &LearnConfig, b: &LearnConfig| a.setup.key.id == b.setup.key.id && a.setup.model == b.setup.model && a.setup.cloud == b.setup.cloud;
            if !matches!((&st.config, &cfg), (Some(a), Some(b)) if same(a, b)) {
                self.learner.trouble = None;
                st.fresh = true;
            }
            // A source switched off: what was being read stops being sent (the rest is looked at again).
            if st.config.as_ref().zip(cfg.as_ref()).is_some_and(|(a, b)| a.mem != b.mem)
                && let Some(c) = st.cancel.take()
            {
                c.cancel();
            }
            st.config = cfg;
        }
    }

    /// Learning waits because the computer is busy (a cloud model does not).
    pub(crate) fn learn_paused(&self) -> bool {
        self.learner.pc_busy.is_some() && memory_kind(&self.prefs).is_none_or(is_local)
    }

    /// Hook (service.rs `new_chat` / `open_conv`): the user leaves the conversation on screen; it is learnt at
    /// the next look instead of after 5 minutes.
    pub(crate) fn learn_chat_left(&mut self) {
        let (Some(id), Some(s)) = (self.chat.conv_id.clone(), &self.learner.shared) else { return };
        if self.chat.temporary {
            return;
        }
        let mut st = s.lock();
        st.left.push(id);
        st.wake = true;
    }

    /// Another device changed these pages and conversations: it learns them, this one only if it does not.
    pub(crate) fn learn_elsewhere(&mut self, ids: Vec<String>) {
        if let Some(s) = &self.learner.shared {
            s.lock().elsewhere.extend(ids);
        }
    }

    fn on_learn_msg(&mut self, msg: LearnMsg, cx: &mut Context<Self>) {
        match msg {
            LearnMsg::Busy(b) => {
                if self.learner.busy != b {
                    self.learner.busy = b;
                    cx.emit(super::service::QuillEvent::LearnStatus);
                }
            }
            LearnMsg::Trouble(why) => {
                if self.learner.trouble != why {
                    self.learner.trouble = why;
                    cx.emit(super::service::QuillEvent::LearnStatus);
                }
            }
            LearnMsg::Pc(b) => {
                self.learner.pc_busy = b;
                self.learner.pc_known = true;
                cx.emit(super::service::QuillEvent::LearnStatus);
                if let Some(s) = &self.learner.shared {
                    s.pc_busy.store(b.is_some(), Ordering::SeqCst);
                    s.pc_known.store(true, Ordering::SeqCst);
                    if b.is_some() && memory_kind(&self.prefs).is_none_or(is_local) {
                        s.cancel_running();
                    }
                }
                self.pc_pause_index(b.is_some());
                if b.is_some() {
                    // Give the graphics card's memory back to the other program.
                    let h = self.engine.handle();
                    crate::threads::Builder::new().name("folio-quill-yield".into()).spawn(move || h.unload_when_idle()).ok();
                }
            }
            LearnMsg::Learnt(l) => {
                let n = l.report.learnt();
                crate::diag::info(
                    "quill: memory learned",
                    &[("source", l.kind.id().into()), ("id", crate::diag::text(&l.id)), ("memories", n.into()), ("new", l.report.added.len().into()), ("updated", l.report.updated.len().into()), ("duplicates", l.report.duplicates.into()), ("refused", l.report.refused.into())],
                );
                if n > 0 {
                    let ids: Vec<i64> = l.report.added.iter().chain(l.report.updated.iter()).copied().collect();
                    let on_screen = self.chat.conv_id.as_deref() == Some(l.id.as_str());
                    if l.kind == MemorySourceKind::Chat {
                        let e = self.learner.notices.entry(l.id.clone()).or_insert(LearnNotice { count: 0, message: None, first: None, ids: Vec::new(), epoch: 0 });
                        e.count += n;
                        e.epoch += 1;
                        if e.first.is_none() {
                            e.first = l.first.clone();
                        }
                        e.ids.extend(ids.iter().copied());
                    }
                    // Not from the conversation on screen: say it there anyway, so it is seen when it happens.
                    if !(l.kind == MemorySourceKind::Chat && on_screen) {
                        let from = match l.kind {
                            MemorySourceKind::Chat => tr!("quillset-learn-from-chat"),
                            MemorySourceKind::Page if !l.label.trim().is_empty() => tr!("quillset-learn-from-page", title = l.label.trim()),
                            MemorySourceKind::Page => tr!("quillset-learn-from-note"),
                            MemorySourceKind::Meeting => tr!("quillset-learn-from-meeting"),
                        };
                        let what = tr!("quillset-learn-new-things", count = n);
                        let epoch = self.learner.elsewhere.as_ref().map_or(0, |e| e.epoch) + 1;
                        let message = match &l.first {
                            Some(f) => tr!("quillset-learn-learnt-from-first", what = what.as_str(), from = from.as_str(), first = f.as_str()),
                            None => tr!("quillset-learn-learnt-from", what = what.as_str(), from = from.as_str()),
                        };
                        self.learner.elsewhere = Some(LearnNotice { count: n, message: Some(message), first: l.first.clone(), ids, epoch });
                    }
                }
                if n > 0 {
                    // the mascot is happy (and the corner shows the dot if its chat is closed)
                    self.look_happy(cx);
                }
                self.memory_learnt(&l, cx);
            }
        }
        cx.notify();
    }

    /// The «Quill aprendió N cosas · Ver» line for the conversation on screen (`None` if nothing was learnt
    /// from it). Hook for chat.rs: draw it after the last turn.
    pub(crate) fn render_learn_notice(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.chat.temporary {
            return None;
        }
        let conv = self.chat.conv_id.clone();
        let (key, n, elsewhere) = match conv.as_ref().and_then(|c| self.learner.notice_for(c)) {
            Some(n) => (format!("quill-learn-{}", conv.clone().unwrap_or_default()), n.clone(), false),
            None => ("quill-learn-elsewhere".to_string(), self.learner.elsewhere.clone()?, true),
        };
        Some(self.learn_bar(key, &n, elsewhere, cx))
    }

    /// The «Quill aprendió…» bar: what Quill learnt, and «Ver» (Quill › Memoria with those marked). Also under a
    /// turn that saved, updated or forgot a memory (chat.rs).
    pub(crate) fn learn_bar(&mut self, key: String, n: &LearnNotice, clears_elsewhere: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let what = tr!("quillset-learn-new-things", count = n.count);
        let ids = n.ids.clone();
        let line = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .mx(t.space_1)
            .my(t.space_2)
            .px(t.space_3)
            .py(t.space_2)
            .rounded(t.radius_md)
            .bg(t.accent_faint)
            .border_1()
            .border_color(t.accent_border)
            .text_size(t.text_sm)
            .text_color(t.text)
            .child(Icon::new(IconName::Sparkles).size(t.icon_sm).color(t.accent_text))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(match (&n.message, &n.first) {
                        (Some(m), _) => m.clone(),
                        (None, Some(f)) => tr!("quillset-learn-learnt-first", what = what.as_str(), first = f.as_str()),
                        (None, None) => tr!("quillset-learn-learnt", what = what.as_str()),
                    }),
            )
            .child(Button::new(gpui::SharedString::from(format!("{key}-see")), tr!("quillset-learn-see")).sm().ghost().on_click(cx.listener(move |this, _, _, cx| {
                if clears_elsewhere {
                    this.learner.elsewhere = None;
                }
                this.open_memory_fresh(ids.clone(), cx)
            })));
        slide_in(line, replay_id(key, n.epoch), &t, Edge::Bottom, px(6.), t.motion_slow).into_any_element()
    }
}

fn now_ms() -> i64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn learn_loop(db: PathBuf, writer: WriterHandle, engine: EngineHandle, shared: Arc<Shared>, tx: UnboundedSender<LearnMsg>) {
    let mut timing = Timing::current(false);
    let mut sched = Sched::default();
    // A cloud model failed: nothing is asked of it until then.
    let mut hold: Option<web_time::Instant> = None;
    let send = |m: LearnMsg| {
        let _ = tx.unbounded_send(m);
    };
    // The first look waits a little: the notebook just opened and the index starts too.
    let mut first = true;
    while !shared.stop.load(Ordering::SeqCst) {
        let wait = if first { timing.tick.min(Duration::from_secs(10)) } else { timing.tick };
        first = false;
        let mut waited = Duration::ZERO;
        while waited < wait && !shared.stop.load(Ordering::SeqCst) {
            if std::mem::take(&mut shared.lock().wake) {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
            waited += Duration::from_millis(200);
        }
        if shared.stop.load(Ordering::SeqCst) {
            break;
        }
        let (cfg, left) = {
            let mut st = shared.lock();
            let elsewhere = std::mem::take(&mut st.elsewhere);
            if !elsewhere.is_empty() {
                sched.changed_elsewhere(elsewhere, crate::diag::now_ms(), &timing);
            }
            if std::mem::take(&mut st.fresh) {
                hold = None;
            }
            (st.config.clone(), std::mem::take(&mut st.left))
        };
        let cloud = cfg.as_ref().is_some_and(|c| !is_local(c.kind));
        timing = Timing::current(cloud);
        for c in left {
            sched.leave(c);
        }
        if shared.recording.load(Ordering::SeqCst) {
            crate::diag::debug("quill: memory: not learning now, a meeting is recording", &[]);
            continue;
        }
        if !cloud && !shared.pc_known.load(Ordering::SeqCst) {
            crate::diag::debug("quill: memory: waiting for the first reading of how busy the computer is", &[]);
            continue;
        }
        if !cloud && shared.pc_busy.load(Ordering::SeqCst) {
            crate::diag::debug("quill: memory: not learning now, the computer is busy with something else", &[]);
            continue;
        }
        let Some(cfg) = cfg else {
            crate::diag::debug("quill: memory: not learning, no configuration", &[("reason", crate::diag::text(shared.lock().why_off))]);
            continue;
        };
        if hold.is_some_and(|until| web_time::Instant::now() < until) {
            crate::diag::debug("quill: memory: waiting after a failure of the cloud model", &[]);
            continue;
        }
        // What a cloud model failed with stops everything for a while: the next source would fail too, and may cost.
        let failed = |e: &LlmError| {
            cloud.then(|| {
                send(LearnMsg::Trouble(Some(e.message.clone())));
                web_time::Instant::now() + CLOUD_HOLD
            })
        };
        // Memories from before classes existed (or added by hand): give them a class and a topic, a batch per look,
        // so the profile is right (memory::profile).
        if open_reader(&db).and_then(|s| memory::unclassified(&s)).is_ok_and(|v| !v.is_empty()) {
            let cancel = CancelToken::new();
            shared.lock().cancel = Some(cancel.clone());
            let t_class = web_time::Instant::now();
            match make_provider(&cfg.setup, &engine, &cancel) {
                Ok(p) => {
                    match memory::classify_pending(&WriterAccess(writer.clone()), p.as_ref(), &cancel) {
                        Ok(n) => crate::diag::info("quill: memories classified", &[("n", (n as u64).into()), ("model", crate::diag::text(&cfg.setup.model)), ("ms", crate::diag::since(t_class))]),
                        Err(e) if e.kind == ErrorKind::Cancelled => crate::diag::debug("quill: classifying memories cancelled", &[]),
                        Err(e) => {
                            hold = failed(&e);
                            crate::diag::warn(
                                "quill: classifying memories failed",
                                &[("kind", super::service::error_word(e.kind).into()), ("provider", cfg.kind.id().into()), ("model", crate::diag::text(&cfg.setup.model)), ("message", crate::diag::text(&e.message)), ("detail", e.detail.as_deref().map(crate::diag::text).into()), ("ms", crate::diag::since(t_class))],
                            );
                        }
                    }
                    engine.touch();
                }
                Err(e) => {
                    hold = failed(&e);
                    crate::diag::warn(
                        "quill: classifying memories: could not prepare the model",
                        &[("kind", super::service::error_word(e.kind).into()), ("model", crate::diag::text(&cfg.setup.model)), ("message", crate::diag::text(&e.message)), ("detail", e.detail.as_deref().map(crate::diag::text).into())],
                    );
                }
            }
            shared.lock().cancel = None;
            if hold.is_some_and(|until| web_time::Instant::now() < until) {
                continue;
            }
        }
        let now = now_ms();
        let cands = match open_reader(&db).and_then(|s| scan(&s, now, &timing)) {
            Ok(c) => c,
            Err(e) => {
                crate::diag::warn("quill: memory: could not scan the notebook for sources", &[("error", crate::diag::err(&e))]);
                continue;
            }
        };
        let count = |k: MemorySourceKind| cands.iter().filter(|c| c.kind == k).count();
        let (n_chats, n_pages, n_meetings) = (count(MemorySourceKind::Chat), count(MemorySourceKind::Page), count(MemorySourceKind::Meeting));
        let due = sched.pick(cands, now, &timing, |k| cfg.mem.source_on(k, Some(cfg.kind)));
        crate::diag::debug(
            "quill: memory: review",
            &[
                ("recent_chats", n_chats.into()),
                ("recent_notes", n_pages.into()),
                ("recent_meetings", n_meetings.into()),
                ("due_to_learn", due.len().into()),
                ("chats_switch", cfg.mem.source_on(MemorySourceKind::Chat, Some(cfg.kind)).into()),
                ("notes_switch", cfg.mem.source_on(MemorySourceKind::Page, Some(cfg.kind)).into()),
                ("meetings_switch", cfg.mem.source_on(MemorySourceKind::Meeting, Some(cfg.kind)).into()),
                ("notes_wait_cloud_notice", cfg.mem.needs_warning(MemorySourceKind::Page, Some(cfg.kind)).into()),
            ],
        );
        if due.is_empty() {
            continue;
        }
        let mut left_today = if cloud {
            let today = open_reader(&db).and_then(|s| Ok(s.quill_learnt_since(now - 86_400_000)?)).unwrap_or(CLOUD_PER_DAY);
            CLOUD_PER_DAY.saturating_sub(today)
        } else {
            usize::MAX
        };
        let mut provider: Option<Box<dyn ChatProvider>> = None;
        for c in due.into_iter().take(MAX_PER_LOOK) {
            if left_today == 0 {
                crate::diag::debug("quill: memory: enough for today with a cloud model", &[]);
                break;
            }
            if shared.stop.load(Ordering::SeqCst) || shared.recording.load(Ordering::SeqCst) || (!cloud && shared.pc_busy.load(Ordering::SeqCst)) {
                break;
            }
            // The switches may have changed while the previous source was learnt.
            match shared.lock().config.as_ref() {
                Some(now_cfg) if now_cfg.mem.source_on(c.kind, Some(now_cfg.kind)) && now_cfg.kind == cfg.kind => {}
                _ => {
                    crate::diag::debug("quill: memory: settings changed during the pass, stopping", &[("source", c.kind.id().into())]);
                    break;
                }
            }
            sched.tried(&c);
            let src = match open_reader(&db).and_then(|s| source_for(&s, &c)) {
                Ok(Some(s)) => s,
                Ok(None) => {
                    crate::diag::debug("quill: memory: source has nothing to learn (empty or short)", &[("source", c.kind.id().into()), ("id", crate::diag::text(&c.id))]);
                    continue;
                }
                Err(e) => {
                    crate::diag::warn("quill: memory: could not read a source", &[("source", c.kind.id().into()), ("id", crate::diag::text(&c.id)), ("error", crate::diag::err(&e))]);
                    continue;
                }
            };
            // Before the model: loading Folio's engine to find nothing new costs gigabytes (every start looks at
            // the sources of the last three days). If the check fails, `learn` repeats it and reports the error.
            if open_reader(&db).and_then(|s| memory::already_learnt(&s, &src)).unwrap_or(false) {
                crate::diag::debug("quill: memory: source unchanged, model not needed", &[("source", c.kind.id().into()), ("id", crate::diag::text(&c.id))]);
                continue;
            }
            let cancel = CancelToken::new();
            shared.lock().cancel = Some(cancel.clone());
            send(LearnMsg::Busy(true));
            if provider.is_none() {
                match make_provider(&cfg.setup, &engine, &cancel) {
                    Ok(p) => provider = Some(p),
                    Err(e) => {
                        crate::diag::warn(
                            "quill: memory without a model",
                            &[("kind", super::service::error_word(e.kind).into()), ("provider", cfg.kind.id().into()), ("model", crate::diag::text(&cfg.setup.model)), ("message", crate::diag::text(&e.message)), ("detail", e.detail.as_deref().map(crate::diag::text).into())],
                        );
                        hold = failed(&e);
                        sched.untry(&c);
                        send(LearnMsg::Busy(false));
                        break;
                    }
                }
            }
            let Some(p) = provider.as_deref() else { break };
            // (vectors are made on this computer: not while it is busy, words are enough)
            let embedder = if cfg.embed && !shared.pc_busy.load(Ordering::SeqCst) { engine.embedder() } else { None };
            let t_pass = web_time::Instant::now();
            let res = memory::learn(&WriterAccess(writer.clone()), p, embedder.as_deref(), &src, &cancel);
            shared.lock().cancel = None;
            send(LearnMsg::Busy(false));
            engine.touch();
            match res {
                Ok(report) => {
                    left_today = left_today.saturating_sub(1);
                    send(LearnMsg::Trouble(None));
                    if report.learnt() > 0 {
                        let first = report.added.first().or(report.updated.first()).copied();
                        let first = first.and_then(|id| open_reader(&db).ok()?.quill_memory(id).ok().flatten()).map(|m| m.text);
                        send(LearnMsg::Learnt(Learnt { kind: c.kind, id: c.id.clone(), label: c.label.clone(), report, first }));
                    }
                }
                Err(e) if e.kind == ErrorKind::Cancelled => {
                    crate::diag::debug("quill: memory: pass cancelled, will repeat later", &[("source", c.kind.id().into()), ("id", crate::diag::text(&c.id)), ("ms", crate::diag::since(t_pass))]);
                    sched.untry(&c);
                    break;
                }
                Err(e) => {
                    crate::diag::warn(
                        "quill: memory failed",
                        &[
                            ("source", c.kind.id().into()),
                            ("id", crate::diag::text(&c.id)),
                            ("kind", super::service::error_word(e.kind).into()),
                            ("provider", cfg.kind.id().into()),
                            ("model", crate::diag::text(&cfg.setup.model)),
                            ("text_chars", src.text.chars().count().into()),
                            ("message", crate::diag::text(&e.message)),
                            ("detail", e.detail.as_deref().map(crate::diag::text).into()),
                            ("ms", crate::diag::since(t_pass)),
                        ],
                    );
                    // What this very text caused (too long, refused) says nothing of the next one; the rest does.
                    if cloud && !matches!(e.kind, ErrorKind::ContextTooLong | ErrorKind::BadRequest) {
                        hold = failed(&e);
                        sched.untry(&c);
                        break;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(kind: MemorySourceKind, id: &str, stamp: i64) -> Candidate {
        Candidate { kind, id: id.into(), label: String::new(), stamp, page: None }
    }

    #[test]
    fn waits_per_source() {
        let t = Timing::NORMAL;
        let now = 1_000_000_000_000;
        let min = 60_000;
        assert!(!is_due(MemorySourceKind::Chat, now - 4 * min, now, false, &t));
        assert!(is_due(MemorySourceKind::Chat, now - 5 * min, now, false, &t));
        assert!(is_due(MemorySourceKind::Chat, now - 10_000, now, true, &t), "a chat the user left is learnt at once");
        assert!(!is_due(MemorySourceKind::Page, now - 9 * min, now, false, &t));
        assert!(is_due(MemorySourceKind::Page, now - 10 * min, now, false, &t));
        assert!(!is_due(MemorySourceKind::Page, now - 10_000, now, true, &t), "leaving only concerns chats");
        assert!(!is_due(MemorySourceKind::Meeting, now - min, now, false, &t));
        assert!(is_due(MemorySourceKind::Meeting, now - 2 * min, now, false, &t));
        assert!(!is_due(MemorySourceKind::Page, now - 4 * 86_400_000, now, false, &t), "older than the look-back");
    }

    #[test]
    fn each_change_is_tried_once() {
        let t = Timing::NORMAL;
        let now = 1_000_000_000_000;
        let mut s = Sched::default();
        let old = now - 20 * 60_000;
        let cands = vec![cand(MemorySourceKind::Page, "b", old + 1), cand(MemorySourceKind::Page, "a", old), cand(MemorySourceKind::Chat, "c", now - 1000)];
        let p = s.pick(cands.clone(), now, &t, |_| true);
        assert_eq!(p.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["a", "b"], "oldest first; the fresh chat waits");
        s.tried(&p[0]);
        assert_eq!(s.pick(cands.clone(), now, &t, |_| true).len(), 1);
        // a new edit of «a» makes it due again (once quiet)
        let edited = vec![cand(MemorySourceKind::Page, "a", old + 5)];
        assert_eq!(s.pick(edited, now, &t, |_| true).len(), 1);
        // leaving the chat
        s.leave("c".into());
        assert_eq!(s.pick(cands.clone(), now, &t, |_| true).iter().filter(|c| c.id == "c").count(), 1);
        let c = cands[2].clone();
        s.tried(&c);
        assert!(s.pick(vec![c.clone()], now, &t, |_| true).is_empty());
        s.untry(&c);
        // switched off
        assert!(s.pick(cands, now, &t, |k| k != MemorySourceKind::Page).iter().all(|c| c.kind != MemorySourceKind::Page));
    }

    #[test]
    fn switches_and_cloud_providers() {
        let mut m = MemoryPrefs::default();
        let local = Some(ProviderKind::Ollama);
        let cloud = Some(ProviderKind::OpenAi);
        // on this computer: everything on by default
        for k in [MemorySourceKind::Chat, MemorySourceKind::Page, MemorySourceKind::Meeting] {
            assert!(m.source_on(k, local));
        }
        // a cloud provider: nothing until each source is accepted
        assert!(!m.source_on(MemorySourceKind::Chat, cloud) && m.sources(ProviderKind::OpenAi).next().is_none());
        assert!(!m.source_on(MemorySourceKind::Page, cloud) && m.needs_warning(MemorySourceKind::Page, cloud));
        assert!(!m.source_on(MemorySourceKind::Meeting, cloud));
        m.set(MemorySourceKind::Page, true, cloud);
        assert!(m.source_on(MemorySourceKind::Page, cloud) && !m.source_on(MemorySourceKind::Chat, cloud));
        assert_eq!(m.sources(ProviderKind::OpenAi).collect::<Vec<_>>(), vec![MemorySourceKind::Page]);
        assert!(!m.source_on(MemorySourceKind::Page, Some(ProviderKind::Anthropic)), "accepted per provider");
        assert!(!m.source_on(MemorySourceKind::Meeting, cloud));
        m.set(MemorySourceKind::Page, false, cloud);
        assert!(!m.source_on(MemorySourceKind::Page, cloud) && !m.source_on(MemorySourceKind::Page, local));
        assert!(m.cloud_pages.is_empty());
        assert!(!m.source_on(MemorySourceKind::Chat, None), "no model, nothing learnt");
        let back = MemoryPrefs::from_json(Some(&m.to_json()));
        assert_eq!(back, m);
        assert_eq!(MemoryPrefs::from_json(None), MemoryPrefs::default());
    }

    #[test]
    fn a_cloud_model_learns_only_when_accepted_here() {
        let mut p = QuillPrefs { enabled: true, ..Default::default() };
        p.connections.push(super::super::prefs::Connection { id: "m".into(), kind: ProviderKind::Mistral, name: String::new(), region: None, url: String::new(), models: vec!["small".into()], legacy_key: false });
        assert!(p.set_active("m", "small"));
        p.tasks.insert(super::super::prefs::Task::Memory, super::super::prefs::TaskChoice::Off);
        assert!(learn_config(&p).is_none(), "the chat being in the cloud is not enough");
        assert!(p.set_task(super::super::prefs::Task::Memory, super::super::prefs::TaskChoice::Use(super::super::prefs::Active { connection: "m".into(), model: "small".into() })));
        assert_eq!(memory_kind(&p), Some(ProviderKind::Mistral));
        assert!(learn_config(&p).is_none() && why_not_learning(&p).contains("not accepted"));
        p.consent.push(ProviderKind::Mistral.id().into());
        assert!(learn_config(&p).is_none(), "asking it questions is not letting it learn");
        p.memory.set(MemorySourceKind::Chat, true, Some(ProviderKind::Mistral));
        assert_eq!(learn_config(&p).map(|c| c.kind), Some(ProviderKind::Mistral));
        p.memory.withdraw(ProviderKind::Mistral);
        assert!(learn_config(&p).is_none(), "the permission was withdrawn");
    }

    #[test]
    fn chats_as_the_model_reads_them() {
        let msg = |role: &str, text: &str, provider: Option<&str>| folio_store::QuillMessage {
            id: 0,
            conversation_id: "c".into(),
            seq: 0,
            role: role.into(),
            text: text.into(),
            citations: Value::Null,
            egress: None,
            provider: provider.map(str::to_string),
            model: None,
            status: folio_store::QUILL_MSG_DONE.into(),
            created_at: 0,
            extra: Default::default(),
        };
        let msgs = vec![msg("user", "¿Quién lleva Faro?", None), msg("assistant", "Lucía.", Some("ollama"))];
        assert_eq!(chat_text(&msgs).as_deref(), Some("User: ¿Quién lleva Faro?\nQuill: Lucía.\n"));
        let mut g = msgs.clone();
        g[1].extra.insert("acts".into(), serde_json::json!({"web": {"grounded": true}}));
        let text = chat_text(&g).unwrap_or_default();
        assert!(!text.contains(g[1].text.trim()) && !text.contains(g[0].text.trim()), "a grounded answer and its question are not learnt");
    }

    #[test]
    fn the_stand_in_extracts_sentences() {
        let msgs = folio_quill::memory::extraction_messages("User: Lucía lleva el proyecto Faro.\nQuill: Apuntado.\n- Prefiero reuniones antes de las 11.\ncorto", MemorySourceKind::Chat, &[]);
        let raw = FakeExtractor::answer_for(&msgs[1].content);
        let ops = folio_quill::memory::parse_ops(&raw, &[]);
        assert_eq!(
            ops,
            vec![
                folio_quill::memory::MemoryOp::Add { text: "Lucía lleva el proyecto Faro.".into() },
                folio_quill::memory::MemoryOp::Add { text: "Prefiero reuniones antes de las 11.".into() },
            ]
        );
    }
}
