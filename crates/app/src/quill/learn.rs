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
//! All that was never learnt is, however old (owner, 2026-12-30: a notebook just imported keeps its dates), and what
//! changed since: newest first, a few per look. Nothing runs while a meeting records, with Quill off, without
//! a model, or while the computer is busy with something else (`crate::pc_load`: a game, a render, a program at full
//! screen…): then the pass in progress is cancelled (it is repeated later), Folio's engine lets go of the graphics
//! card, and learning goes on once the computer has been calm for a while. Per-source switches live in Quill's preferences ([`MemoryPrefs`]); the user accepts,
//! per notebook, source and provider, before anything is sent to a cloud one.
//!
//! **With a cloud model** (owner, 2026-12-29: «hay PCs que no pueden, que la memoria pueda funcionar también en la
//! nube»; chosen for Memory in «Qué usa cada cosa», never by following the chat) every request costs money and none
//! of them loads the computer. So it does not wait for a busy computer, learns at most what the user says in a day
//! (`MemoryPrefs::cloud_per_day`; no limit as it comes), and after a failure (no credit, no network, a bad key…) it says why and waits [`CLOUD_HOLD`].
//!
//! Nothing with notebook text is logged: only counts, sizes, ids and source kinds. The log says why a look learnt
//! nothing (switch off, no model, nothing due) at `debug`, and why a pass failed (with the provider's detail).
//!
//! Debug-only test hook: `FOLIO_QUILL_LEARN_FAST=1` shortens the waits to seconds (chat 5 s, note 10 s,
//! meeting 2 s, a look every 2 s). With `FOLIO_QUILL_FAKE` the model is a deterministic stand-in
//! ([`FakeExtractor`]) that turns each sentence of the text into a memory; `FOLIO_QUILL_FAKE_LEARN_MS` sets how long
//! each of its answers takes (300 ms by default; cancelling cuts it short).

use folio_i18n::tr;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use web_time::Duration;

use anyhow::anyhow;
use folio_llm::{CancelToken, ChatDone, ChatEvent, ChatProvider, ChatRequest, Egress, ErrorKind, LlmError, ProviderKind, Role};
use folio_quill::learning::{CLOUD_HOLD, MAX_PER_LOOK, Sched, Timing, left_today, scan, source_for, stops_all};
pub use folio_quill::learning::{MemoryPrefs, SOURCES, is_local, meeting_finished};
use folio_quill::memory::{self, LearnReport, MemorySourceKind, StoreAccess};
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
const IN_PAGE: bool = cfg!(target_arch = "wasm32");

/// The waits for the model in use: with a cloud one ([`Timing::CLOUD`]), or on this computer.
fn timing_of(cloud: bool) -> Timing {
    if super::service::debug_env("FOLIO_QUILL_LEARN_FAST").is_some_and(|v| v.trim() != "0") {
        Timing::FAST
    } else if cloud {
        Timing::CLOUD
    } else {
        Timing::NORMAL
    }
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
        folio_llm::now(self.chat_later(req, cancel, on_event))
    }
    fn chat_later<'a>(&'a self, req: &'a ChatRequest, cancel: &'a CancelToken, on_event: &'a mut dyn FnMut(ChatEvent)) -> folio_llm::Later<'a, ChatDone> {
        Box::pin(async move {
            // `FOLIO_QUILL_FAKE_LEARN_MS` (debug): a slower pass, to see «aprendiendo» and cancel one halfway.
            let ms = super::service::debug_env("FOLIO_QUILL_FAKE_LEARN_MS").and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(300);
            let t0 = web_time::Instant::now();
            while t0.elapsed() < Duration::from_millis(ms) && !cancel.is_cancelled() {
                crate::threads::pause(Duration::from_millis(50)).await;
            }
            if cancel.is_cancelled() {
                return Err(LlmError::cancelled());
            }
            let user = req.messages.iter().rev().find(|m| m.role == Role::User).map(|m| m.content.as_str()).unwrap_or("");
            on_event(ChatEvent::Token(Self::answer_for(user)));
            Ok(ChatDone::default())
        })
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
        let want = self.nb.clone().filter(|_| self.prefs.enabled && !self.locked);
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
            let shared = Arc::new(Shared { stop: AtomicBool::new(false), recording: AtomicBool::new(self.recording), pc_busy: AtomicBool::new(false), pc_known: AtomicBool::new(IN_PAGE), state: Mutex::new(SharedState::default()) });
            let (tx, mut rx) = unbounded::<LearnMsg>();
            let engine = self.engine.handle();
            let (eng_w, tx_w) = (engine.clone(), tx.clone());
            // (a page cannot know how busy the computer is, nor makes vectors)
            self.learner.pc_known = IN_PAGE;
            self.learner.pc_watch = (!IN_PAGE).then(|| crate::pc_load::Watcher::start(Arc::new(move || eng_w.working()), move |b| {
                let _ = tx_w.unbounded_send(LearnMsg::Pc(b));
            }));
            let (s2, db, writer) = (shared.clone(), nb.db.clone(), nb.writer.clone());
            crate::threads::job("folio-quill-learn", move || learn_loop(db, writer, engine, s2, tx));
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
            self.pc_pause_index(!IN_PAGE);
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

async fn learn_loop(db: PathBuf, writer: WriterHandle, engine: EngineHandle, shared: Arc<Shared>, tx: UnboundedSender<LearnMsg>) {
    let mut timing = timing_of(false);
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
            crate::threads::pause(Duration::from_millis(200)).await;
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
        timing = timing_of(cloud);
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
                    match memory::classify_pending_later(&WriterAccess(writer.clone()), p.as_ref(), &cancel).await {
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
        let cands = match open_reader(&db).and_then(|s| scan(&s)) {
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
                ("chats", n_chats.into()),
                ("notes", n_pages.into()),
                ("meetings", n_meetings.into()),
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
        let mut left = if cloud { open_reader(&db).map_or(0, |s| left_today(&s, now, cfg.mem.cloud_per_day)) } else { usize::MAX };
        let mut provider: Option<Box<dyn ChatProvider>> = None;
        let mut asked = 0;
        for c in due {
            if asked == MAX_PER_LOOK {
                break;
            }
            if left == 0 {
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
            // the sources changed about when they were learnt). If the check fails, `learn` repeats it and reports the error.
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
            asked += 1;
            let t_pass = web_time::Instant::now();
            let res = memory::learn_later(&WriterAccess(writer.clone()), p, embedder.as_deref(), &src, &cancel).await;
            shared.lock().cancel = None;
            send(LearnMsg::Busy(false));
            engine.touch();
            match res {
                Ok(report) => {
                    left = left.saturating_sub(1);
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
                    if cloud && stops_all(&e) {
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
