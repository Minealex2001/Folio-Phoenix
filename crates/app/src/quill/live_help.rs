//! «Ayuda» while a meeting is recorded: suggestions and commitments, only when they are asked for
//! (`folio_quill::meeting_ai::live`), and the points of the agenda in the meeting's page.

use folio_i18n::tr;
use folio_llm::{CancelToken, ChatProvider, ErrorKind, LlmError, ProviderKind};
use folio_quill::meeting_ai::{ActionOut, Line, MeetingInput, live};
use gpui::{Context, Task};

use super::backend::{self, ProviderSetup};
use super::meeting::Canned;
use super::prefs::Task as QTask;
use super::service::{AfterConsent, QuillEvent, QuillHub, needs_consent};
use crate::app::FolioApp;
use crate::clock::Clock;
use crate::meeting::ActionItem;

/// What the tab shows of one recording.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HelpView {
    pub running: bool,
    /// Asked at least once.
    pub asked: bool,
    pub failed: Option<String>,
    pub suggestions: Vec<String>,
    /// (the commitment, its task was created)
    pub commitments: Vec<(ActionOut, bool)>,
    /// Changes with every answer.
    pub epoch: usize,
}

#[derive(Default)]
pub struct LiveHelp {
    block_id: String,
    pub view: HelpView,
    /// The ones taken away: not noted again.
    gone: Vec<ActionOut>,
    cancel: CancelToken,
    _task: Option<Task<()>>,
}

#[derive(Clone, Debug)]
pub enum HelpCmd {
    Ask,
    /// Commitment `n`: into a task, or away.
    Task(usize),
    Drop(usize),
    /// A point of the agenda (its block).
    Tick(String),
}

impl QuillHub {
    pub(crate) fn help_view(&self, block_id: &str) -> HelpView {
        self.help.as_ref().filter(|h| h.block_id == block_id).map(|h| h.view.clone()).unwrap_or_default()
    }

    /// The recording ended, or the notebook closed.
    pub(crate) fn help_end(&mut self) {
        if let Some(h) = self.help.take() {
            h.cancel.cancel();
        }
    }

    fn ask_help(&mut self, block_id: String, input: MeetingInput, agenda: Vec<(String, bool)>, cx: &mut Context<Self>) {
        if self.nb.is_none() || self.locked {
            return;
        }
        if self.help.as_ref().is_some_and(|h| h.block_id != block_id) {
            self.help_end();
        }
        if self.help.as_ref().is_some_and(|h| h.view.running) {
            return;
        }
        if !self.prefs.configured() {
            return self.open_setup(None, cx);
        }
        let task = QTask::MeetingQuestions;
        let (Some(kind), Some(setup)) = (super::learn::task_kind(&self.prefs, task), ProviderSetup::for_task(&self.prefs, task)) else { return };
        if needs_consent(kind) && !self.prefs.has_consent(kind) {
            let url = (setup.kind != ProviderKind::Fake).then(|| setup.base_url.clone());
            return self.ask_consent_to(kind, url, AfterConsent::LiveHelp, cx);
        }
        let cancel = CancelToken::new();
        let h = self.help.get_or_insert_with(LiveHelp::default);
        h.block_id = block_id.clone();
        h.cancel = cancel.clone();
        h.view.running = true;
        h.view.asked = true;
        h.view.failed = None;
        let had = live::Help { suggestions: h.view.suggestions.clone(), commitments: h.view.commitments.iter().map(|(c, _)| c.clone()).chain(h.gone.iter().cloned()).collect() };
        let engine = self.engine.handle();
        let (tx, rx) = futures::channel::oneshot::channel();
        crate::threads::job("folio-quill-help", move || async move {
            let t0 = web_time::Instant::now();
            let r: Result<live::Help, LlmError> = async {
                let provider: Box<dyn ChatProvider> = if setup.kind == ProviderKind::Fake {
                    if !super::service::fake_mode() {
                        return Err(LlmError::new(ErrorKind::ModelNotFound, tr!("quillset-service-no-provider")));
                    }
                    Box::new(Canned { kind: backend::fake_as().unwrap_or(ProviderKind::Fake), answer: live::canned_help(&input), fail: setup.model.starts_with("fake-error") })
                } else {
                    backend::make_provider(&setup, &engine, &cancel, &mut |_| {})?
                };
                let chars = backend::context_tokens(&setup).saturating_sub(super::meeting::ANSWER_ROOM).max(1024) * 3;
                live::help_later(provider.as_ref(), &input, &agenda, &had, chars, &cancel).await
            }
            .await;
            match &r {
                Ok(h) => crate::diag::info("quill: meeting: live help", &[("provider", setup.kind.id().into()), ("suggestions", h.suggestions.len().into()), ("commitments", h.commitments.len().into()), ("ms", crate::diag::since(t0))]),
                Err(e) if e.kind == ErrorKind::Cancelled => {}
                Err(e) => crate::diag::warn("quill: meeting: live help failed", &[("provider", setup.kind.id().into()), ("kind", super::service::error_word(e.kind).into()), ("message", crate::diag::text(&e.message)), ("detail", e.detail.as_deref().map(crate::diag::text).into()), ("ms", crate::diag::since(t0))]),
            }
            let _ = tx.send(r);
        });
        let id = block_id;
        let wait = cx.spawn(async move |this, cx| {
            let Ok(r) = rx.await else { return };
            this.update(cx, |this, cx| {
                let Some(h) = this.help.as_mut().filter(|h| h.block_id == id) else { return };
                h.view.running = false;
                match r {
                    Ok(got) => {
                        h.view.suggestions = got.suggestions;
                        h.view.commitments.extend(got.commitments.into_iter().map(|c| (c, false)));
                        h.view.epoch += 1;
                    }
                    Err(e) => h.view.failed = Some(if e.message.trim().is_empty() { tr!("quillset-meet-provider-error") } else { e.message }),
                }
                cx.notify();
            })
            .ok();
        });
        if let Some(h) = self.help.as_mut() {
            h._task = Some(wait);
        }
        cx.notify();
    }
}

impl FolioApp {
    pub(crate) fn live_help_cmd(&mut self, c: &HelpCmd, cx: &mut Context<Self>) {
        let Some(l) = self.meet.live.as_ref().filter(|l| l.is_active()) else { return };
        let (page_id, block_id) = (l.page_id.clone(), l.block_id.clone());
        let editor = self.page.clone();
        let here = editor.read(cx).page_id() == Some(page_id.as_str());
        match c {
            HelpCmd::Ask => {
                let clock = Clock::now();
                let input = MeetingInput {
                    title: l.title.clone(),
                    lines: l.segments.iter().filter(|s| !s.text.trim().is_empty()).map(|s| Line { start_ms: s.start_ms.unwrap_or(0), speaker: s.speaker.clone(), text: s.text.clone() }).collect(),
                    today: clock.today_iso(),
                    ..Default::default()
                };
                if input.lines.is_empty() {
                    return self.toast(tr!("quillset-meet-no-transcript"), folio_ui::overlays::ToastTone::Neutral, None, cx);
                }
                let agenda = if here { editor.read(cx).agenda().into_iter().map(|(_, t, done)| (t, done)).collect() } else { Vec::new() };
                self.quill.hub.update(cx, |h, cx| h.ask_help(block_id, input, agenda, cx));
            }
            HelpCmd::Task(n) => {
                if !here || self.cloud_read_only(cx) {
                    return;
                }
                let found = self.quill.hub.read(cx).help.as_ref().and_then(|h| h.view.commitments.get(*n)).filter(|(_, made)| !made).map(|(c, _)| c.clone());
                let Some(a) = found else { return };
                let item = ActionItem { title: a.title, assignee: a.assignee, due: a.due, at_ms: a.at_ms, task_block_id: None };
                let text = crate::meeting::task_text_for(&item, &page_id, &block_id);
                if editor.update(cx, |p, cx| p.add_task_at_end(text, cx)) {
                    self.quill.hub.update(cx, |h, cx| {
                        if let Some(c) = h.help.as_mut().and_then(|h| h.view.commitments.get_mut(*n)) {
                            c.1 = true;
                        }
                        cx.notify();
                    });
                    self.screens_dirty(cx);
                }
            }
            HelpCmd::Drop(n) => self.quill.hub.update(cx, |h, cx| {
                if let Some(h) = h.help.as_mut().filter(|h| *n < h.view.commitments.len()) {
                    let (c, _) = h.view.commitments.remove(*n);
                    h.gone.push(c);
                }
                cx.notify();
            }),
            HelpCmd::Tick(id) => {
                if here && !self.cloud_read_only(cx) {
                    editor.update(cx, |p, cx| p.tick_agenda(id, cx));
                }
            }
        }
    }
}

/// The words of «¿Qué se envía?» for it are those of a meeting.
pub(super) fn is_meeting(then: &AfterConsent) -> bool {
    matches!(then, AfterConsent::Summarize { .. } | AfterConsent::LiveHelp)
}

/// Sent again once allowed: the talk went on meanwhile.
pub(super) fn agreed(cx: &mut Context<QuillHub>) {
    cx.emit(QuillEvent::LiveHelp);
}
