//! The seam between the meetings UI and whatever records and transcribes.
//!
//! The UI only talks to a [`MeetingEngine`]. The real engine (a separate worker process, see
//! `docs/referencia/reuniones-motor.md`) will implement this trait and nothing else in the app changes.
//! Today the only implementations are [`NoEngine`] (honest "not installed") and [`FakeEngine`], a
//! scripted engine reachable ONLY with the debug variable `FOLIO_FAKE_MEETING=1`; it records nothing.
//!
//! The trait is poll-based: the UI calls [`MeetingEngine::poll`] on a timer and gets the events that
//! happened since. Times are milliseconds from the start of the recording, pauses excluded.

use crate::meeting::{BookmarkType, Segment};

/// A step of the processing that follows "Detener" (the processing view shows them in order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Transcribe,
    Speakers,
    /// Quill writes the summary. Never fed by the engine: Quill does not exist yet.
    Summary,
}

/// Why something does not work. Each kind has its own card in the UI (`meetings_ui::problem_card`).
#[derive(Clone, Debug, PartialEq)]
pub enum EngineError {
    /// The audio engine is not part of this build.
    NotInstalled,
    /// Windows does not let Folio use the microphone.
    MicPermission,
    /// The loopback device is busy (exclusive use) or missing; the microphone can still be recorded.
    SystemAudioUnavailable,
    /// The model download stopped. `percent` 0..=100.
    ModelDownloadFailed { percent: u8, done_mb: u32, total_mb: u32 },
    /// Little disk left while recording.
    DiskLow { free_mb: u32, minutes_left: u32 },
    /// No compatible GPU: the processor transcribes.
    NoGpu,
    Other(String),
}

/// What the engine reports before recording (the pre-flight sheet and Settings).
#[derive(Clone, Debug, PartialEq)]
pub struct EngineStatus {
    pub installed: bool,
    pub mic_devices: Vec<String>,
    pub system_devices: Vec<String>,
    /// Name of the model it would use ("Whisper Large v3 Turbo"), its size, and whether it is on disk.
    pub model: Option<ModelInfo>,
    /// GPU or CPU line ("NVIDIA GeForce RTX 3060 · 12 GB").
    pub hardware: Option<String>,
    /// Problems found while looking (no mic permission, no GPU...).
    pub problems: Vec<EngineError>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelInfo {
    pub name: String,
    pub size_mb: u32,
    pub ready: bool,
    pub uses_gpu: bool,
}

impl EngineStatus {
    pub fn not_installed() -> Self {
        Self {
            installed: false,
            mic_devices: Vec::new(),
            system_devices: Vec::new(),
            model: None,
            hardware: None,
            problems: vec![EngineError::NotInstalled],
        }
    }
}

/// What the user chose in the pre-flight sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct StartConfig {
    pub title: String,
    pub language: Option<String>,
    pub mic: bool,
    pub system: bool,
    pub live_transcript: bool,
}

/// Something that happened since the last poll.
#[derive(Clone, Debug, PartialEq)]
pub enum EngineEvent {
    /// Input levels, 0..=1.
    Level { mic: f32, system: f32 },
    /// The line being spoken now; it changes until a `Final` replaces it.
    Partial { speaker: String, text: String },
    /// A settled turn.
    Final(Segment),
    /// The engine added a bookmark by itself (a global shortcut, the popup).
    Bookmark { at_ms: i64, kind: BookmarkType },
    /// Processing progress after stop: `fraction` 0..=1, or `None` when it cannot be measured.
    Progress { step: Step, fraction: Option<f32>, detail: String },
    /// A non-fatal problem; recording goes on.
    Problem(EngineError),
    /// Processing finished: the whole transcript, the audio path (inside the notebook's attachments or
    /// the engine's folder) and the length.
    Finished { segments: Vec<Segment>, audio: Option<String>, duration_ms: i64 },
    /// Fatal: the session is over.
    Failed(EngineError),
}

/// A recording the engine found unfinished (the app crashed or was closed). Crash-recovery seam.
#[derive(Clone, Debug, PartialEq)]
pub struct Recoverable {
    pub session_id: String,
    pub title: String,
    /// Audio kept until here.
    pub kept_ms: i64,
}

/// Records, transcribes and separates speakers. Implemented by the worker client.
pub trait MeetingEngine {
    /// A short name for diagnostics ("fake", "worker").
    fn name(&self) -> &'static str;
    /// Devices, model and hardware; may be slow, call off the UI hot path.
    fn status(&mut self) -> EngineStatus;
    fn start(&mut self, cfg: &StartConfig) -> Result<(), EngineError>;
    fn pause(&mut self);
    fn resume(&mut self);
    /// Add a bookmark at the current time.
    fn bookmark(&mut self, kind: BookmarkType);
    /// Stop recording and begin processing; `poll` then yields `Progress` and `Finished`.
    fn stop(&mut self);
    /// Events since the last call.
    fn poll(&mut self) -> Vec<EngineEvent>;
    /// Current time of the recording, ms (pauses excluded).
    fn elapsed_ms(&self) -> i64;
    /// Unfinished recordings from an earlier run.
    fn recoverable(&mut self) -> Vec<Recoverable>;
    /// Resume processing a recovered recording.
    fn recover(&mut self, session_id: &str) -> Result<(), EngineError>;
    /// Forget a recovered recording the user does not want.
    fn discard(&mut self, session_id: &str);
}

/// The engine of every normal run: nothing is installed.
pub struct NoEngine;

impl MeetingEngine for NoEngine {
    fn name(&self) -> &'static str {
        "none"
    }
    fn status(&mut self) -> EngineStatus {
        EngineStatus::not_installed()
    }
    fn start(&mut self, _: &StartConfig) -> Result<(), EngineError> {
        Err(EngineError::NotInstalled)
    }
    fn pause(&mut self) {}
    fn resume(&mut self) {}
    fn bookmark(&mut self, _: BookmarkType) {}
    fn stop(&mut self) {}
    fn poll(&mut self) -> Vec<EngineEvent> {
        Vec::new()
    }
    fn elapsed_ms(&self) -> i64 {
        0
    }
    fn recoverable(&mut self) -> Vec<Recoverable> {
        Vec::new()
    }
    fn recover(&mut self, _: &str) -> Result<(), EngineError> {
        Err(EngineError::NotInstalled)
    }
    fn discard(&mut self, _: &str) {}
}

/// The engine for this run: the fake one only when `FOLIO_FAKE_MEETING=1` is set, else [`NoEngine`].
pub fn engine_for_run() -> Box<dyn MeetingEngine> {
    if fake_enabled() { Box::new(crate::engine_fake::FakeEngine::new(1.0)) } else { Box::new(NoEngine) }
}

/// The debug switch. The only place it is read.
pub fn fake_enabled() -> bool {
    std::env::var("FOLIO_FAKE_MEETING").as_deref() == Ok("1")
}

