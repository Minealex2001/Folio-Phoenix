//! The real [`MeetingEngine`]: a client of `folio-meeting-worker.exe` (next to `folio.exe`), which
//! records and transcribes in its own process so that a crash in whisper.cpp or a driver cannot take
//! Folio down. Commands go to its stdin and events come back on its stdout, one JSON object per line
//! (`folio_meeting::proto`).
//!
//! - The process is started on first use, without a console window, inside a Job Object that kills it
//!   when Folio exits (even when Folio itself crashes). It runs at below-normal priority.
//! - Recordings are written by the worker to `<data dir>/meetings/sessions/<id>/` (10-second WAV
//!   segments and a journal, plaintext, outside the notebook). When a meeting finishes, the app stores
//!   `audio.wav` as a notebook attachment (encrypted when the notebook is) and [`MeetingEngine::release`]
//!   deletes the session folder. A folder left behind by a crash is offered for recovery.
//! - Restart policy: if the worker dies while recording, it is started again and continues the same
//!   session (`resume`); while finishing, it recovers it from the journal. A third crash within two
//!   minutes ends the session with an error; its audio stays on disk for recovery.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use web_time::{Duration, Instant};

use folio_meeting::journal;
use folio_meeting::models::ModelSpec;
use folio_meeting::proto::{Command as Cmd, Event, Lane, ProblemKind, RecoverArgs, Source, StartArgs, Step as WStep, WakeArgs, WorkerStatus};
use folio_meeting::wake::{LessonAt, Voice};
use serde_json::{Value, json};

use crate::diag;

use crate::engine::{EngineChoice, EngineError, EngineEvent, EngineStatus, MeetingEngine, ModelInfo, Recoverable, StartConfig, Step};
use crate::meeting::{BookmarkType, Segment};
use crate::meeting_models::{self, ModelState};

pub const EXE: &str = if cfg!(windows) { "folio-meeting-worker.exe" } else { "folio-meeting-worker" };

/// The worker next to Folio's executable (`FOLIO_MEETING_WORKER` overrides it), if it is there.
pub fn worker_exe() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("FOLIO_MEETING_WORKER").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    let p = std::env::current_exe().ok()?.parent()?.join(EXE);
    p.is_file().then_some(p)
}

/// What the worker last said about this computer (shared with Settings, which has no engine).
#[derive(Clone, Debug, Default)]
pub struct Info {
    pub status: Option<WorkerStatus>,
    pub version: Option<String>,
    /// Protocol version the worker speaks (its `hello`).
    pub protocol: Option<u32>,
    /// The worker could not be started.
    pub broken: Option<String>,
}

static INFO: Mutex<Option<Info>> = Mutex::new(None);

pub fn info() -> Info {
    INFO.lock().unwrap().clone().unwrap_or_default()
}

static PROBING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Fill [`info`] without an engine (Settings): runs `worker --status` once in the background.
pub fn probe_status(exe: PathBuf) {
    if info().status.is_none() {
        probe(exe);
    }
}

fn probe(exe: PathBuf) {
    if PROBING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let mut c = Command::new(&exe);
        c.arg("--status").stdin(Stdio::null()).stderr(Stdio::piped());
        c.env("FOLIO_UI_LANG", folio_i18n::lang().code());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000);
        }
        let t0 = Instant::now();
        match c.output() {
            Ok(o) => {
                log_stderr_text(&String::from_utf8_lossy(&o.stderr));
                let st = String::from_utf8_lossy(&o.stdout).lines().find_map(|l| match serde_json::from_str::<Event>(l) {
                    Ok(Event::Status(s)) => Some(s),
                    _ => None,
                });
                if let Some(s) = st {
                    diag::info(
                        "worker: machine status",
                        &[("gpu", s.gpu_backend.clone().map(diag::text).into()), ("gpus", s.gpus.len().into()), ("mics", s.mics.len().into()), ("outputs", s.outputs.len().into()), ("threads", s.threads.into()), ("ms", diag::since(t0))],
                    );
                    set_info(|i| i.status = Some(s));
                } else {
                    diag::warn("worker: --status gave no state", &[("code", o.status.code().into()), ("stdout_bytes", o.stdout.len().into()), ("ms", diag::since(t0))]);
                }
            }
            Err(e) => {
                diag::error("worker: could not run --status", &[("path", exe.as_path().into()), ("error", diag::err(&e))]);
                set_info(|i| i.broken = Some(folio_i18n::tr!("meet-engine-start-failed", error = e.to_string())))
            }
        }
        PROBING.store(false, std::sync::atomic::Ordering::SeqCst);
    });
}

/// The same again, for what may have been plugged meanwhile: at most each [`AGAIN`].
pub fn look_again(exe: PathBuf) {
    const AGAIN: Duration = Duration::from_secs(20);
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if last.is_none_or(|t| t.elapsed() >= AGAIN) {
        *last = Some(Instant::now());
        probe(exe);
    }
}

fn set_info(f: impl FnOnce(&mut Info)) {
    let mut g = INFO.lock().unwrap();
    f(g.get_or_insert_with(Info::default));
}

struct Proc {
    child: Child,
    stdin: ChildStdin,
    /// `None` = the worker's output ended (it exited or crashed).
    rx: Receiver<Option<Event>>,
    _job: Option<Arc<folio_meeting::sys::KillJob>>,
}

impl Proc {
    fn spawn(exe: &Path, job: Option<Arc<folio_meeting::sys::KillJob>>) -> std::io::Result<Self> {
        let mut c = Command::new(exe);
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // the worker writes its messages in the interface language it is started with (not part of the protocol)
        c.env("FOLIO_UI_LANG", folio_i18n::lang().code());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            c.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = c.spawn()?;
        #[cfg(windows)]
        if let Some(j) = &job {
            use std::os::windows::io::AsRawHandle;
            j.assign(child.as_raw_handle());
        }
        let out = child.stdout.take().ok_or_else(|| std::io::Error::other("no stdout"))?;
        let stdin = child.stdin.take().ok_or_else(|| std::io::Error::other("no stdin"))?;
        if let Some(err) = child.stderr.take() {
            // whisper.cpp's loading log (backend, device) and, if it dies, its panic message: the transcript
            // goes by stdout (NDJSON), never by stderr.
            std::thread::Builder::new().name("reuniones-worker-stderr".into()).spawn(move || {
                for l in BufReader::new(err).lines() {
                    let Ok(l) = l else { break };
                    log_stderr_line(&l);
                }
            })?;
        }
        diag::info("worker: started", &[("path", exe.into()), ("pid", child.id().into()), ("expected_protocol", folio_meeting::proto::PROTOCOL.into())]);
        let (tx, rx) = channel();
        let pid = child.id();
        std::thread::Builder::new().name("folio-worker-read".into()).spawn(move || {
            let mut bad = 0u32;
            for l in BufReader::new(out).lines() {
                let Ok(l) = l else { break };
                match serde_json::from_str::<Event>(&l) {
                    Ok(e) => {
                        if tx.send(Some(e)).is_err() {
                            return;
                        }
                    }
                    Err(e) => {
                        // only the kind of error and the length: the line could carry transcribed text
                        bad += 1;
                        if bad <= 20 {
                            diag::warn("worker: unparseable line", &[("pid", pid.into()), ("bytes", l.len().into()), ("error_line", e.line().into()), ("column", e.column().into())]);
                        }
                    }
                }
            }
            let _ = tx.send(None);
        })?;
        Ok(Self { child, stdin, rx, _job: job })
    }

    fn send(&mut self, c: &Cmd) -> bool {
        let Ok(mut l) = serde_json::to_string(c) else {
            diag::warn("worker: could not serialize a command", &[("command", cmd_name(c).into())]);
            return false;
        };
        l.push('\n');
        match self.stdin.write_all(l.as_bytes()).and_then(|_| self.stdin.flush()) {
            Ok(()) => {
                if !matches!(c, Cmd::Status) {
                    diag::debug("worker: command sent", &[("command", cmd_name(c).into()), ("bytes", l.len().into())]);
                }
                true
            }
            Err(e) => {
                diag::warn("worker: could not send a command", &[("command", cmd_name(c).into()), ("pid", self.child.id().into()), ("error", diag::err(&e))]);
                false
            }
        }
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.send(&Cmd::Shutdown);
        // a short grace to finish cleanly, then it is killed (the job would kill it with Folio anyway)
        let end = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < end {
            if let Ok(Some(st)) = self.child.try_wait() {
                diag::info("worker: exited", &[("pid", self.child.id().into()), ("code", st.code().into()), ("clean", true.into())]);
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        diag::warn("worker: did not exit in time, killing it", &[("pid", self.child.id().into()), ("wait_ms", 1500.into())]);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A worker that only waits for «Oye Quill» (`crate::assist`). When it has heard it, [`WorkerEngine::after`] goes on with the same
/// process: the microphone is already open there and what was said meanwhile is in its memory.
pub struct Listener {
    proc: Proc,
    ask: Option<WakeArgs>,
}

/// What a [`Listener`] tells.
#[derive(Clone, Debug, PartialEq)]
pub enum Ear {
    Open,
    Heard,
    /// How the learning of a voice goes, and the voice.
    Lesson(LessonAt),
    Learnt(Voice),
    /// The microphone is closed, and why.
    Shut(Option<ProblemKind>),
    /// The worker is of an older Folio.
    Old,
    /// The process ended.
    Dead,
}

impl Listener {
    /// `voice`: it answers only to it. `learn`: it does not wait for the phrase, it learns who says it.
    pub fn start(exe: &Path, models: PathBuf, source: Source, voice: Option<Voice>, learn: bool) -> std::io::Result<Self> {
        let mut proc = Proc::spawn(exe, folio_meeting::sys::KillJob::new().map(Arc::new))?;
        proc.send(&Cmd::Hello);
        Ok(Self { proc, ask: Some(WakeArgs { source, models, sensitivity: Default::default(), voice, learn }) })
    }

    pub fn poll(&mut self) -> Vec<Ear> {
        let mut out = Vec::new();
        loop {
            match self.proc.rx.try_recv() {
                Ok(Some(Event::Hello { version, protocol, .. })) => {
                    set_info(|i| (i.version, i.protocol) = (Some(version), Some(protocol)));
                    if protocol < 12 {
                        out.push(Ear::Old);
                    } else if let Some(a) = self.ask.take() {
                        self.proc.send(&Cmd::Wake { listen: Some(a) });
                        // (the first dictation has to know if there is a graphics card)
                        if info().status.is_none() {
                            self.proc.send(&Cmd::Status);
                        }
                    }
                }
                Ok(Some(Event::Status(s))) => set_info(|i| i.status = Some(s)),
                Ok(Some(Event::Waking { mic: Some(_), .. })) => out.push(Ear::Open),
                Ok(Some(Event::Waking { error, kind, .. })) => {
                    if let Some(e) = error {
                        diag::warn("assistant: the wake phrase cannot be listened for", &[("kind", diag::text(format!("{kind:?}"))), ("error", diag::text(&e))]);
                    }
                    out.push(Ear::Shut(kind));
                }
                Ok(Some(Event::Heard)) => out.push(Ear::Heard),
                Ok(Some(Event::Lesson(a))) => out.push(Ear::Lesson(a)),
                Ok(Some(Event::Learnt { voice })) => out.push(Ear::Learnt(voice)),
                Ok(Some(_)) => {}
                Ok(None) | Err(TryRecvError::Disconnected) => {
                    out.push(Ear::Dead);
                    return out;
                }
                Err(TryRecvError::Empty) => return out,
            }
        }
    }

    /// To end the process takes its time.
    pub fn close(self) {
        crate::threads::spawn(move || drop(self));
    }
}

/// The name of a command for the log (never its arguments: they hold titles and paths).
fn cmd_name(c: &Cmd) -> &'static str {
    match c {
        Cmd::Start(_) => "start",
        Cmd::Recover(_) => "recover",
        Cmd::Pause => "pause",
        Cmd::Resume => "resume",
        Cmd::Stop => "stop",
        Cmd::Shutdown => "shutdown",
        Cmd::Status => "status",
        Cmd::Mute { .. } => "mute",
        Cmd::Monitor { .. } => "monitor",
        Cmd::Bookmark { .. } => "bookmark",
        Cmd::Marks { .. } => "marks",
        Cmd::Meta { .. } => "meta",
        Cmd::Wake { .. } => "wake",
        _ => "otra",
    }
}

/// One line of the worker's stderr (whisper.cpp / ggml loading log, a Rust panic message): to the log, as
/// a warning when it looks like a failure.
fn log_stderr_line(l: &str) {
    let l = l.trim();
    if l.is_empty() {
        return;
    }
    let low = l.to_lowercase();
    if ["panic", "error", "fail", "fatal", "cannot", "exception", "abort"].iter().any(|k| low.contains(k)) {
        diag::warn("worker: stderr", &[("line", diag::text(l))]);
    } else {
        diag::debug("worker: stderr", &[("line", diag::text(l))]);
    }
}

fn log_stderr_text(s: &str) {
    s.lines().take(60).for_each(log_stderr_line);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Recording,
    Stopping,
    /// Finishing a session found on disk.
    Recovering,
}

struct Session {
    id: String,
    dir: PathBuf,
    start: StartArgs,
    mode: Mode,
    paused: bool,
    /// Muted tracks [mic, system]; sent again to a restarted worker.
    muted: [bool; 2],
    elapsed_ms: i64,
    crashes: Vec<Instant>,
    model_name: String,
}

/// Dictation sessions: `<temp>/folio-dictado`, emptied after each one (see `quill::dictation`).
const DICTATION_DIR: &str = "folio-dictado";

/// In the journal of a recording that Quill Cloud is to hear.
pub const META_FAR: &str = "far";

pub struct WorkerEngine {
    exe: PathBuf,
    sessions: PathBuf,
    job: Option<Arc<folio_meeting::sys::KillJob>>,
    proc: Option<Proc>,
    choice: EngineChoice,
    session: Option<Session>,
    /// Set when a session finished: its folder is deleted by `release`.
    finished: Option<(PathBuf, String)>,
    out: Vec<EngineEvent>,
    status_asked: Option<Instant>,
    /// Events read while waiting inside `start`.
    held: Vec<Event>,
    /// The last device lost was the microphone (for the "it records again" card).
    lost_mic: bool,
    /// What the levels monitor was last asked to open (`None`: closed).
    monitor: Option<Source>,
    monitor_levels: Option<(f32, f32)>,
    /// Record from this instead of the chosen devices (dictation's test hook, `quill::dictation`).
    source_override: Option<Source>,
    /// The next session goes on from «Oye Quill».
    after_wake: bool,
}

impl WorkerEngine {
    pub fn new(exe: PathBuf, data_dir: &Path) -> Self {
        meeting_models::init(data_dir);
        let sessions = data_dir.join("meetings").join("sessions");
        journal::sweep(&sessions);
        Self {
            exe,
            sessions,
            job: folio_meeting::sys::KillJob::new().map(Arc::new),
            proc: None,
            choice: EngineChoice { auto_model: true, ..Default::default() },
            session: None,
            finished: None,
            out: Vec::new(),
            status_asked: None,
            held: Vec::new(),
            lost_mic: true,
            monitor: None,
            monitor_levels: None,
            source_override: None,
            after_wake: false,
        }
    }

    /// Dictation in Quill's composer: the same worker, models and devices as Meetings, but its sessions in a
    /// folder of their own (deleted after each one: they never show up as meetings to recover) and, for tests,
    /// another source than the devices.
    /// The folder dictation sessions go in (inside the system's temporary folder).
    pub fn dictation_dir() -> PathBuf {
        std::env::temp_dir().join(DICTATION_DIR)
    }

    pub fn for_dictation(exe: PathBuf, data_dir: &Path, sessions: PathBuf, source: Option<Source>) -> Self {
        let mut e = Self::new(exe, data_dir);
        e.sessions = sessions;
        e.source_override = source;
        e
    }

    /// What was asked after «Oye Quill»: with the process that heard it.
    pub fn after(mut self, l: Listener) -> Self {
        self.proc = Some(l.proc);
        self.after_wake = true;
        self
    }

    /// It is not going to be used: its process takes its time to end.
    pub fn let_go(mut self) {
        if let Some(p) = self.proc.take() {
            crate::threads::spawn(move || drop(p));
        }
    }

    /// The transcription model dictation would use (any one already on disk first) and its state.
    pub fn model_state(&self) -> (&'static ModelSpec, ModelState) {
        let lang = self.choice.language.as_deref();
        let m = self.model(lang);
        let m = meeting_models::any_ready(m, lang).unwrap_or(m);
        (m, meeting_models::state(m))
    }

    fn ensure(&mut self) -> Result<&mut Proc, EngineError> {
        if self.proc.is_none() {
            match Proc::spawn(&self.exe, self.job.clone()) {
                Ok(mut p) => {
                    p.send(&Cmd::Status);
                    self.status_asked = Some(Instant::now());
                    set_info(|i| i.broken = None);
                    self.proc = Some(p);
                }
                Err(e) => {
                    diag::error("worker: could not launch", &[("path", self.exe.as_path().into()), ("error", diag::err(&e))]);
                    let m = folio_i18n::tr!("meet-engine-start-failed", error = e.to_string());
                    set_info(|i| i.broken = Some(m.clone()));
                    return Err(EngineError::Other(m));
                }
            }
        }
        Ok(self.proc.as_mut().unwrap())
    }

    fn send(&mut self, c: &Cmd) {
        if let Ok(p) = self.ensure() {
            p.send(c);
        }
    }

    fn model(&self, lang: Option<&str>) -> &'static ModelSpec {
        let gpus = info().status.map(|s| s.gpus).unwrap_or_default();
        meeting_models::chosen(self.choice.auto_model, &self.choice.model, &gpus, lang)
    }

    fn uses_gpu(&self) -> bool {
        info().status.is_some_and(|s| s.gpu_backend.is_some() && !s.gpus.is_empty())
    }

    /// Read what the worker sent; restart it when it died during a session.
    fn pump(&mut self) {
        let mut evs = std::mem::take(&mut self.held);
        let mut ended = false;
        if let Some(p) = self.proc.as_mut() {
            loop {
                match p.rx.try_recv() {
                    Ok(Some(e)) => evs.push(e),
                    Ok(None) | Err(TryRecvError::Disconnected) => {
                        ended = true;
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
        }
        for e in evs {
            self.handle(e);
        }
        if ended {
            let code = self.proc.as_mut().and_then(|p| p.child.try_wait().ok().flatten());
            diag::warn("worker: its output ended", &[("pid", self.proc.as_ref().map(|p| p.child.id()).into()), ("code", code.and_then(|c| c.code()).into()), ("in_session", self.session.is_some().into())]);
            self.proc = None;
            // a dead worker measures nothing; it is not reopened until the sheet asks for other devices
            self.monitor_levels = None;
            self.crashed();
        }
    }

    fn crashed(&mut self) {
        let Some(s) = self.session.as_mut() else { return };
        let now = Instant::now();
        s.crashes.retain(|t| now.duration_since(*t) < Duration::from_secs(120));
        s.crashes.push(now);
        diag::error("worker: died during a meeting", &[("times_in_2min", s.crashes.len().into()), ("mode", diag::text(format!("{:?}", s.mode))), ("recorded_ms", s.elapsed_ms.into()), ("model", diag::text(&s.model_name))]);
        crate::crash::worker_crashed(s.crashes.len(), info().status.and_then(|st| st.gpu_backend.clone()));
        if s.crashes.len() >= 3 {
            let s = self.session.take().unwrap();
            self.out.push(EngineEvent::Failed(EngineError::Other(folio_i18n::tr!("meet-engine-crashed-repeatedly", time = crate::meeting::clock(s.elapsed_ms)))));
            return;
        }
        if s.start.far && s.mode == Mode::Stopping {
            // all that was recorded is in its folder
            return self.recorded(None);
        }
        let s = self.session.as_mut().unwrap();
        let cmd = match s.mode {
            Mode::Recording => {
                let mut a = s.start.clone();
                a.resume = true;
                Cmd::Start(a)
            }
            Mode::Stopping | Mode::Recovering => Cmd::Recover(RecoverArgs { dir: s.dir.clone(), model: s.start.model.clone(), model_name: s.start.model_name.clone(), gpu: s.start.gpu, language: s.start.language.clone(), speakers: s.start.speakers.clone() }),
        };
        let paused = s.paused && s.mode == Mode::Recording;
        let muted = if s.mode == Mode::Recording { s.muted } else { [false; 2] };
        self.out.push(EngineEvent::Problem(EngineError::Restarted));
        self.send(&cmd);
        if paused {
            self.send(&Cmd::Pause);
        }
        // a muted track stays muted in the new worker
        for (lane, on) in [(Lane::Mic, muted[0]), (Lane::System, muted[1])] {
            if on {
                self.send(&Cmd::Mute { lane, on });
            }
        }
    }

    fn recorded(&mut self, duration_ms: Option<i64>) {
        let Some(s) = self.session.take() else { return };
        let duration_ms = duration_ms.unwrap_or(s.elapsed_ms);
        diag::info("meetings: recorded, to be heard elsewhere", &[("session", diag::text(&s.id)), ("duration_ms", duration_ms.into())]);
        self.out.push(EngineEvent::Recorded { session: s.id, duration_ms });
    }

    fn handle(&mut self, e: Event) {
        match e {
            Event::Recorded { duration_ms } => self.recorded(Some(duration_ms)),
            Event::Hello { version, protocol, gpu_backend, pid } => {
                let f = [("version", diag::text(&version)), ("protocol", protocol.into()), ("expected_protocol", folio_meeting::proto::PROTOCOL.into()), ("gpu", gpu_backend.map(diag::text).into()), ("pid", pid.into())];
                if protocol != folio_meeting::proto::PROTOCOL {
                    diag::warn("worker: protocol version mismatch", &f);
                } else {
                    diag::info("worker: hello", &f);
                }
                set_info(|i| {
                    i.version = Some(version);
                    i.protocol = Some(protocol);
                })
            }
            Event::Status(st) => set_info(|i| i.status = Some(st)),
            Event::Started { .. } | Event::Pong => {}
            Event::Ready { backend, device, model, load_ms } => {
                diag::info("meetings: model ready", &[("model", diag::text(&model)), ("backend", diag::text(&backend)), ("device", device.map(diag::text).into()), ("load_ms", load_ms.into())]);
            }
            Event::Level { t_ms, mic, system, muted_mic } => {
                if let Some(s) = self.session.as_mut() {
                    s.elapsed_ms = t_ms;
                }
                self.out.push(EngineEvent::Level { mic, system, muted_mic });
            }
            Event::Partial { lane, text, .. } => self.out.push(EngineEvent::Partial { speaker: lane.speaker().into(), text }),
            Event::Final(l) => self.out.push(EngineEvent::Final(Segment { end_ms: Some(l.end_ms), start_ms: Some(l.start_ms), speaker: l.who().to_string(), text: l.text })),
            Event::Bookmark { at_ms, kind, label } => {
                // only a recovered session sends its bookmarks back (live ones are added by the app)
                if self.session.as_ref().is_some_and(|s| s.mode == Mode::Recovering) {
                    self.out.push(EngineEvent::Bookmark { at_ms, kind: BookmarkType::parse(Some(&kind)), label });
                }
            }
            Event::Progress { step, done, total } => {
                let (st, detail) = match step {
                    WStep::Transcribe => (Step::Transcribe, folio_i18n::tr!("meet-engine-progress-chunks", done = done as i64, total = total as i64)),
                    WStep::Speakers if total > 1 => (Step::Speakers, folio_i18n::tr!("meet-engine-separating-voices")),
                    WStep::Speakers => (Step::Speakers, folio_i18n::tr!("meet-engine-lanes")),
                    WStep::Audio => (Step::Speakers, folio_i18n::tr!("meet-engine-saving-audio")),
                };
                if let Some(s) = self.session.as_mut()
                    && s.mode == Mode::Recording
                {
                    s.mode = Mode::Stopping;
                }
                self.out.push(EngineEvent::Progress { step: st, fraction: Some(if total == 0 { 1.0 } else { done as f32 / total as f32 }), detail });
            }
            Event::Problem { kind, message, free_mb } => {
                diag::warn("meetings: engine warning", &[("kind", diag::text(format!("{kind:?}"))), ("message", diag::text(&message)), ("free_mb", free_mb.into())]);
                let p = match problem(kind, &message, free_mb) {
                    Some(EngineError::DeviceBack { .. }) => EngineError::DeviceBack { mic: self.lost_mic },
                    Some(p) => p,
                    None => return,
                };
                if let EngineError::DeviceLost { mic, .. } = &p {
                    self.lost_mic = *mic;
                }
                self.out.push(EngineEvent::Problem(p));
            }
            // «Voces conocidas» consumes these (wip); until then only counted.
            Event::Voices { voices } => {
                // sizes only: never a name (the labels are «Hablante N») nor a vector
                let dims = voices.first().map(|v| v.vector.len()).unwrap_or(0);
                diag::info("meetings: voice prints received", &[("speakers", voices.len().into()), ("dims", dims.into()), ("model", voices.first().map(|v| diag::text(&v.model)).into())]);
                if self.session.is_some() {
                    self.out.push(EngineEvent::Voices(voices));
                }
            }
            Event::Finished { lines, audio, duration_ms, model } => {
                let Some(s) = self.session.take() else { return };
                diag::info("meetings: engine finished", &[("lines", lines.len().into()), ("duration_ms", duration_ms.into()), ("with_audio", audio.is_some().into()), ("model", diag::text(&model)), ("mode", diag::text(format!("{:?}", s.mode)))]);
                let name = if model.is_empty() { s.model_name.clone() } else { model };
                self.finished = Some((s.dir.clone(), name));
                let segments = lines.into_iter().map(|l| Segment { end_ms: Some(l.end_ms), start_ms: Some(l.start_ms), speaker: l.who().to_string(), text: l.text }).collect();
                self.out.push(EngineEvent::Finished { segments, audio: audio.map(|p| p.to_string_lossy().into_owned()), duration_ms });
            }
            Event::Failed { kind, message } => {
                diag::error("meetings: engine failed", &[("kind", diag::text(format!("{kind:?}"))), ("message", diag::text(&message)), ("in_session", self.session.is_some().into())]);
                if self.session.take().is_some() {
                    self.out.push(EngineEvent::Failed(problem(kind, &message, None).unwrap_or(EngineError::Other(message))));
                }
            }
            // the worker's own notes hold counts and technical errors, never what was said
            Event::Log { message } => {
                let f = [("message", diag::text(&message))];
                if message.starts_with("speakers: ") && (message.contains("falling back") || message.contains("skipped")) {
                    diag::warn("meetings: speaker separation", &f);
                } else if message.starts_with("speakers: ") {
                    diag::info("meetings: speaker separation", &f);
                } else {
                    diag::debug("worker: note", &f);
                }
            }
            Event::Monitoring { mic, system } => {
                if mic.is_none() && system.is_none() {
                    diag::debug("meetings: level monitor closed", &[]);
                } else {
                    diag::debug("meetings: level monitor opened", &[("mic", mic.map(diag::text).into()), ("system_audio", system.map(diag::text).into())]);
                }
            }
            Event::MonitorLevel { mic, system } => {
                if self.monitor.is_some() {
                    self.monitor_levels = Some((mic, system));
                }
            }
            // «Oye Quill»: this engine never asks for it
            Event::Waking { .. } | Event::Heard | Event::Lesson(_) | Event::Learnt { .. } => {}
        }
    }

    fn model_args(&self, lang: Option<&str>) -> Result<(&'static ModelSpec, PathBuf), EngineError> {
        let mut m = self.model(lang);
        // dictation takes any transcription model already on this computer before asking for a download
        if self.source_override.is_some() || self.sessions.ends_with(DICTATION_DIR) {
            m = meeting_models::any_ready(m, lang).unwrap_or(m);
        }
        if meeting_models::state(m) != ModelState::Ready {
            return Err(EngineError::ModelMissing { name: m.name.into(), size_mb: m.size_mb() });
        }
        let path = meeting_models::path(m).ok_or(EngineError::NotInstalled)?;
        Ok((m, path))
    }
}

/// The speaker models when separation is on and they are on disk.
fn speaker_args(choice: &EngineChoice) -> Option<folio_meeting::proto::SpeakerModels> {
    choice.speakers.then(meeting_models::speaker_models).flatten()
}

/// The UI's error for a worker problem (`None`: nothing to show).
fn problem(kind: ProblemKind, message: &str, free_mb: Option<u64>) -> Option<EngineError> {
    Some(match kind {
        ProblemKind::NoMic => EngineError::NoMic,
        ProblemKind::MicPermission => EngineError::MicPermission,
        ProblemKind::MicLost => EngineError::DeviceLost { mic: true, detail: message.into() },
        ProblemKind::SystemUnavailable => EngineError::SystemAudioUnavailable,
        ProblemKind::SystemLost => EngineError::DeviceLost { mic: false, detail: message.into() },
        ProblemKind::DiskLow => {
            let free = free_mb.unwrap_or(0);
            EngineError::DiskLow { free_mb: free as u32, minutes_left: (free * 1_000_000 / folio_meeting::session::BYTES_PER_MINUTE) as u32 }
        }
        ProblemKind::ModelMissing => EngineError::ModelMissing { name: message.into(), size_mb: 0 },
        ProblemKind::NoGpu => EngineError::NoGpu,
        // which device came back is known from the loss before it (see `handle`)
        ProblemKind::Recovered => EngineError::DeviceBack { mic: true },
        ProblemKind::ModelLoad | ProblemKind::Unexpected => EngineError::Other(message.into()),
    })
}

impl MeetingEngine for WorkerEngine {
    fn name(&self) -> &'static str {
        "worker"
    }

    fn status(&mut self) -> EngineStatus {
        if self.ensure().is_ok() && self.session.is_none() && self.status_asked.is_none_or(|t| t.elapsed() > Duration::from_secs(4)) {
            self.send(&Cmd::Status);
            self.status_asked = Some(Instant::now());
        }
        self.pump();
        build_status(&self.choice)
    }

    fn start(&mut self, cfg: &StartConfig) -> Result<(), EngineError> {
        self.start_session(cfg)
    }

    fn pause(&mut self) {
        self.pause_session()
    }

    fn resume(&mut self) {
        self.resume_session()
    }

    fn bookmark(&mut self, kind: BookmarkType) {
        self.send(&Cmd::Bookmark { kind: kind.stored().into() });
    }

    fn set_marks(&mut self, marks: &[crate::meeting::Bookmark]) {
        // an older worker would only log it: its journal keeps the bookmarks as first made
        if info().protocol.is_some_and(|p| p < 5) || self.session.as_ref().is_none_or(|s| s.mode != Mode::Recording) {
            return;
        }
        let marks = marks.iter().map(|b| folio_meeting::proto::Mark { at_ms: b.at_ms, kind: b.kind.stored().into(), label: b.label.clone() }).collect();
        self.send(&Cmd::Marks { marks });
    }

    fn set_muted(&mut self, mic: bool, on: bool) {
        // a worker older than protocol 4 would keep recording the track: say so instead of pretending
        if info().protocol.is_some_and(|p| p < 4) {
            self.out.push(EngineEvent::Problem(EngineError::Other(folio_i18n::tr!("meet-engine-cannot-mute"))));
            return;
        }
        let lane = if mic { Lane::Mic } else { Lane::System };
        if let Some(s) = self.session.as_mut() {
            if s.mode != Mode::Recording {
                return;
            }
            s.muted[lane.index()] = on;
        }
        self.send(&Cmd::Mute { lane, on });
    }

    fn stop(&mut self) {
        self.stop_session()
    }

    fn poll(&mut self) -> Vec<EngineEvent> {
        self.pump();
        std::mem::take(&mut self.out)
    }

    fn elapsed_ms(&self) -> i64 {
        self.session.as_ref().map(|s| s.elapsed_ms).unwrap_or(0)
    }

    fn recoverable(&mut self) -> Vec<Recoverable> {
        self.list_recoverable()
    }

    fn sessions(&self) -> Option<PathBuf> {
        Some(self.sessions.clone())
    }

    fn recover(&mut self, session_id: &str) -> Result<(), EngineError> {
        self.recover_session(session_id)
    }

    fn discard(&mut self, session_id: &str) {
        if self.session.as_ref().is_some_and(|s| s.id == session_id) || session_id.is_empty() || session_id.contains(['/', '\\', '.']) {
            return;
        }
        match folio_store::fs::remove_dir_all(self.sessions.join(session_id)) {
            Ok(()) => diag::info("meetings: interrupted recording discarded", &[("session", diag::text(session_id))]),
            Err(e) => diag::warn("meetings: could not delete the discarded recording", &[("session", diag::text(session_id)), ("error", diag::err(&e))]),
        }
    }

    fn set_choice(&mut self, choice: EngineChoice) {
        self.choice = choice;
    }

    fn set_meta(&mut self, meta: Value) {
        if let Some(s) = self.session.as_mut() {
            if let (Value::Object(a), Value::Object(b)) = (&mut s.start.meta, &meta) {
                a.extend(b.clone());
            }
            self.send(&Cmd::Meta { meta });
        }
    }

    fn model_name(&self) -> Option<String> {
        self.finished.as_ref().map(|f| f.1.clone())
    }

    fn release(&mut self) {
        if let Some((dir, _)) = self.finished.take()
            && dir.starts_with(&self.sessions)
            // (what is asked after «Oye Quill» has none)
            && folio_store::fs::metadata(&dir).is_ok()
        {
            if let Err(e) = folio_store::fs::remove_dir_all(&dir) {
                diag::warn("meetings: could not delete the session dir", &[("path", dir.as_path().into()), ("error", diag::err(&e))]);
            }
        }
    }

    fn set_monitor(&mut self, on: Option<(bool, bool)>) {
        let want = monitor_source(on.filter(|_| self.session.is_none()), &self.choice);
        if want == self.monitor {
            return;
        }
        // no worker is started just to say "off"
        if want.is_some() || self.proc.is_some() {
            self.send(&Cmd::Monitor { source: want.clone() });
        }
        self.monitor = want;
        self.monitor_levels = None;
    }

    fn monitor_levels(&mut self) -> Option<(f32, f32)> {
        self.pump();
        self.monitor.as_ref().and(self.monitor_levels)
    }
}

/// The devices the monitor opens: those switched on, as chosen in Settings (`""` = the system
/// default). `None` when nothing is on.
fn monitor_source(on: Option<(bool, bool)>, choice: &EngineChoice) -> Option<Source> {
    let (mic, system) = on.filter(|(m, s)| *m || *s)?;
    Some(Source::Devices { mic: mic.then(|| choice.mic.clone()), system: system.then(|| choice.system.clone()) })
}

/// The engine's state as the sheet and Settings show it, from what the worker last said and the
/// models on disk.
pub fn build_status(choice: &EngineChoice) -> EngineStatus {
    {
        let inf = info();
        if let Some(b) = inf.broken {
            return EngineStatus { problems: vec![EngineError::Other(b)], ..EngineStatus::not_installed() };
        }
        let st = inf.status.unwrap_or_default();
        let m = meeting_models::chosen(choice.auto_model, &choice.model, &st.gpus, choice.language.as_deref());
        let ready = meeting_models::state(m) == ModelState::Ready;
        let gpu = st.gpu_backend.is_some() && !st.gpus.is_empty();
        let mut problems = Vec::new();
        if st.mic_consent == Some(false) {
            problems.push(EngineError::MicPermission);
        }
        let known = info().status.is_some();
        if known && st.mics.is_empty() {
            problems.push(EngineError::NoMic);
        }
        if known && !gpu {
            problems.push(EngineError::NoGpu);
        }
        if !ready {
            problems.push(EngineError::ModelMissing { name: m.name.into(), size_mb: m.size_mb() });
        }
        // the system default first (as the worker lists them); the chosen one is in the preferences
        let pick = |list: &[folio_meeting::proto::Device], _want: &str| -> Vec<String> { list.iter().map(|d| d.name.clone()).collect() };
        let hardware = if !known {
            Some(folio_i18n::tr!("meet-engine-checking"))
        } else if let Some(g) = st.gpus.first().filter(|_| gpu) {
            Some(format!("{} · {} GB · Vulkan", g.name, (g.vram_mb as f64 / 1024.0).round()))
        } else {
            Some(folio_i18n::tr!("meet-engine-hardware-cpu", threads = st.threads as i64))
        };
        EngineStatus {
            installed: true,
            mic_devices: pick(&st.mics, &choice.mic),
            system_devices: pick(&st.outputs, &choice.system),
            model: Some(ModelInfo { name: m.name.into(), size_mb: m.size_mb(), ready, uses_gpu: gpu && m.id != folio_meeting::models::tiny().id }),
            hardware,
            problems,
        }
    }
}

impl WorkerEngine {
    fn start_session(&mut self, cfg: &StartConfig) -> Result<(), EngineError> {
        self.pump();
        if self.session.is_some() {
            return Err(EngineError::Other(folio_i18n::tr!("meet-engine-already-recording")));
        }
        // (whoever only records needs no model)
        let (name, model) = if cfg.far { (String::new(), PathBuf::new()) } else { self.model_args(cfg.language.as_deref()).map(|(m, p)| (m.name.to_string(), p))? };
        let gpu = self.uses_gpu();
        let live_model = (cfg.live_transcript && !cfg.far && !folio_meeting::models::is_tiny(&model))
            .then(|| meeting_models::live(self.model(cfg.language.as_deref()), cfg.language.as_deref()))
            .flatten()
            .filter(|m| meeting_models::state(m) == ModelState::Ready)
            .and_then(meeting_models::path);
        // the worker closes the monitor itself before it opens the devices for the session
        self.monitor = None;
        self.monitor_levels = None;
        let id = format!("{}-{}", chrono_stamp(), &crate::ids::uuid_v4()[..8]);
        let dir = self.sessions.join(&id);
        let dev = |on: bool, want: &str| on.then(|| want.to_string());
        let start = StartArgs {
            dir: dir.clone(),
            resume: false,
            source: match self.source_override.clone().or_else(files_source) {
                Some(s) => {
                    diag::warn("meetings: recording from files (FOLIO_MEETING_FILES), not from devices", &[]);
                    s
                }
                None => Source::Devices { mic: dev(cfg.mic, &self.choice.mic), system: dev(cfg.system, &self.choice.system) },
            },
            model,
            model_name: name.clone(),
            gpu,
            language: cfg.language.clone(),
            live: cfg.live_transcript && !cfg.far,
            live_model,
            meta: {
                let mut meta = json!({ "title": cfg.title });
                if let Some(n) = cfg.expected_speakers {
                    meta[folio_meeting::proto::META_EXPECTED_SPEAKERS] = n.into();
                }
                if cfg.far {
                    meta[META_FAR] = true.into();
                }
                meta
            },
            speakers: speaker_args(&self.choice).filter(|_| !cfg.far),
            far: cfg.far,
            after_wake: std::mem::take(&mut self.after_wake),
        };
        if let Source::Devices { mic, system } = &start.source {
            diag::info(
                "meetings: opening devices",
                &[
                    ("mic", mic.clone().map(|d| if d.is_empty() { diag::text("(default)") } else { diag::text(d) }).into()),
                    ("system_audio", system.clone().map(|d| if d.is_empty() { diag::text("(default)") } else { diag::text(d) }).into()),
                    ("model", diag::text(&name)),
                    ("far", cfg.far.into()),
                    ("gpu", gpu.into()),
                    ("language", start.language.clone().map(diag::text).into()),
                    ("split_speakers", start.speakers.is_some().into()),
                    ("session", diag::text(&id)),
                ],
            );
        }
        let t_start = Instant::now();
        self.ensure()?.send(&Cmd::Start(start.clone()));
        // wait for the devices to open (a fraction of a second) so a missing microphone fails here
        let end = Instant::now() + Duration::from_secs(3);
        loop {
            let Some(p) = self.proc.as_mut() else { return Err(EngineError::Other(folio_i18n::tr!("meet-engine-closed-at-start"))) };
            match p.rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Some(Event::Started { .. })) => {
                    diag::info("meetings: devices opened", &[("ms", diag::since(t_start))]);
                    break;
                }
                Ok(Some(Event::Failed { kind, message })) => {
                    diag::error("meetings: engine could not start", &[("kind", diag::text(format!("{kind:?}"))), ("message", diag::text(&message)), ("ms", diag::since(t_start))]);
                    return Err(problem(kind, &message, None).unwrap_or(EngineError::Other(message)));
                }
                Ok(Some(e)) => self.held.push(e),
                Ok(None) => {
                    diag::error("meetings: worker died while starting", &[("ms", diag::since(t_start))]);
                    self.proc = None;
                    return Err(EngineError::Other(folio_i18n::tr!("meet-engine-closed-at-start")));
                }
                Err(_) => {
                    // slow devices: carry on, problems arrive through poll
                    diag::warn("meetings: devices are slow to open (3 s)", &[("session", diag::text(&id))]);
                    break;
                }
            }
        }
        self.finished = None;
        self.session = Some(Session { id, dir, start, mode: Mode::Recording, paused: false, muted: [false; 2], elapsed_ms: 0, crashes: Vec::new(), model_name: name });
        Ok(())
    }

    fn pause_session(&mut self) {
        if let Some(s) = self.session.as_mut() {
            s.paused = true;
        }
        self.send(&Cmd::Pause);
    }

    fn resume_session(&mut self) {
        if let Some(s) = self.session.as_mut() {
            s.paused = false;
        }
        self.send(&Cmd::Resume);
    }

    fn stop_session(&mut self) {
        if let Some(s) = self.session.as_mut() {
            s.mode = Mode::Stopping;
        }
        self.send(&Cmd::Stop);
    }

    fn list_recoverable(&mut self) -> Vec<Recoverable> {
        let current = self.session.as_ref().map(|s| s.id.clone());
        journal::list(&self.sessions)
            .into_iter()
            .filter(|(id, _)| Some(id) != current.as_ref())
            .filter_map(|(id, dir)| {
                let st = journal::read(&dir).ok()?;
                let s = |k: &str| st.meta.get(k).and_then(Value::as_str).filter(|v| !v.is_empty()).map(str::to_string);
                let title = st.title();
                Some(Recoverable {
                    session_id: id,
                    title: if title.is_empty() { folio_i18n::tr!("meet-engine-untitled") } else { title },
                    kept_ms: st.finished.as_ref().map(|f| f.0).or(st.stopped).unwrap_or_else(|| st.recorded_ms()),
                    far: st.meta.get(META_FAR).is_some_and(|v| v == true) && st.finished.is_none() && folio_meeting::far::left_ms(&st) > 0,
                    page_id: s("pageId"),
                    block_id: s("blockId"),
                    started_ms: st.meta.get("startedMs").and_then(Value::as_i64).or((st.created_ms > 0).then_some(st.created_ms)),
                })
            })
            .collect()
    }

    fn recover_session(&mut self, session_id: &str) -> Result<(), EngineError> {
        self.pump();
        if self.session.is_some() {
            return Err(EngineError::Other(folio_i18n::tr!("meet-engine-another-running")));
        }
        let dir = self.sessions.join(session_id);
        let st = journal::read(&dir).map_err(|e| {
            diag::warn("meetings: cannot read the recording journal", &[("session", diag::text(session_id)), ("error", diag::err(&e))]);
            EngineError::Other(folio_i18n::tr!("meet-engine-read-recording", error = e.to_string()))
        })?;
        let kept = st.recorded_ms();
        let (name, model) = if st.far_until > 0 && folio_meeting::far::left_ms(&st) == 0 {
            // Quill Cloud heard it all: the audio and the lines are left to be put together
            (folio_llm::ProviderKind::Cloud.label().to_string(), PathBuf::new())
        } else {
            let m = meeting_models::any_ready(self.model(st.language.as_deref()), st.language.as_deref()).ok_or_else(|| {
                let m = self.model(st.language.as_deref());
                EngineError::ModelMissing { name: m.name.into(), size_mb: m.size_mb() }
            })?;
            (m.name.to_string(), meeting_models::path(m).ok_or(EngineError::NotInstalled)?)
        };
        let gpu = self.uses_gpu();
        let speakers = speaker_args(&self.choice);
        diag::info("meetings: recovering in the engine", &[("session", diag::text(session_id)), ("kept_ms", kept.into()), ("model", diag::text(&name)), ("gpu", gpu.into()), ("split_speakers", speakers.is_some().into())]);
        let args = RecoverArgs { dir: dir.clone(), model: model.clone(), model_name: name.clone(), gpu, language: st.language.clone(), speakers: speakers.clone() };
        self.ensure()?.send(&Cmd::Recover(args));
        let start = StartArgs { dir: dir.clone(), resume: false, source: Source::Devices { mic: None, system: None }, model, model_name: name.clone(), gpu, language: st.language, live: false, live_model: None, meta: st.meta, speakers, far: false, after_wake: false };
        self.finished = None;
        self.session = Some(Session { id: session_id.into(), dir, start, mode: Mode::Recovering, paused: false, muted: [false; 2], elapsed_ms: kept, crashes: Vec::new(), model_name: name });
        Ok(())
    }

}

/// Debug and tests only: `FOLIO_MEETING_FILES=<mic.wav>|<system.wav>[|speed]` makes the real engine record from
/// these files (in real time) instead of the devices, so the whole path can be checked without a
/// microphone. Never set in normal runs.
fn files_source() -> Option<Source> {
    let v = std::env::var("FOLIO_MEETING_FILES").ok()?;
    let mut it = v.split('|');
    let (m, s) = (it.next()?, it.next()?);
    let speed = it.next().and_then(|x| x.trim().parse().ok()).unwrap_or(1.0);
    let p = |x: &str| (!x.trim().is_empty()).then(|| PathBuf::from(x.trim()));
    Some(Source::Files { mic: p(m), system: p(s), speed })
}

/// `20261210-143005` (UTC) for session folder names: sortable and readable.
fn chrono_stamp() -> String {
    let s = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (y, m, d) = folio_store::queries::civil_from_days(s.div_euclid(86_400));
    let t = s.rem_euclid(86_400);
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", t / 3600, t / 60 % 60, t % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_problems_become_the_ui_cards() {
        assert_eq!(problem(ProblemKind::NoMic, "", None), Some(EngineError::NoMic));
        assert_eq!(problem(ProblemKind::DiskLow, "", Some(1_728)), Some(EngineError::DiskLow { free_mb: 1_728, minutes_left: 300 }));
        assert!(matches!(problem(ProblemKind::MicLost, "Yeti dejó de responder", None), Some(EngineError::DeviceLost { mic: true, .. })));
        assert!(matches!(problem(ProblemKind::SystemLost, "x", None), Some(EngineError::DeviceLost { mic: false, .. })));
        assert_eq!(chrono_stamp().len(), 15);
    }

    /// The real worker next to the test binary's target (built by `./x.ps1 worker`), a model and the
    /// TTS meeting (see crates/meeting-worker/tests): `FOLIO_TEST_MODEL`, `FOLIO_TEST_AUDIO`. Skipped otherwise.
    fn real_inputs() -> Option<(PathBuf, PathBuf, PathBuf)> {
        let model = PathBuf::from(std::env::var_os("FOLIO_TEST_MODEL")?);
        let audio = PathBuf::from(std::env::var_os("FOLIO_TEST_AUDIO")?);
        let exe = std::env::current_exe().ok()?.ancestors().map(|d| d.join(EXE)).find(|p| p.is_file())?;
        (exe.is_file() && model.is_file() && audio.join("mic.wav").is_file()).then_some((exe, model, audio))
    }

    fn engine_with(exe: PathBuf, model: &Path, data: &Path) -> WorkerEngine {
        // the model is copied into the engine's models folder under its catalogue name
        let models = data.join("models");
        folio_store::fs::create_dir_all(&models).unwrap();
        folio_store::fs::copy(model, models.join("ggml-base-q8_0.bin")).unwrap();
        let mut e = WorkerEngine::new(exe, data);
        e.set_choice(EngineChoice { auto_model: false, model: "base-q8_0".into(), ..Default::default() });
        e
    }

    fn run_until(e: &mut WorkerEngine, secs: u64, mut f: impl FnMut(&EngineEvent) -> bool) -> Vec<EngineEvent> {
        let end = Instant::now() + Duration::from_secs(secs);
        let mut all = Vec::new();
        while Instant::now() < end {
            for ev in e.poll() {
                let stop = f(&ev);
                all.push(ev);
                if stop {
                    return all;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("timed out: {:?}", all.iter().filter(|e| !matches!(e, EngineEvent::Level { .. })).collect::<Vec<_>>());
    }

    #[test]
    fn the_real_worker_records_from_files_survives_a_crash_and_releases_its_folder() {
        let Some((exe, model, audio)) = real_inputs() else {
            eprintln!("skipped: no worker next to {:?} / FOLIO_TEST_MODEL / FOLIO_TEST_AUDIO", std::env::current_exe().ok());
            return;
        };
        let data = tempfile::tempdir().unwrap();
        let mut e = engine_with(exe, &model, data.path());
        // SAFETY: the only test that sets this variable.
        unsafe { std::env::set_var("FOLIO_MEETING_FILES", format!("{}|{}|3", audio.join("mic.wav").display(), audio.join("sys.wav").display())) };
        let st = e.status();
        assert!(st.installed && st.model.as_ref().is_some_and(|m| m.ready), "{st:?}");
        let cfg = StartConfig { title: "Prueba".into(), language: Some("es".into()), mic: true, system: true, live_transcript: true, expected_speakers: None, far: false };
        e.start(&cfg).unwrap();
        unsafe { std::env::remove_var("FOLIO_MEETING_FILES") };
        e.set_meta(json!({"pageId": "p1", "blockId": "b1"}));
        // the first lines arrive while "recording"
        run_until(&mut e, 60, |ev| matches!(ev, EngineEvent::Final(_)));
        // past the first 10 s segment on disk
        while e.elapsed_ms() < 11_500 {
            e.poll();
            std::thread::sleep(Duration::from_millis(50));
        }
        // the worker dies (as a crash in a driver would): the engine starts it again and goes on
        let pid = e.proc.as_ref().unwrap().child.id();
        e.proc.as_mut().unwrap().child.kill().unwrap();
        eprintln!("killed worker {pid}");
        run_until(&mut e, 30, |ev| matches!(ev, EngineEvent::Problem(EngineError::Restarted)));
        let ev = run_until(&mut e, 60, |ev| matches!(ev, EngineEvent::Level { .. }));
        assert!(!ev.is_empty());
        // wait until the files are fully played (33 s at x3 = 11 s), then stop
        std::thread::sleep(Duration::from_secs(12));
        e.stop();
        let ev = run_until(&mut e, 120, |ev| matches!(ev, EngineEvent::Finished { .. } | EngineEvent::Failed(_)));
        let Some(EngineEvent::Finished { segments, audio: Some(a), duration_ms }) = ev.last().cloned() else { panic!("{:?}", ev.last()) };
        eprintln!("{} lines, {duration_ms} ms after a crash", segments.len());
        // the 10 s segment on disk before the crash, then the files played again from the start by the
        // restarted worker (a microphone would simply go on)
        assert!(duration_ms > 40_000, "audio before and after the crash is kept: {duration_ms}");
        assert!(segments.iter().any(|s| s.speaker == "Tú") && segments.iter().any(|s| s.speaker == "Otros"));
        let words = segments.iter().map(|s| s.text.to_lowercase()).collect::<Vec<_>>().join(" ");
        assert!(words.contains("migración") && words.contains("proceso aparte"), "{words}");
        let dir = PathBuf::from(&a).parent().unwrap().to_path_buf();
        assert!(dir.starts_with(data.path().join("meetings").join("sessions")));
        assert_eq!(e.model_name().as_deref(), Some("Whisper Base"));
        assert!(e.recoverable().iter().any(|r| r.page_id.as_deref() == Some("p1")), "until it is stored it stays recoverable");
        e.release();
        assert!(!dir.exists(), "the plaintext copy is deleted once stored");
        assert!(e.recoverable().is_empty());
    }

    #[test]
    fn the_monitor_opens_only_the_sources_switched_on_with_the_chosen_devices() {
        let c = EngineChoice { mic: "Yeti".into(), ..Default::default() };
        assert_eq!(monitor_source(Some((true, false)), &c), Some(Source::Devices { mic: Some("Yeti".into()), system: None }));
        assert_eq!(monitor_source(Some((false, true)), &c), Some(Source::Devices { mic: None, system: Some(String::new()) }));
        assert_eq!(monitor_source(Some((false, false)), &c), None);
        assert_eq!(monitor_source(None, &c), None);
    }

    #[test]
    fn a_missing_worker_is_not_found() {
        // SAFETY: tests that read this variable do not run concurrently with a writer of it.
        unsafe { std::env::set_var("FOLIO_MEETING_WORKER", "C:\\nonexistent\\folio-meeting-worker.exe") };
        assert!(worker_exe().is_none());
        unsafe { std::env::remove_var("FOLIO_MEETING_WORKER") };
    }
}