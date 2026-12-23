//! Quill on the meeting screen (owner, 2026-12-15: «Quill no está nada integrado con las reuniones»):
//!
//! - the summary and the speakers' names: [`QuillHub::summarize_meeting`] reads the stored `meeting_note` block
//!   (through the writer, after what is queued), runs `folio_quill::meeting_ai::summarize` with the configured
//!   provider on a thread of its own and hands the result to the app (`QuillEvent::MeetingSummary`), which writes
//!   only the summary keys into the block as it is then ([`FolioApp::quill_meeting_written`]);
//! - when: on its own right after a recording is stored only with a provider that runs on this computer; with a
//!   cloud provider only when the user presses a button (and its consent, like a question);
//! - «Al resumir» retention: the audio goes once the summary is written;
//! - the questions «sobre esta reunión» are ordinary questions of the panel's conversation with the meeting's
//!   page as context, shown in «Quill en la esquina» ([`FolioApp::quill_ask_meeting`]).

use web_time::Duration;

use folio_core::Block;
use folio_i18n::tr;
use folio_llm::{CancelToken, ChatDone, ChatEvent, ChatProvider, ChatRequest, Egress, ErrorKind, LlmError, ProviderKind};
use folio_quill::OpenPage;
use folio_quill::meeting_ai::{self, MeetingInput, SummaryOut};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{AppContext as _, Context, Task};

use super::backend::{self, ProviderSetup};
use super::prefs::Task as QTask;
use super::service::{AfterConsent, QuillEvent, QuillHub, Surface, needs_consent};
use crate::app::FolioApp;
use crate::clock::Clock;
use crate::meeting::{self, Meeting, SpeakerHint, Summary, SummaryBy};
use crate::screens::MainView;

/// How a meeting's summary is going (what the meeting screen shows).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeetJobView {
    /// `done` of `total` parts read (`total` 0: not started yet).
    Running { done: usize, total: usize },
    Failed(String),
}

pub(crate) struct MeetJob {
    pub view: MeetJobView,
    cancel: CancelToken,
    _task: Option<Task<()>>,
}

enum Msg {
    Progress(usize, usize),
    Done(SummaryOut, Egress),
    Failed(LlmError),
}

/// Room left for the model's answer (tokens) when the transcript is cut into parts.
const ANSWER_ROOM: usize = 2048;

/// What a job on a meeting writes: the summary and the speakers' names together (MeetingSummary and MeetingNames
/// use the same model), only the summary, or only the names (`QTask::MeetingNames`, «Pedir nombres a Quill»).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeetPart {
    All,
    Summary,
    Names,
}

impl MeetPart {
    fn task(self) -> QTask {
        match self {
            MeetPart::Names => QTask::MeetingNames,
            _ => QTask::MeetingSummary,
        }
    }
    /// The key of its job in `meet_jobs` (a names job runs beside a summary one).
    fn key(self, block_id: &str) -> String {
        match self {
            MeetPart::Names => format!("names:{block_id}"),
            _ => block_id.to_string(),
        }
    }
}

/// Said where a task's button is when Ajustes switched it off.
pub const TASK_OFF: &str = "Desactivado en Ajustes › Quill";

/// [`TASK_OFF`] in the interface language (what is shown on screen).
pub fn task_off() -> &'static str {
    folio_i18n::tr_static!("quillset-meet-task-off")
}

impl QuillHub {
    /// The meeting `block_id`'s summary being written, or why it failed.
    pub fn meeting_job(&self, block_id: &str) -> Option<MeetJobView> {
        self.meet_jobs.get(block_id).map(|j| j.view.clone())
    }

    /// The speakers' names of meeting `block_id` being looked for on their own.
    pub fn names_job(&self, block_id: &str) -> Option<MeetJobView> {
        self.meet_jobs.get(&MeetPart::Names.key(block_id)).map(|j| j.view.clone())
    }

    /// Quill can work on a meeting now: a notebook open and unlocked, Quill on and with a provider.
    pub fn meeting_ready(&self) -> bool {
        self.nb.is_some() && !self.locked && self.prefs.configured()
    }

    /// Who the transcript would be sent to for `task`, when its provider is not on this computer (`None`: local
    /// or switched off).
    pub fn meeting_cloud(&self, task: QTask) -> Option<String> {
        let kind = super::learn::task_kind(&self.prefs, task)?;
        if !needs_consent(kind) {
            return None;
        }
        let setup = ProviderSetup::for_task(&self.prefs, task)?;
        let url = if setup.kind == ProviderKind::Fake { String::new() } else { setup.base_url };
        Some(who_wrote(kind, &Egress::Cloud { provider: kind }, &url))
    }

    /// `task` is switched off in Ajustes › Quill (Quill itself on and configured).
    pub fn task_off(&self, task: QTask) -> bool {
        self.prefs.configured() && ProviderSetup::for_task(&self.prefs, task).is_none()
    }

    /// Quill writes the summary of meetings on its own (right after a recording is stored): only when the model of
    /// «Resumen de reuniones» is on this computer. A transcript never goes to the cloud without the user pressing a
    /// button.
    pub fn meeting_auto(&self) -> bool {
        self.meeting_ready() && super::learn::task_kind(&self.prefs, QTask::MeetingSummary).is_some_and(super::learn::is_local)
    }

    /// Stop every summary being written (the notebook closed or was locked).
    pub(crate) fn meet_cancel_all(&mut self) {
        for (_, j) in self.meet_jobs.drain() {
            j.cancel.cancel();
        }
    }

    /// Write (or write again) the summary of the meeting `block_id` of page `page_id` (`title`: the page's, used
    /// when the meeting has none of its own), with the model of «Resumen de reuniones»; the speakers' names go with
    /// it when «Nombres de hablantes» uses the same model, otherwise they are looked for with theirs (only when that
    /// needs no question: on this computer, or a provider already allowed). With no provider the set-up opens; a
    /// cloud provider asks its consent first. Returns whether it started.
    pub fn summarize_meeting(&mut self, page_id: String, block_id: String, title: String, cx: &mut Context<Self>) -> bool {
        let same = self.names_with_summary();
        let part = if same { MeetPart::All } else { MeetPart::Summary };
        let started = self.meeting_job_start(page_id.clone(), block_id.clone(), title.clone(), part, cx);
        if started && !same && self.names_need_no_question() {
            self.meeting_job_start(page_id, block_id, title, MeetPart::Names, cx);
        }
        started
    }

    /// «Pedir nombres a Quill»: only the speakers' names, with the model of «Nombres de hablantes».
    pub fn name_speakers(&mut self, page_id: String, block_id: String, title: String, cx: &mut Context<Self>) -> bool {
        self.meeting_job_start(page_id, block_id, title, MeetPart::Names, cx)
    }

    /// The summary and the names use the same connection and model (one request does both).
    pub(crate) fn names_with_summary(&self) -> bool {
        match (self.prefs.task_target(QTask::MeetingSummary), self.prefs.task_target(QTask::MeetingNames)) {
            (Some((a, m)), Some((b, n))) => a.id == b.id && m == n,
            _ => false,
        }
    }

    fn names_need_no_question(&self) -> bool {
        super::learn::task_kind(&self.prefs, QTask::MeetingNames).is_some_and(|k| !needs_consent(k) || self.prefs.has_consent(k))
    }

    pub(crate) fn meeting_job_start(&mut self, page_id: String, block_id: String, title: String, part: MeetPart, cx: &mut Context<Self>) -> bool {
        let Some(nb) = self.nb.clone() else { return false };
        if self.locked {
            return false;
        }
        let key = part.key(&block_id);
        if self.meet_jobs.get(&key).is_some_and(|j| matches!(j.view, MeetJobView::Running { .. })) {
            return false;
        }
        if !self.prefs.configured() {
            crate::diag::info("quill: meeting: not summarizing, Quill has no provider (opening settings)", &[("part", part.task().id().into())]);
            self.open_setup(None, cx);
            return false;
        }
        let task = part.task();
        let (Some(kind), Some(setup)) = (super::learn::task_kind(&self.prefs, task), ProviderSetup::for_task(&self.prefs, task)) else {
            crate::diag::info("quill: meeting: task is disabled or has no model", &[("part", task.id().into())]);
            cx.emit(QuillEvent::Toast { message: tr!("quillset-service-task-off", task = task.label()), error: false });
            return false;
        };
        if needs_consent(kind) && !self.prefs.has_consent(kind) {
            crate::diag::info("quill: meeting: asking for consent before sending to the cloud", &[("provider", kind.id().into()), ("part", task.id().into())]);
            let url = (setup.kind != ProviderKind::Fake).then(|| setup.base_url.clone());
            self.ask_consent_to(kind, url, AfterConsent::Summarize { page_id, block_id, title, names: part == MeetPart::Names }, cx);
            return false;
        }
        let cancel = CancelToken::new();
        let (tx, mut rx) = unbounded::<Msg>();
        let engine = self.engine.handle();
        let (c2, p2, b2, t2) = (cancel.clone(), page_id.clone(), block_id.clone(), title.clone());
        let url = setup.base_url.clone();
        let (model_log, task_id) = (setup.model.clone(), task.id());
        let model_start = model_log.clone();
        crate::threads::Builder::new()
            .name("folio-quill-meeting".into())
            .spawn(move || {
                let t0 = web_time::Instant::now();
                let r = run(&nb.writer, &p2, &b2, &t2, &setup, &engine, &c2, &tx);
                match &r {
                    Ok((out, egress)) => crate::diag::info(
                        "quill: meeting: finished",
                        &[("part", task_id.into()), ("block", crate::diag::text(&b2)), ("provider", setup.kind.id().into()), ("model", crate::diag::text(&model_log)), ("left_device", egress.left_machine().into()), ("points", out.key_points.len().into()), ("decisions", out.decisions.len().into()), ("actions", out.actions.len().into()), ("speakers", out.speakers.len().into()), ("ms", crate::diag::since(t0))],
                    ),
                    Err(e) if e.kind == ErrorKind::Cancelled => crate::diag::info("quill: meeting: cancelled", &[("part", task_id.into()), ("block", crate::diag::text(&b2)), ("ms", crate::diag::since(t0))]),
                    Err(e) => crate::diag::warn(
                        "quill: meeting: failed",
                        &[
                            ("part", task_id.into()),
                            ("block", crate::diag::text(&b2)),
                            ("page", crate::diag::text(&p2)),
                            ("kind", super::service::error_word(e.kind).into()),
                            ("provider", setup.kind.id().into()),
                            ("model", crate::diag::text(&model_log)),
                            ("message", crate::diag::text(&e.message)),
                            ("detail", e.detail.as_deref().map(crate::diag::text).into()),
                            ("ms", crate::diag::since(t0)),
                        ],
                    ),
                }
                let _ = tx.unbounded_send(match r {
                    Ok((out, egress)) => Msg::Done(out, egress),
                    Err(e) => Msg::Failed(e),
                });
            })
            .ok();
        crate::diag::info("quill: meeting: starting", &[("provider", kind.id().into()), ("part", task_id.into()), ("page", crate::diag::text(&page_id)), ("block", crate::diag::text(&block_id)), ("model", crate::diag::text(&model_start))]);
        let (p3, b3) = (page_id.clone(), block_id.clone());
        let task = cx.spawn(async move |this, cx| {
            while let Some(msg) = rx.next().await {
                let go_on = this.update(cx, |this, cx| this.on_meeting_msg(&p3, &b3, part, kind, &url, msg, cx)).unwrap_or(false);
                if !go_on {
                    break;
                }
            }
        });
        self.meet_jobs.insert(key, MeetJob { view: MeetJobView::Running { done: 0, total: 0 }, cancel, _task: Some(task) });
        cx.notify();
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn on_meeting_msg(&mut self, page_id: &str, block_id: &str, part: MeetPart, kind: ProviderKind, url: &str, msg: Msg, cx: &mut Context<Self>) -> bool {
        let key = part.key(block_id);
        // a job that was cancelled (or replaced) says nothing more
        let Some(job) = self.meet_jobs.get_mut(&key) else { return false };
        if job.cancel.is_cancelled() {
            return false;
        }
        match msg {
            Msg::Progress(done, total) => {
                job.view = MeetJobView::Running { done, total };
                cx.notify();
                true
            }
            Msg::Done(out, egress) => {
                self.meet_jobs.remove(&key);
                let by = SummaryBy { provider: kind.id().to_string(), label: who_wrote(kind, &egress, url), local: !egress.left_machine(), at_ms: Clock::now().now_ms };
                cx.emit(QuillEvent::MeetingSummary { page_id: page_id.to_string(), block_id: block_id.to_string(), out, by, part });
                self.look_happy(cx);
                cx.notify();
                false
            }
            Msg::Failed(e) => {
                if e.kind == ErrorKind::Cancelled || part == MeetPart::Names {
                    self.meet_jobs.remove(&key);
                    if e.kind != ErrorKind::Cancelled {
                        crate::diag::debug("quill: meeting: reporting the speaker names failure", &[("kind", super::service::error_word(e.kind).into())]);
                        cx.emit(QuillEvent::Toast { message: tr!("quillset-meet-names-failed", reason = if e.message.trim().is_empty() { tr!("quillset-meet-provider-error") } else { e.message.trim().to_string() }), error: true });
                    }
                } else {
                    crate::diag::debug("quill: meeting: showing the summary failure", &[("kind", super::service::error_word(e.kind).into())]);
                    job.view = MeetJobView::Failed(if e.message.trim().is_empty() { tr!("quillset-meet-summary-failed") } else { e.message.clone() });
                }
                cx.notify();
                false
            }
        }
    }
}

/// The job's thread: read the meeting, build the provider, summarise.
#[allow(clippy::too_many_arguments)]
fn run(
    writer: &crate::writer::WriterHandle,
    page_id: &str,
    block_id: &str,
    page_title: &str,
    setup: &ProviderSetup,
    engine: &super::engine_glue::EngineHandle,
    cancel: &CancelToken,
    tx: &UnboundedSender<Msg>,
) -> Result<(SummaryOut, Egress), LlmError> {
    let input = read_input(writer, page_id, block_id, page_title)?;
    crate::diag::debug("quill: meeting: read from the notebook", &[("block", crate::diag::text(block_id)), ("lines", input.lines.len().into()), ("attendees", input.attendees.len().into()), ("bookmarks", input.bookmarks.len().into()), ("notes_chars", input.prep_notes.chars().count().into())]);
    if input.lines.is_empty() {
        return Err(LlmError::new(ErrorKind::Server, tr!("quillset-meet-no-transcript")));
    }
    let provider: Box<dyn ChatProvider> = if setup.kind == ProviderKind::Fake {
        if !super::service::fake_mode() {
            return Err(LlmError::new(ErrorKind::ModelNotFound, tr!("quillset-service-no-provider")));
        }
        Box::new(Canned { kind: backend::fake_as().unwrap_or(ProviderKind::Fake), answer: meeting_ai::canned_answer(&input), fail: setup.model.starts_with("fake-error") })
    } else {
        backend::make_provider(setup, engine, cancel, &mut |_| {})?
    };
    let egress = provider.egress();
    let chars = backend::context_tokens(setup).saturating_sub(ANSWER_ROOM).max(1024) * 3;
    let out = meeting_ai::summarize(provider.as_ref(), &input, chars, cancel, &mut |done, total| {
        let _ = tx.unbounded_send(Msg::Progress(done, total));
    })?;
    Ok((out, egress))
}

/// The meeting as Quill reads it, from the block as stored after everything queued so far.
fn read_input(writer: &crate::writer::WriterHandle, page_id: &str, block_id: &str, page_title: &str) -> Result<MeetingInput, LlmError> {
    let (p, b) = (page_id.to_string(), block_id.to_string());
    let rx = writer.run_job("quill-meeting-read", move |s| {
        let Some(block) = s.load_blocks(&p)?.into_iter().find(|x| x.id == b) else { return Ok(None) };
        let Some(m) = Meeting::from_block(&block) else { return Ok(None) };
        let people = m.external.as_ref().map(|e| crate::cal_meet::attendees(s, e)).unwrap_or_default();
        Ok(Some((m, people)))
    });
    match rx.recv_timeout(Duration::from_secs(30)) {
        Ok(Ok(Some((m, people)))) => Ok(input_for(&m, page_title, people, Clock::now())),
        Ok(Ok(None)) => {
            crate::diag::info("quill: meeting is no longer in the notebook (or is not a meeting)", &[("phase", "read_meeting".into())]);
            Err(LlmError::new(ErrorKind::Server, tr!("quillset-meet-gone")))
        }
        Ok(Err(e)) => {
            crate::diag::warn("quill: could not read the meeting from the notebook", &[("phase", "read_meeting".into()), ("error", crate::diag::err(&e))]);
            Err(LlmError::new(ErrorKind::Server, tr!("quillset-meet-read-failed")))
        }
        Err(e) => {
            crate::diag::warn("quill: notebook did not answer in time reading the meeting", &[("phase", "read_meeting".into()), ("wait_s", 30u64.into()), ("error", crate::diag::err(&e))]);
            Err(LlmError::new(ErrorKind::Server, tr!("quillset-meet-timeout")))
        }
    }
}

/// What Quill reads of a meeting: title, when, the turns, the notes prepared, the bookmarks, the event's guests.
pub fn input_for(m: &Meeting, page_title: &str, attendees: Vec<String>, clock: Clock) -> MeetingInput {
    let title = m.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| page_title.trim().to_string());
    let when = m
        .started_at_ms
        .map(|ms| {
            let local = ms + clock.offset_ms;
            let day = local.div_euclid(crate::clock::DAY_MS);
            let mins = local.rem_euclid(crate::clock::DAY_MS) / 60_000;
            // for the model: English, like the rest of the prompt
            format!("{} at {:02}:{:02}", folio_quill::chunk::day_en(day), mins / 60, mins % 60)
        })
        .unwrap_or_default();
    MeetingInput {
        title,
        when,
        lines: m.segments.iter().filter(|s| !s.text.trim().is_empty()).map(|s| meeting_ai::Line { start_ms: s.start_ms.unwrap_or(0), speaker: s.speaker.clone(), text: s.text.clone() }).collect(),
        attendees,
        prep_notes: m.prep_notes.clone().unwrap_or_default(),
        bookmarks: m.bookmarks.iter().map(|b| (b.at_ms, bookmark_kind_en(b.kind).to_string(), b.label.clone())).collect(),
        today: clock.today_iso(),
    }
}

/// A bookmark's type as the model reads it (English, like the prompt).
fn bookmark_kind_en(k: crate::meeting::BookmarkType) -> &'static str {
    use crate::meeting::BookmarkType as B;
    match k {
        B::Important => "Important",
        B::Decision => "Decision",
        B::ActionItem => "Action item",
        B::Question => "Question",
        B::Note => "Note",
    }
}

/// «Motor de Folio», «Ollama», «Mistral AI (UE)», «GitHub Copilot (empresa.ghe.com)», «proxy.empresa.com».
pub fn who_wrote(kind: ProviderKind, egress: &Egress, base_url: &str) -> String {
    match egress {
        Egress::Local => match kind {
            ProviderKind::Embedded => tr!("quillset-provider-folio-engine"),
            ProviderKind::Fake => tr!("quillset-provider-fake"),
            k => k.label().to_string(),
        },
        Egress::Network { host } => format!("{} ({host})", kind.label()),
        Egress::Cloud { provider } => {
            if *provider == ProviderKind::Copilot {
                let host = super::prefs::host_of(base_url);
                return if host.ends_with(".ghe.com") { format!("{} ({host})", provider.label()) } else { provider.label().to_string() };
            }
            let (region, via) = super::service::endpoint_of(*provider, base_url);
            super::chat::cloud_who(*provider, &super::chat::Place { region, via })
        }
    }
}

/// The summary as the block keeps it, and the guesses for generic speakers still in the transcript.
pub fn summary_of(out: &SummaryOut) -> Summary {
    Summary {
        narrative: out.narrative.trim().to_string(),
        key_points: out.key_points.iter().map(|k| k.trim().to_string()).filter(|k| !k.is_empty()).collect(),
        decisions: out.decisions.iter().filter(|d| !d.text.trim().is_empty()).map(|d| meeting::Decision { text: d.text.trim().to_string(), at_ms: d.at_ms }).collect(),
        actions: out
            .actions
            .iter()
            .filter(|a| !a.title.trim().is_empty())
            .map(|a| meeting::ActionItem { title: a.title.trim().to_string(), task_block_id: None, assignee: a.assignee.clone(), due: a.due.clone(), at_ms: a.at_ms })
            .collect(),
    }
}

pub fn hints_of(out: &SummaryOut, m: &Meeting) -> Vec<SpeakerHint> {
    let speakers = m.speakers();
    let mut v: Vec<SpeakerHint> = Vec::new();
    for g in &out.speakers {
        let (label, name) = (g.label.trim(), g.name.trim());
        if meeting_ai::is_generic_speaker(label) && speakers.iter().any(|s| s == label) && !name.is_empty() && !meeting_ai::is_generic_speaker(name) && !v.iter().any(|h| h.label == label) {
            v.push(SpeakerHint { label: label.to_string(), name: name.to_string(), why: g.why.trim().to_string() });
        }
    }
    v
}

/// Write Quill's summary into the block (only the summary keys and the guesses).
#[cfg(test)]
pub fn apply_summary(b: &mut Block, out: &SummaryOut, by: &SummaryBy) {
    apply_part(b, out, by, MeetPart::All);
}

/// Write what `part` asked for: the summary keys, the guesses, or both.
pub fn apply_part(b: &mut Block, out: &SummaryOut, by: &SummaryBy, part: MeetPart) {
    if part != MeetPart::Names {
        meeting::set_summary(b, &summary_of(out), by);
    }
    if part != MeetPart::Summary
        && let Some(m) = Meeting::from_block(b)
    {
        meeting::set_speaker_hints(b, &hints_of(out, &m));
    }
}

/// Debug test mode (`FOLIO_QUILL_FAKE`): answers every request with `meeting_ai::canned_answer` (a valid answer
/// built from the transcript), after a pause. `FOLIO_QUILL_FAKE_MODEL=fake-error-…` makes it fail.
struct Canned {
    kind: ProviderKind,
    answer: String,
    fail: bool,
}

impl ChatProvider for Canned {
    fn kind(&self) -> ProviderKind {
        self.kind
    }
    fn egress(&self) -> Egress {
        if super::learn::is_local(self.kind) { Egress::Local } else { Egress::Cloud { provider: self.kind } }
    }
    fn model(&self) -> &str {
        "fake"
    }
    fn chat(&self, _req: &ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError> {
        let delay = super::service::debug_env("FOLIO_QUILL_FAKE_DELAY_MS").and_then(|v| v.parse::<u64>().ok()).unwrap_or(40);
        // a request of a real model takes a while: long enough to see the card and its progress
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(delay));
            if cancel.is_cancelled() {
                return Err(LlmError::cancelled());
            }
        }
        if self.fail {
            return Err(LlmError::new(ErrorKind::Server, "El proveedor de prueba falló a propósito."));
        }
        on_event(ChatEvent::Token(self.answer.clone()));
        Ok(ChatDone::default())
    }
    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        Ok(vec!["fake".into()])
    }
}

// ------------------------------------------------------------------ the app's side

impl FolioApp {
    /// The page title of `page_id` as the tree shows it.
    fn page_title_of(&self, page_id: &str) -> String {
        self.rows.iter().find(|r| r.id == page_id).map(|r| r.display_title().to_string()).unwrap_or_default()
    }

    /// Every tick on the meeting screen: what Quill can do there now, and how this meeting's summary is going.
    pub(crate) fn quill_meeting_tick(&mut self, cx: &mut Context<Self>) {
        if self.screens.main != MainView::Meeting {
            return;
        }
        let block_id = self.meet.page.read(cx).block().map(|b| b.id.clone());
        let q = {
            let h = self.quill.hub.read(cx);
            crate::meeting_page::QuillMeet {
                ready: h.meeting_ready(),
                configured: h.prefs.configured(),
                cloud: h.meeting_cloud(QTask::MeetingSummary),
                names_cloud: h.meeting_cloud(QTask::MeetingNames),
                summary_off: h.task_off(QTask::MeetingSummary),
                names_off: h.task_off(QTask::MeetingNames),
                ask_off: h.task_off(QTask::MeetingQuestions),
                job: block_id.as_deref().and_then(|b| h.meeting_job(b)),
                names_job: block_id.as_deref().and_then(|b| h.names_job(b)),
                names_in_summary: h.names_with_summary(),
            }
        };
        if self.meet.page.read(cx).quill() != &q {
            self.meet.page.update(cx, |p, cx| p.set_quill(q, cx));
        }
    }

    /// The meeting shown: its page, block and title.
    fn shown_meeting(&self, cx: &mut Context<Self>) -> Option<(String, String, String)> {
        let (page_id, block_id) = {
            let p = self.meet.page.read(cx);
            (p.page_id().to_string(), p.block().map(|b| b.id.clone()))
        };
        let block_id = block_id.filter(|_| !page_id.is_empty())?;
        let title = self.page_title_of(&page_id);
        Some((page_id, block_id, title))
    }

    /// «Escribir el resumen», «Regenerar», «Reintentar» on the meeting shown.
    pub(crate) fn quill_summarize_shown(&mut self, cx: &mut Context<Self>) {
        let Some((page_id, block_id, title)) = self.shown_meeting(cx) else { return };
        self.quill.hub.update(cx, |h, cx| {
            h.summarize_meeting(page_id, block_id, title, cx);
        });
    }

    /// «Pedir nombres a Quill» on the meeting shown.
    pub(crate) fn quill_name_speakers_shown(&mut self, cx: &mut Context<Self>) {
        let Some((page_id, block_id, title)) = self.shown_meeting(cx) else { return };
        self.quill.hub.update(cx, |h, cx| {
            h.name_speakers(page_id, block_id, title, cx);
        });
    }

    /// A recording was just stored: Quill writes its summary on its own, only with a model on this computer (and
    /// looks for the speakers' names with theirs, also only on this computer).
    pub(crate) fn quill_after_recording(&mut self, page_id: &str, b: &Block, cx: &mut Context<Self>) {
        if Meeting::from_block(b).is_none_or(|m| m.segments.is_empty()) {
            return;
        }
        let (auto, names_local) = {
            let h = self.quill.hub.read(cx);
            let names_local = h.meeting_ready() && super::learn::task_kind(&h.prefs, QTask::MeetingNames).is_some_and(super::learn::is_local);
            (h.meeting_auto(), names_local)
        };
        let title = self.page_title_of(page_id);
        let (p, id) = (page_id.to_string(), b.id.clone());
        self.quill.hub.update(cx, |h, cx| {
            if auto {
                h.summarize_meeting(p, id, title, cx);
            } else if names_local {
                h.name_speakers(p, id, title, cx);
            }
        });
    }

    /// Quill finished a summary: write it into the block as it is now (the user may have edited it meanwhile).
    pub(crate) fn quill_meeting_written(&mut self, page_id: String, block_id: String, out: SummaryOut, by: SummaryBy, part: MeetPart, cx: &mut Context<Self>) {
        // The meeting on screen holds the freshest block (its edits are saved from it); otherwise the store, after
        // what is queued.
        let shown = {
            let p = self.meet.page.read(cx);
            (p.page_id() == page_id).then(|| p.block().filter(|b| b.id == block_id).cloned()).flatten()
        };
        if let Some(b) = shown {
            self.quill_meeting_apply(&page_id, b, &out, &by, part, cx);
            return;
        }
        let Some(writer) = self.writer.clone() else { return };
        let (p2, b2) = (page_id.clone(), block_id.clone());
        let rx = writer.run_job("quill-meeting-block", move |s| Ok(s.load_blocks(&p2)?.into_iter().find(|b| b.id == b2)));
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update(cx, |this, cx| match r {
                Ok(Ok(Some(b))) => this.quill_meeting_apply(&page_id, b, &out, &by, part, cx),
                Ok(Ok(None)) => {}
                _ => this.toast_error("No se pudo guardar el resumen de la reunión.", cx),
            })
            .ok();
        })
        .detach();
    }

    fn quill_meeting_apply(&mut self, page_id: &str, mut b: Block, out: &SummaryOut, by: &SummaryBy, part: MeetPart, cx: &mut Context<Self>) {
        apply_part(&mut b, out, by, part);
        self.meet_write_block(page_id, b.clone(), cx);
        let shown = self.meet.page.read(cx).page_id() == page_id;
        if shown {
            let title = self.page_title_of(page_id);
            let b2 = b.clone();
            self.meet.page.update(cx, |p, cx| p.replace_block(b2, &title, cx));
        }
        if part == MeetPart::Names {
            if Meeting::from_block(&b).is_some_and(|m| m.live_hints().is_empty()) {
                self.toast_info("Quill no supo quién es cada hablante.", cx);
            }
            cx.notify();
            return;
        }
        // «Al resumir»: what the user chose; nothing to ask.
        let after = crate::meeting_prefs::get(cx).retention == crate::meeting_prefs::Retention::AfterSummary;
        let recording_it = self.meet.live.as_ref().is_some_and(|l| l.page_id == page_id && (l.is_active() || l.phase == crate::meeting_live::Phase::Processing));
        let here = |url: String| self.db.as_ref().is_some_and(|db| crate::opener::open_reader(db).is_ok_and(|s| crate::meetings_glue::audio_here(&s, &url)));
        if after && !recording_it && Meeting::from_block(&b).and_then(|m| m.audio).is_some_and(here) && self.meet_remove_audio(page_id, b, cx).is_some() {
            self.toast_info("Se borró el audio: ya está el resumen.", cx);
        } else if !(shown && self.screens.main == MainView::Meeting) {
            self.toast_info("Quill escribió el resumen de la reunión.", cx);
        }
        cx.notify();
    }

    /// «Preguntar» on the meeting screen: a question of the panel's conversation with the meeting as its page,
    /// answered in «Quill en la esquina» (or full screen when the corner is hidden).
    pub(crate) fn quill_ask_meeting(&mut self, question: String, cx: &mut Context<Self>) {
        let question = question.trim().to_string();
        if question.is_empty() {
            return;
        }
        let page_id = self.meet.page.read(cx).page_id().to_string();
        if page_id.is_empty() {
            return;
        }
        let hub = self.quill.hub.clone();
        {
            let h = hub.read(cx);
            if h.nb.is_none() || h.locked {
                return;
            }
            if h.task_off(QTask::MeetingQuestions) {
                self.toast_info("Las preguntas sobre una reunión están desactivadas en Ajustes › Quill.", cx);
                return;
            }
        }
        let page = OpenPage { page_id: page_id.clone(), title: self.page_title_of(&page_id) };
        let corner = hub.read(cx).look.corner_mounted();
        hub.update(cx, |h, cx| {
            h.meeting_page = Some(page_id.clone());
            // the meeting is the context right away (the tick would only give it next time)
            let (recording, locked) = (h.recording, h.locked);
            h.set_context(Some(page.clone()), recording, locked, cx);
            // questions about another page do not mix with these
            let other = h.chat.turns.last().is_some_and(|t| t.open_page.as_deref() != Some(page_id.as_str()));
            if other || h.chat.temporary && h.chat.turns.is_empty() {
                h.new_chat(cx);
            }
            h.set_page_off(false, cx);
            if corner {
                h.open_corner_for(cx);
                h.ask(question, Surface::Panel, cx);
            } else {
                h.go_full(cx);
                h.ask(question, Surface::Full, cx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_quill::meeting_ai::{ActionOut, DecisionOut, SpeakerGuess};

    fn block() -> Block {
        let segs = serde_json::json!([
            {"startMs": 0, "speaker": "Hablante 1", "text": "Hola, soy Luis."},
            {"startMs": 4000, "speaker": "Hablante 2", "text": "Hola Luis."},
            {"startMs": 9000, "speaker": "Tú", "text": ""}
        ]);
        let mut extra = serde_json::Map::new();
        extra.insert("meetingNoteTitle".into(), "Revisión".into());
        extra.insert("meetingNoteSegments".into(), segs);
        extra.insert("meetingNoteStartedAtMs".into(), 1_765_800_000_000i64.into());
        extra.insert("meetingNoteBookmarks".into(), serde_json::json!([{"id": "b1", "timestampMs": 4000, "type": "decision", "label": "Margen"}]));
        Block { id: "m1".into(), kind: "meeting_note".into(), text: "Hablante 1: Hola, soy Luis.\nHablante 2: Hola Luis.".into(), depth: 0, checked: None, extra }
    }

    #[test]
    fn the_input_has_the_turns_the_bookmarks_and_the_date() {
        let m = Meeting::from_block(&block()).unwrap();
        let clock = Clock { now_ms: 1_765_800_000_000, offset_ms: 0 };
        let i = input_for(&m, "Página", vec!["Luis".into()], clock);
        assert_eq!(i.title, "Revisión");
        assert_eq!(i.lines.len(), 2, "empty turns are left out");
        assert_eq!(i.lines[1].speaker, "Hablante 2");
        // what only the model reads is in English (the user's text stays as it is)
        assert_eq!(i.bookmarks, vec![(4000, "Decision".to_string(), "Margen".to_string())]);
        assert_eq!(i.attendees, vec!["Luis".to_string()]);
        assert_eq!(i.when, "Monday, December 15, 2025 at 12:00");
        assert_eq!(i.today, "2025-12-15");
    }

    #[test]
    fn the_answer_goes_into_the_block_with_hints_for_generic_speakers_only() {
        let mut b = block();
        let out = SummaryOut {
            narrative: "Se saludaron.".into(),
            key_points: vec!["Saludo".into()],
            decisions: vec![DecisionOut { text: "Seguir".into(), at_ms: Some(4000) }],
            actions: vec![ActionOut { title: "Escribir el acta".into(), assignee: Some("Luis".into()), due: None, at_ms: None }],
            speakers: vec![
                SpeakerGuess { label: "Hablante 1".into(), name: "Luis".into(), why: "Se presenta".into() },
                SpeakerGuess { label: "Tú".into(), name: "Ana".into(), why: String::new() },
                SpeakerGuess { label: "Hablante 7".into(), name: "Pedro".into(), why: String::new() },
            ],
        };
        let by = SummaryBy { provider: "fake".into(), label: "Proveedor de prueba".into(), local: true, at_ms: 1 };
        apply_summary(&mut b, &out, &by);
        let m = Meeting::from_block(&b).unwrap();
        assert_eq!(m.summary.narrative, "Se saludaron.");
        assert_eq!(m.summary.decisions[0].text, "Seguir");
        assert_eq!(m.summary.actions[0].assignee.as_deref(), Some("Luis"));
        assert_eq!(m.summary_by.as_ref().unwrap().label, "Proveedor de prueba");
        assert_eq!(m.live_hints(), vec![SpeakerHint { label: "Hablante 1".into(), name: "Luis".into(), why: "Se presenta".into() }]);
        // the transcript is untouched until the user accepts
        assert_eq!(m.speakers(), vec!["Hablante 1".to_string(), "Hablante 2".to_string(), "Tú".to_string()]);
    }

    #[test]
    fn who_wrote_says_where_it_went() {
        assert_eq!(who_wrote(ProviderKind::Embedded, &Egress::Local, ""), "Motor de Folio");
        assert_eq!(who_wrote(ProviderKind::Ollama, &Egress::Network { host: "pc.lan".into() }, ""), "Ollama (pc.lan)");
        assert_eq!(who_wrote(ProviderKind::Copilot, &Egress::Cloud { provider: ProviderKind::Copilot }, "https://empresa.ghe.com"), "GitHub Copilot (empresa.ghe.com)");
        assert_eq!(who_wrote(ProviderKind::Copilot, &Egress::Cloud { provider: ProviderKind::Copilot }, ""), "GitHub Copilot");
    }

    #[test]
    fn the_stand_in_summarises_and_suggests_an_attendee() {
        let m = Meeting::from_block(&block()).unwrap();
        let input = input_for(&m, "", vec!["Luis Gómez".into()], Clock::now());
        let p = Canned { kind: ProviderKind::Fake, answer: meeting_ai::canned_answer(&input), fail: false };
        let mut parts = Vec::new();
        let out = meeting_ai::summarize(&p, &input, 30_000, &CancelToken::new(), &mut |d, t| parts.push((d, t))).unwrap();
        assert!(!out.narrative.is_empty());
        let mut b = block();
        apply_summary(&mut b, &out, &SummaryBy { provider: "fake".into(), label: "x".into(), local: true, at_ms: 1 });
        let hints = Meeting::from_block(&b).unwrap().live_hints();
        assert_eq!(hints.first().map(|h| (h.label.as_str(), h.name.as_str())), Some(("Hablante 1", "Luis Gómez")));
    }

    /// Test hook (does nothing unless `FOLIO_SEED_DIR` and `FOLIO_SEED_MEETING=1` are set): a notebook with a
    /// recorded meeting of generic speakers whose calendar event invites «Luis Gómez» and Irene, for trying the
    /// summary and «Quill sugiere» in the app (`FOLIO_QUILL_FAKE=1`).
    #[test]
    fn seed_meeting_with_attendees() {
        let (Ok(dir), Ok(_)) = (std::env::var("FOLIO_SEED_DIR"), std::env::var("FOLIO_SEED_MEETING")) else { return };
        use folio_core::calendar::{ExternalItem, ItemData, ItemKind, Source, SyncStatus, When};
        let info = crate::opener::create_notebook(std::path::Path::new(&dir), "Reuniones de prueba", "leaf", None, false).unwrap().info;
        let mut st = folio_store::Store::open(&info.db, crate::keys::opts()).unwrap();
        let pid = st.page_tree().unwrap()[0].meta.id.clone();
        st.rename_page(&pid, "Revisión con Luis").unwrap();
        let src = Source { id: "src1".into(), provider: "ics".into(), name: "Trabajo".into(), config: serde_json::json!({}), color: "blue".into(), visible: true, interval_min: 0, last_attempt_ms: None, last_ok_ms: None, last_error: None, sort: 0 };
        st.cal_put_source(&src).unwrap();
        let mut data: ItemData = serde_json::from_value(serde_json::json!({"title": "Revisión", "start": When::Instant(1_765_800_000_000)})).unwrap();
        data.attendees = vec!["Luis Gómez".into(), "irene.sanz@example.com".into()];
        st.cal_replace_items("src1", &[ExternalItem { external_id: "ev1".into(), kind: ItemKind::Event, data, editable: false, sync: SyncStatus::Synced }]).unwrap();
        let who = ["Hablante 1", "Hablante 2", "Tú"];
        let say = [
            "Buenos días, empezamos con la latencia del editor.",
            "En una página de diez mil bloques sube a veinte milisegundos.",
            "¿Puedes medirlo con un banco de pruebas?",
            "Sí, lo dejo listo para el viernes.",
            "Yo reviso el contraste del foco en el tema claro.",
            "Decidido: el asa pasa al margen izquierdo.",
        ];
        let segs: Vec<serde_json::Value> = (0..6).map(|i| serde_json::json!({"startMs": i as i64 * 6000, "speaker": who[i % 3], "text": say[i]})).collect();
        let text = (0..6).map(|i| format!("{}: {}", who[i % 3], say[i])).collect::<Vec<_>>().join("\n");
        let mut b = meeting::new_block(String::new(), "Revisión del editor", Some(&meeting::External { provider: "ics".into(), id: "ev1".into(), calendar: Some("src1".into()), start_ms: None }));
        b.text = text;
        b.extra.insert("meetingNoteSegments".into(), segs.into());
        b.extra.insert("meetingNoteDurationMs".into(), 36_000i64.into());
        b.extra.insert("meetingNoteStartedAtMs".into(), 1_765_800_000_000i64.into());
        let first = st.load_blocks(&pid).unwrap().into_iter().next().map(|b| b.id);
        st.insert_block(&pid, None, None, &b).unwrap();
        if let Some(f) = first {
            st.delete_block(&pid, &f).unwrap();
        }
        st.checkpoint().unwrap();
        // the stand-in suggests the first attendee for the first generic speaker
        let m = Meeting::from_block(&st.load_blocks(&pid).unwrap().into_iter().find(|b| b.kind == "meeting_note").unwrap()).unwrap();
        let input = input_for(&m, "", crate::cal_meet::attendees(&st, m.external.as_ref().unwrap()), Clock::now());
        assert_eq!(input.attendees.len(), 2);
    }
}
