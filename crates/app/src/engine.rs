//! The seam between the meetings UI and whatever records and transcribes.
//!
//! The UI only talks to a [`MeetingEngine`]. The real engine (a separate worker process, see
//! `docs/referencia/reuniones-motor.md`) will implement this trait and nothing else in the app changes.
//! Implementations: [`crate::engine_worker::WorkerEngine`] (the real one: `folio-meeting-worker.exe`
//! next to Folio), [`NoEngine`] (honest "not installed", when the worker is missing) and [`FakeEngine`],
//! a scripted engine reachable ONLY with the debug variable `FOLIO_FAKE_MEETING=1`; it records nothing.
//!
//! The trait is poll-based: the UI calls [`MeetingEngine::poll`] on a timer and gets the events that
//! happened since. Times are milliseconds from the start of the recording, pauses excluded.

use crate::meeting::{BookmarkType, Segment};

/// A step of the processing that follows "Detener" (the processing view shows them in order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Transcribe,
    Speakers,
    /// «Reconocer voces conocidas»: the app compares the speakers' prints with the notebook's saved voices
    /// (`voices.rs`). Never fed by the engine.
    Voices,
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
    /// No microphone at all.
    NoMic,
    /// A device stopped answering while recording (unplugged, disabled). `mic`: which one. The rest goes
    /// on and the engine tries to open it again.
    DeviceLost { mic: bool, detail: String },
    /// A lost device records again.
    DeviceBack { mic: bool },
    /// The transcription model is not on this computer yet.
    ModelMissing { name: String, size_mb: u32 },
    /// The engine process stopped and was started again; the recording goes on from the audio kept.
    Restarted,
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
    /// How many people the calendar event invited, as a hint for separating the voices of the system audio
    /// (soft: a high count is harmless). `None`: unknown. Filled by `meet_begin`.
    pub expected_speakers: Option<usize>,
    /// Only record: Quill Cloud hears it afterwards (`meet_far.rs`). No model is needed.
    pub far: bool,
}

/// Something that happened since the last poll.
#[derive(Clone, Debug, PartialEq)]
pub enum EngineEvent {
    /// Input levels, 0..=1.
    Level {
        mic: f32,
        system: f32,
        /// While the microphone is muted: how loud it is (never recorded), for "you are talking muted".
        muted_mic: Option<f32>,
    },
    /// The line being spoken now; it changes until a `Final` replaces it.
    Partial { speaker: String, text: String },
    /// A settled turn.
    Final(Segment),
    /// The engine added a bookmark by itself (a global shortcut, the popup).
    Bookmark { at_ms: i64, kind: BookmarkType, label: String },
    /// Processing progress after stop: `fraction` 0..=1, or `None` when it cannot be measured.
    Progress { step: Step, fraction: Option<f32>, detail: String },
    /// A non-fatal problem; recording goes on.
    Problem(EngineError),
    /// One voice print per separated speaker of the system track (protocol 7), just before `Finished`. An older
    /// engine never sends it: then no voice is recognised.
    Voices(Vec<folio_meeting::proto::VoicePrint>),
    /// Processing finished: the whole transcript, the audio path (inside the notebook's attachments or
    /// the engine's folder) and the length.
    Finished { segments: Vec<Segment>, audio: Option<String>, duration_ms: i64 },
    /// A recording with [`StartConfig::far`] stopped, and is kept as a session to finish with [`MeetingEngine::recover`].
    Recorded { session: String, duration_ms: i64 },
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
    /// The page and `meeting_note` block the recording was for, when the engine was told.
    pub page_id: Option<String>,
    pub block_id: Option<String>,
    /// When the recording began (Unix ms), if known.
    pub started_ms: Option<i64>,
    /// Quill Cloud was to hear it, and there is some left.
    pub far: bool,
}

/// What the user chose in Settings for the engine (model and devices).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct EngineChoice {
    /// Let the engine pick the model for this computer.
    pub auto_model: bool,
    /// Model id when not automatic (`folio_meeting::models::CATALOG`).
    pub model: String,
    /// What is usually spoken (ISO code; `None`: it is found out).
    pub language: Option<String>,
    /// Device names; empty = the system default.
    pub mic: String,
    pub system: String,
    /// Separate the voices of the system track at the end (when its models are on disk).
    pub speakers: bool,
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
    /// The recording's bookmarks as the app has them now (types and notes), kept with the recording so
    /// that a recovered meeting has them as they were.
    fn set_marks(&mut self, _marks: &[crate::meeting::Bookmark]) {}
    /// Mute (`on`) or unmute one track while recording: `mic` = the microphone, else the system output.
    /// A muted track keeps its timeline but records silence (nothing of it is kept or transcribed) and
    /// reports level 0. Survives pause/resume and a worker restart; ignored for a track not recorded.
    fn set_muted(&mut self, mic: bool, on: bool);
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
    /// Where the sessions are, when a meeting's kept audio can be put there to be transcribed again.
    fn sessions(&self) -> Option<std::path::PathBuf> {
        None
    }
    /// Forget a recovered recording the user does not want.
    fn discard(&mut self, session_id: &str);
    /// The model and devices chosen in Settings (before `status` and `start`).
    fn set_choice(&mut self, _choice: EngineChoice) {}
    /// Facts kept with the recording so a crash can be recovered into the right page.
    fn set_meta(&mut self, _meta: serde_json::Value) {}
    /// Name of the model that transcribed the last finished recording.
    fn model_name(&self) -> Option<String> {
        None
    }
    /// The finished recording's audio is stored in the notebook: drop the engine's own copy.
    fn release(&mut self) {}
    /// Levels only, before recording (the pre-flight sheet): `Some((mic, system))` opens (or re-targets)
    /// the devices of the current [`EngineChoice`] that are switched on; `None` closes them. Nothing is
    /// recorded, kept or transcribed. Cheap to call again with the same value.
    fn set_monitor(&mut self, _on: Option<(bool, bool)>) {}
    /// The latest (mic, system) levels 0..=1 of the monitor; `None` while not monitoring or before the
    /// first measurement.
    fn monitor_levels(&mut self) -> Option<(f32, f32)> {
        None
    }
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
    fn set_muted(&mut self, _: bool, _: bool) {}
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

/// The engine for this run: the fake one only when `FOLIO_FAKE_MEETING=1` is set; else the worker when
/// `folio-meeting-worker.exe` is next to Folio (`data_dir` holds its models and recordings); else [`NoEngine`].
pub fn engine_for_run(data_dir: Option<&std::path::Path>) -> Box<dyn MeetingEngine> {
    if fake_enabled() {
        return Box::new(crate::engine_fake::FakeEngine::new(1.0));
    }
    match (crate::engine_worker::worker_exe(), data_dir) {
        (Some(exe), Some(dir)) => Box::new(crate::engine_worker::WorkerEngine::new(exe, dir)),
        _ => Box::new(NoEngine),
    }
}

/// The debug switch. The only place it is read.
pub fn fake_enabled() -> bool {
    std::env::var("FOLIO_FAKE_MEETING").as_deref() == Ok("1")
}

