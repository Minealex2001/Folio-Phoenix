//! Dictation in Quill's composer: the microphone button records the voice, the meetings engine transcribes it
//! on this computer (`folio-meeting-worker`, Whisper) and the text is written at the caret. It is never sent by
//! itself, and nothing of the audio is kept: the session lives in the system's temporary folder
//! (`WorkerEngine::dictation_dir`) and is deleted as soon as the text is in.
//!
//! The microphone is the one chosen in Ajustes › Reuniones, and so are the model (any transcription model
//! already on this computer will do) and the language. While a meeting records, dictation is off (one
//! microphone, one engine at a time). Debug builds can dictate a file instead (`FOLIO_DICTATION_WAV`, a
//! 16-bit WAV): tests never open the microphone.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use folio_meeting::proto::Source;
use gpui::Context;

use super::service::{QuillHub, Surface};
use crate::engine::{EngineError, EngineEvent, MeetingEngine, StartConfig};
use crate::engine_worker::WorkerEngine;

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
}

impl Default for Dictation {
    fn default() -> Self {
        Self { state: DictState::Idle, surface: Surface::Panel, engine: None, levels: Vec::new(), run: 0 }
    }
}

impl Dictation {
    pub fn active(&self) -> bool {
        self.state != DictState::Idle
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
        return Some("No se puede dictar mientras se graba una reunión".into());
    }
    static PROBED: std::sync::Once = std::sync::Once::new();
    let Some(exe) = crate::engine_worker::worker_exe() else {
        return Some("El dictado necesita el motor de reuniones, que no está en esta instalación".into());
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
            DictState::Idle => self.dictation_start(surface, cx),
            DictState::Listening { .. } => self.dictation_stop(cx),
            DictState::Transcribing => {}
        }
    }

    fn dictation_start(&mut self, surface: Surface, cx: &mut Context<Self>) {
        if let Some(why) = unavailable(self) {
            crate::diag::debug("dictado: no disponible", &[("motivo", crate::diag::text(&why))]);
            self.compose.notice = Some(format!("{why}."));
            cx.notify();
            return;
        }
        let Some(exe) = crate::engine_worker::worker_exe() else { return };
        let Some(data) = crate::meeting_prefs::dir(cx).or_else(|| crate::paths::data_dir().ok()) else { return };
        let sessions = WorkerEngine::dictation_dir();
        // a dictation cut short last time (Folio closed mid-way) leaves nothing behind
        let _ = std::fs::remove_dir_all(&sessions);
        let mut engine = WorkerEngine::for_dictation(exe, &data, sessions, debug_source());
        let mut choice = crate::meeting_prefs::choice(cx);
        choice.speakers = false;
        engine.set_choice(choice);
        let language = Some(crate::meeting_prefs::get(cx).language).filter(|l| !l.is_empty() && l != "auto");
        let cfg = StartConfig { title: "Dictado".into(), language, mic: true, system: false, live_transcript: false, expected_speakers: None };
        match engine.start(&cfg) {
            Ok(()) => crate::diag::info("dictado: escuchando", &[("idioma", cfg.language.clone().map(crate::diag::text).into()), ("maximo_s", MAX_SECS.into())]),
            Err(EngineError::ModelMissing { name, size_mb }) => {
                crate::diag::info("dictado: falta el modelo de transcripción", &[("modelo", crate::diag::text(&name)), ("mb", size_mb.into())]);
                let (m, st) = engine.model_state();
                self.compose.notice = Some(match st {
                    crate::meeting_models::ModelState::Downloading(..) | crate::meeting_models::ModelState::Verifying => {
                        format!("Se está descargando el modelo de transcripción ({name}). Podrás dictar cuando termine.")
                    }
                    _ => {
                        self.dictation_model = Some(m);
                        format!("Para dictar hace falta un modelo de transcripción en tu equipo: {name} ({size_mb} MB).")
                    }
                });
                cx.notify();
                return;
            }
            Err(e) => {
                crate::diag::warn("dictado: no se pudo empezar", &[("error", crate::diag::text(format!("{e:?}")))]);
                self.compose.notice = Some(dictation_error(&e));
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
            self.compose.notice = Some(format!("Descargando {} ({} MB). Podrás dictar cuando termine.", m.name, m.size_mb()));
            cx.notify();
        }
    }

    fn dictation_stop(&mut self, cx: &mut Context<Self>) {
        crate::diag::debug("dictado: se detiene la escucha", &[]);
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
        let _ = std::fs::remove_dir_all(WorkerEngine::dictation_dir());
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
            if since.elapsed() >= Duration::from_secs(MAX_SECS) {
                self.dictation_stop(cx);
            }
        }
        let Some(engine) = self.dictation.engine.as_mut() else { return false };
        let mut done: Option<Result<String, String>> = None;
        for ev in engine.poll() {
            match ev {
                EngineEvent::Level { mic, .. } => {
                    self.dictation.levels.push(mic.clamp(0.0, 1.0));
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
            Ok(text) => crate::diag::info("dictado: transcrito", &[("caracteres", text.chars().count().into())]),
            Err(_) => crate::diag::warn("dictado: la transcripción falló", &[]),
        }
        // nothing of the audio stays
        if let Some(mut e) = self.dictation.engine.take() {
            e.release();
        }
        let _ = std::fs::remove_dir_all(WorkerEngine::dictation_dir());
        self.dictation.state = DictState::Idle;
        self.dictation.run += 1;
        match res {
            Ok(text) if text.is_empty() => self.compose.notice = Some("No se ha oído ninguna voz.".into()),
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
        EngineError::NoMic => "No hay ningún micrófono. Elige uno en Ajustes › Reuniones.".into(),
        EngineError::MicPermission => "El sistema no deja a Folio usar el micrófono. Dale permiso en los ajustes de privacidad del sistema.".into(),
        EngineError::DeviceLost { .. } => "El micrófono ha dejado de responder.".into(),
        EngineError::NotInstalled => "El dictado necesita el motor de reuniones, que no está en esta instalación.".into(),
        EngineError::Other(m) => format!("No se pudo dictar: {m}"),
        _ => "No se pudo dictar.".into(),
    }
}
