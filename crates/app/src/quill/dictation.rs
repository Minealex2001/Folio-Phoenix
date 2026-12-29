//! Dictation in Quill's composer: the microphone button records the voice, the meetings engine transcribes it
//! on this computer (`folio-meeting-worker`, Whisper) and the text is written at the caret. It is never sent by
//! itself, and nothing of the audio is kept: the session lives in the system's temporary folder
//! (`WorkerEngine::dictation_dir`) and is deleted as soon as the text is in.
//!
//! The microphone is the one chosen in Ajustes › Reuniones (the assistant's has its own, `assist::settings::mic`), and so are the model (any transcription model
//! already on this computer will do) and the language. While a meeting records, dictation is off (one
//! microphone, one engine at a time). Debug builds can dictate a file instead (`FOLIO_DICTATION_WAV`, a
//! 16-bit WAV): tests never open the microphone.

use std::path::PathBuf;
use web_time::{Duration, Instant};

use folio_meeting::proto::Source;
use gpui::Context;

use super::service::{QuillHub, Surface};
use crate::engine::{EngineError, EngineEvent, MeetingEngine, StartConfig};
use crate::engine_worker::{Listener, WorkerEngine};

/// Longest dictation; it stops by itself after this.
pub const MAX_SECS: u64 = 5 * 60;

#[derive(Clone, Debug, PartialEq)]
pub enum DictState {
    Idle,
    /// Recording: the line in the composer shows the level and the time.
    Listening { since: Instant },
    /// Stopped, the engine transcribes.
    Transcribing,
}

/// The dictation of the composer (one at a time, for the surface it started on).
pub struct Dictation {
    pub state: DictState,
    pub surface: Surface,
    engine: Option<WorkerEngine>,
    /// The last levels, newest last (the bars).
    pub levels: Vec<f32>,
    /// Bumped on each start, so an old timer stops.
    run: u64,
    /// For the assistant (`crate::assist`): what comes of it is left in `heard`, not written in the chat, and it stops by
    /// itself when the person does.
    pub aside: bool,
    pub heard: Option<Result<String, String>>,
    /// Somebody has spoken, and since when nobody does.
    loud: bool,
    hushed: Option<Instant>,
    /// Without a word, it stops after this.
    nobody: Duration,
    /// Its own chime does not count as somebody speaking.
    chime: Option<Instant>,
}

/// Quiet for this long after speaking: that was all.
const PAUSE: Duration = Duration::from_millis(1600);
/// Nobody says anything at all.
const NOBODY: Duration = Duration::from_secs(8);
/// The same after «Oye Quill», which may not have been said.
const NOBODY_WOKEN: Duration = Duration::from_secs(5);
/// What the chime takes to be heard and to go.
const CHIME: Duration = Duration::from_millis(700);
const LOUD: f32 = 0.12;

impl Default for Dictation {
    fn default() -> Self {
        Self { state: DictState::Idle, surface: Surface::Panel, engine: None, levels: Vec::new(), run: 0, aside: false, heard: None, loud: false, hushed: None, nobody: NOBODY, chime: None }
    }
}

impl Dictation {
    pub fn active(&self) -> bool {
        self.state != DictState::Idle
    }
    /// Somebody is speaking, or it is being written down.
    pub fn takes_words(&self) -> bool {
        self.state == DictState::Transcribing || (self.listening() && self.loud)
    }
    pub fn listening(&self) -> bool {
        matches!(self.state, DictState::Listening { .. })
    }
    /// «0:07».
    pub fn clock(&self) -> String {
        let secs = match self.state {
            DictState::Listening { since } => since.elapsed().as_secs(),
            _ => 0,
        };
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

/// Why the microphone button cannot dictate now (its tooltip), if it cannot.
pub fn unavailable(hub: &QuillHub) -> Option<String> {
    if hub.recording {
        return Some(folio_i18n::tr!("quillui-misc-dict-recording"));
    }
    static PROBED: std::sync::Once = std::sync::Once::new();
    let Some(exe) = crate::engine_worker::worker_exe() else {
        return Some(folio_i18n::tr!("quillui-misc-dict-no-engine"));
    };
    // what the computer has (GPU or not) is asked once, so the first dictation already uses the GPU
    PROBED.call_once(|| crate::engine_worker::probe_status(exe));
    None
}

/// The debug file to dictate instead of the microphone.
fn debug_source() -> Option<Source> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let p = PathBuf::from(std::env::var_os("FOLIO_DICTATION_WAV")?);
    Some(Source::Files { mic: Some(p), system: None, speed: 1.0 })
}

impl QuillHub {
    /// The microphone button (and Esc while dictating).
    pub(crate) fn dictation_toggle(&mut self, surface: Surface, cx: &mut Context<Self>) {
        match self.dictation.state {
            DictState::Idle => {
                self.dictation.aside = false;
                self.dictation_start(surface, cx)
            }
            DictState::Listening { .. } => self.dictation_stop(cx),
            DictState::Transcribing => {}
        }
    }

    /// The same for the assistant.
    pub(crate) fn dictation_aside(&mut self, woken: Option<Listener>, cx: &mut Context<Self>) {
        if self.dictation.state == DictState::Idle {
            self.dictation.aside = true;
            self.dictation.heard = None;
            if woken.is_some() || !self.dictation_pretend(cx) {
                self.dictation_begin(Surface::Panel, woken, cx);
            }
        } else if let Some(l) = woken {
            l.close();
        }
    }

    /// The assistant is sounding its chime now.
    pub(crate) fn dictation_chimes(&mut self) {
        self.dictation.chime = Some(Instant::now());
    }

    /// Debug: `FOLIO_ASSIST_HEAR=<file>` is what is heard, a line each time, with no microphone nor engine.
    fn dictation_pretend(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(file) = super::service::debug_env("FOLIO_ASSIST_HEAR") else { return false };
        let all = folio_store::fs::read_to_string(file).unwrap_or_default();
        self.dictation.state = DictState::Listening { since: Instant::now() };
        self.dictation.run += 1;
        let run = self.dictation.run;
        let line = all.lines().nth(run as usize - 1).unwrap_or("").to_string();
        cx.spawn(async move |this, cx| {
            for i in 0..26 {
                cx.background_executor().timer(Duration::from_millis(80)).await;
                this.update(cx, |this, cx| {
                    let d = &mut this.dictation;
                    if d.run != run {
                        return;
                    }
                    d.levels.push(if i < 20 { (i as f32 * 0.9).sin().abs() } else { 0. });
                    match i {
                        20 => d.state = DictState::Transcribing,
                        25 => {
                            d.state = DictState::Idle;
                            d.heard = Some(Ok(line.clone()));
                        }
                        _ => {}
                    }
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        true
    }

    /// Why there are no words.
    fn dictation_says(&mut self, why: String) {
        if self.dictation.aside {
            self.dictation.heard = Some(Err(why));
        } else {
            self.compose.notice = Some(why);
        }
    }

    fn dictation_start(&mut self, surface: Surface, cx: &mut Context<Self>) {
        self.dictation_begin(surface, None, cx);
    }

    /// `woken`: «Oye Quill» has just been said to it, and it begins with what came after.
    fn dictation_begin(&mut self, surface: Surface, woken: Option<Listener>, cx: &mut Context<Self>) {
        if let Some(why) = unavailable(self) {
            crate::diag::debug("dictation: unavailable", &[("reason", crate::diag::text(&why))]);
            self.dictation_says(format!("{why}."));
            woken.map(Listener::close);
            cx.notify();
            return;
        }
        let Some(exe) = crate::engine_worker::worker_exe() else { return woken.map(Listener::close).unwrap_or_default() };
        let Some(data) = crate::meeting_prefs::dir(cx).or_else(|| crate::paths::data_dir().ok()) else { return woken.map(Listener::close).unwrap_or_default() };
        let sessions = WorkerEngine::dictation_dir();
        // a dictation cut short last time (Folio closed mid-way) leaves nothing behind
        let _ = folio_store::fs::remove_dir_all(&sessions);
        let mut engine = WorkerEngine::for_dictation(exe, &data, sessions, debug_source());
        let mut choice = crate::meeting_prefs::choice(cx);
        let after = woken.is_some();
        if let Some(l) = woken {
            engine = engine.after(l);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.dictation.aside {
            choice.mic = crate::assist::settings::mic(cx);
        }
        choice.speakers = false;
        engine.set_choice(choice);
        let language = Some(crate::meeting_prefs::get(cx).language).filter(|l| !l.is_empty() && l != "auto");
        // An order is too short for Whisper to know in what language it is.
        let language = language.or_else(|| after.then(|| folio_i18n::lang().code().to_string()));
        let cfg = StartConfig { title: folio_i18n::tr!("quillui-misc-dict-title"), language, mic: true, system: false, live_transcript: false, expected_speakers: None, far: false };
        match engine.start(&cfg) {
            Ok(()) => crate::diag::info("dictation: listening", &[("language", cfg.language.clone().map(crate::diag::text).into()), ("max_s", MAX_SECS.into())]),
            Err(EngineError::ModelMissing { name, size_mb }) => {
                crate::diag::info("dictation: transcription model missing", &[("model", crate::diag::text(&name)), ("mb", size_mb.into())]);
                let (m, st) = engine.model_state();
                let why = match st {
                    crate::meeting_models::ModelState::Downloading(..) | crate::meeting_models::ModelState::Verifying => {
                        folio_i18n::tr!("quillui-misc-dict-downloading", name = name.as_str())
                    }
                    _ => {
                        self.dictation_model = Some(m);
                        folio_i18n::tr!("quillui-misc-dict-needs-model", name = name.as_str(), mb = size_mb)
                    }
                };
                engine.let_go();
                self.dictation_says(why);
                cx.notify();
                return;
            }
            Err(e) => {
                crate::diag::warn("dictation: could not start", &[("error", crate::diag::text(format!("{e:?}")))]);
                engine.let_go();
                self.dictation_says(dictation_error(&e));
                cx.notify();
                return;
            }
        }
        self.compose.notice = None;
        self.dictation_model = None;
        self.dictation.engine = Some(engine);
        self.dictation.surface = surface;
        self.dictation.state = DictState::Listening { since: Instant::now() };
        self.dictation.levels.clear();
        self.dictation.loud = false;
        self.dictation.hushed = None;
        self.dictation.chime = None;
        self.dictation.nobody = if after { NOBODY_WOKEN } else { NOBODY };
        self.dictation.run += 1;
        let run = self.dictation.run;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                let go = this.update(cx, |this, cx| this.dictation_tick(run, cx)).unwrap_or(false);
                if !go {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// Download the transcription model offered after a dictation that could not start.
    pub(crate) fn dictation_download(&mut self, cx: &mut Context<Self>) {
        if let Some(m) = self.dictation_model.take() {
            crate::meeting_models::download(m);
            self.compose.notice = Some(folio_i18n::tr!("quillui-misc-dict-download-started", name = m.name, mb = m.size_mb()));
            cx.notify();
        }
    }

    fn dictation_stop(&mut self, cx: &mut Context<Self>) {
        crate::diag::debug("dictation: listening stopped", &[]);
        if let Some(e) = self.dictation.engine.as_mut() {
            e.stop();
        }
        self.dictation.state = DictState::Transcribing;
        cx.notify();
    }

    /// Abandon a dictation (the notebook closed or locked): nothing is written.
    pub(crate) fn dictation_cancel(&mut self, cx: &mut Context<Self>) {
        if !self.dictation.active() {
            return;
        }
        self.dictation.run += 1;
        if let Some(mut e) = self.dictation.engine.take() {
            e.stop();
            drop(e);
        }
        let _ = folio_store::fs::remove_dir_all(WorkerEngine::dictation_dir());
        self.dictation.state = DictState::Idle;
        cx.notify();
    }

    fn dictation_tick(&mut self, run: u64, cx: &mut Context<Self>) -> bool {
        if run != self.dictation.run {
            return false;
        }
        if self.recording && self.dictation.listening() {
            // a meeting started (its own engine wants the microphone): stop here, keep what was said
            self.dictation_stop(cx);
        }
        if let DictState::Listening { since } = self.dictation.state {
            let d = &self.dictation;
            let over = d.aside && if d.loud { d.hushed.is_some_and(|t| t.elapsed() >= PAUSE) } else { since.elapsed() >= d.nobody };
            if over || since.elapsed() >= Duration::from_secs(MAX_SECS) {
                self.dictation_stop(cx);
            }
        }
        let Some(engine) = self.dictation.engine.as_mut() else { return false };
        let mut done: Option<Result<String, String>> = None;
        for ev in engine.poll() {
            match ev {
                EngineEvent::Level { mic, .. } => {
                    self.dictation.levels.push(mic.clamp(0.0, 1.0));
                    // (the first tells what was said before the chime)
                    let own = self.dictation.levels.len() > 1 && self.dictation.chime.is_some_and(|t| t.elapsed() < CHIME);
                    if mic >= LOUD && !own {
                        (self.dictation.loud, self.dictation.hushed) = (true, None);
                    } else if self.dictation.hushed.is_none() {
                        self.dictation.hushed = Some(Instant::now());
                    }
                    let n = self.dictation.levels.len();
                    if n > 24 {
                        self.dictation.levels.drain(..n - 24);
                    }
                }
                EngineEvent::Finished { segments, .. } => {
                    let text = segments.iter().map(|s| s.text.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
                    done = Some(Ok(text));
                }
                EngineEvent::Failed(e) => done = Some(Err(dictation_error(&e))),
                EngineEvent::Problem(e @ (EngineError::NoMic | EngineError::MicPermission | EngineError::DeviceLost { .. })) => {
                    done = Some(Err(dictation_error(&e)));
                }
                _ => {}
            }
        }
        cx.notify();
        let Some(res) = done else { return true };
        match &res {
            Ok(text) => crate::diag::info("dictation: transcribed", &[("chars", text.chars().count().into())]),
            Err(_) => crate::diag::warn("dictation: transcription failed", &[]),
        }
        // nothing of the audio stays
        if let Some(mut e) = self.dictation.engine.take() {
            e.release();
        }
        let _ = folio_store::fs::remove_dir_all(WorkerEngine::dictation_dir());
        self.dictation.state = DictState::Idle;
        self.dictation.run += 1;
        match res {
            r if self.dictation.aside => self.dictation.heard = Some(r),
            Ok(text) if text.is_empty() => self.compose.notice = Some(folio_i18n::tr!("quillui-misc-dict-silent")),
            Ok(text) => {
                let surface = self.dictation.surface;
                self.input(surface).update(cx, |a, cx| {
                    let caret = a.caret();
                    let before = a.value()[..caret].chars().last();
                    let lead = if before.is_some_and(|c| !c.is_whitespace()) { " " } else { "" };
                    a.insert_at_caret(&format!("{lead}{text}"), cx);
                });
            }
            Err(e) => self.compose.notice = Some(e),
        }
        cx.notify();
        false
    }
}

fn dictation_error(e: &EngineError) -> String {
    match e {
        EngineError::NoMic => folio_i18n::tr!("quillui-misc-dict-no-mic"),
        EngineError::MicPermission => folio_i18n::tr!("quillui-misc-dict-mic-permission"),
        EngineError::DeviceLost { .. } => folio_i18n::tr!("quillui-misc-dict-mic-lost"),
        EngineError::NotInstalled => folio_i18n::tr!("quillui-misc-dict-not-installed"),
        EngineError::Other(m) => folio_i18n::tr!("quillui-misc-dict-error", message = m.as_str()),
        _ => folio_i18n::tr!("quillui-misc-dict-failed"),
    }
}
