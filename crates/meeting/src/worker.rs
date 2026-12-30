//! The worker's command loop: reads commands (one JSON per line), runs one session at a time on its own
//! thread, writes events (one JSON per line). The binary (`folio-meeting-worker`) only supplies Whisper.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use crate::proto::{Command, Event, Gpu, Lane, PROTOCOL, ProblemKind, Source, SpeakerModels, WakeArgs, WorkerStatus};
use crate::session::{self, Config, Ctl, Emit, Split};
use crate::source::{AudioSource, FileSource};
use crate::speakers::DiarLoader;
use crate::transcribe::Loader;
use crate::wake::{LessonAt, Voice};

/// What the binary provides.
pub struct Backend {
    pub version: String,
    /// `vulkan` when compiled with a GPU backend.
    pub gpu_backend: Option<String>,
    pub gpus: Box<dyn Fn() -> Vec<Gpu> + Send + Sync>,
    pub threads: u32,
    /// A loader for `model` (on the GPU when `gpu`).
    pub loader: Box<dyn Fn(PathBuf, bool) -> Loader + Send + Sync>,
    /// A loader for a model that only writes the partial lines (`None`: this worker has none).
    pub live: Option<Box<dyn Fn(PathBuf) -> Loader + Send + Sync>>,
    /// A loader for the speaker models (`None`: this worker cannot separate speakers).
    pub diarizer: Option<Box<dyn Fn(SpeakerModels) -> DiarLoader + Send + Sync>>,
    /// An ear for the wake phrase (`None`: this worker cannot).
    pub wake: Option<WakeLoader>,
    /// The same, to learn a voice: what it is given is the models folder.
    pub teach: Option<TeachLoader>,
}

/// Given the microphone at 16 kHz, piece by piece: when it has just been said, how long ago (samples) it was ending.
pub type Ear = Box<dyn FnMut(&[i16]) -> Option<usize>>;
pub type WakeLoader = Arc<dyn Fn(&WakeArgs) -> Result<Ear, String> + Send + Sync>;
/// How it goes, and the voice once it is learnt.
pub type Teacher = Box<dyn FnMut(&[i16]) -> (LessonAt, Option<Voice>)>;
pub type TeachLoader = Arc<dyn Fn(&std::path::Path) -> Result<Teacher, String> + Send + Sync>;

/// An event writer shared by the command loop and the session thread.
pub fn emitter(out: Box<dyn Write + Send>) -> Emit {
    let out = Mutex::new(out);
    Arc::new(move |e: Event| {
        if let Ok(mut o) = out.lock() {
            let mut l = e.to_line();
            l.push('\n');
            let _ = o.write_all(l.as_bytes());
            let _ = o.flush();
        }
    })
}

struct Running {
    ctl: Option<Sender<Ctl>>,
    busy: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    monitor: Option<Monitor>,
    wake: Option<Listening>,
}

fn open_source(source: &Source) -> Result<Box<dyn AudioSource>, (ProblemKind, String)> {
    match source.clone() {
        Source::Devices { mic, system } => crate::capture::DeviceSource::open(mic, system).map(|s| Box::new(s) as Box<dyn AudioSource>),
        Source::Files { mic, system, speed } => FileSource::open(mic.as_deref(), system.as_deref(), speed).map(|s| Box::new(s) as Box<dyn AudioSource>).map_err(|e| (ProblemKind::Unexpected, e)),
    }
}

/// Levels only, before recording: the audio is measured and dropped; nothing is written, kept or
/// transcribed. Its devices are closed when it is stopped (dropped).
struct Monitor {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Monitor {
    fn start(source: Source, emit: Emit) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let st = stop.clone();
        let thread = std::thread::Builder::new()
            .name("folio-monitor".into())
            .spawn(move || {
                match open_source(&source) {
                    Ok(mut src) => {
                        let (mic, system) = src.names();
                        emit(Event::Monitoring { mic, system });
                        while !st.load(Ordering::SeqCst) {
                            std::thread::sleep(web_time::Duration::from_millis(100));
                            // problems (privacy switch, lost device) are the recording's business
                            let p = src.pull();
                            emit(Event::MonitorLevel { mic: crate::dsp::meter(crate::dsp::rms(&p.mic)), system: crate::dsp::meter(crate::dsp::rms(&p.system)) });
                        }
                        drop(src);
                    }
                    Err((_, m)) => emit(Event::Log { message: format!("monitor: {m}") }),
                }
                emit(Event::Monitoring { mic: None, system: None });
            })
            .expect("spawn monitor");
        Self { stop, thread: Some(thread) }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The microphone, only for «Oye Quill»: the last seconds live here and are overwritten. When it has been said they wait, with the
/// microphone still open, for whoever dictates ([`Listening::hand_over`]); [`WAITS`] later, or when it is stopped (dropped), all of it
/// is dropped.
struct Listening {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<Option<Said>>>,
}

/// What was said after the phrase, and the microphone it goes on coming from.
struct Said {
    sound: Vec<f32>,
    src: Box<dyn AudioSource>,
}

/// The phrase is told later than it is said: more than this never has to be looked back for.
const KEPT: usize = 4 * crate::source::RATE as usize;
/// How much of what is kept may still be the end of the phrase.
const TAIL: usize = crate::source::RATE as usize * 7 / 20;
const WAITS: web_time::Duration = web_time::Duration::from_secs(5);

/// What was kept first, and then the microphone.
impl AudioSource for Said {
    fn pull(&mut self) -> crate::source::Pull {
        let mut p = self.src.pull();
        if !self.sound.is_empty() {
            p.mic.splice(0..0, std::mem::take(&mut self.sound));
            p.system = vec![0.0; p.mic.len()];
        }
        p
    }

    fn names(&self) -> (Option<String>, Option<String>) {
        self.src.names()
    }
}

fn only_mic(s: Source) -> Source {
    match s {
        Source::Devices { mic, .. } => Source::Devices { mic: Some(mic.unwrap_or_default()), system: None },
        f => f,
    }
}

impl Listening {
    /// Learns a voice instead: nothing waits when it ends.
    fn learn(a: WakeArgs, load: Option<TeachLoader>, emit: Emit) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let st = stop.clone();
        let thread = std::thread::Builder::new()
            .name("folio-learn".into())
            .spawn(move || {
                let run = || {
                    let mut teacher = load.ok_or_else(|| "this worker has no wake phrase".to_string()).and_then(|l| l(&a.models)).map_err(|e| (ProblemKind::ModelLoad, e))?;
                    let mut src = open_source(&only_mic(a.source))?;
                    emit(Event::Waking { mic: src.names().0, error: None, kind: None });
                    while !st.load(Ordering::SeqCst) {
                        std::thread::sleep(web_time::Duration::from_millis(100));
                        let mut p = src.pull();
                        if let Some(e) = p.problems.drain(..).find(|(k, _)| *k != ProblemKind::Recovered) {
                            return Err(e);
                        }
                        let (at, voice) = teacher(&p.mic.iter().map(|s| crate::dsp::to_i16(*s)).collect::<Vec<_>>());
                        emit(Event::Lesson(at));
                        if let Some(voice) = voice {
                            emit(Event::Learnt { voice });
                            break;
                        }
                        if p.ended {
                            break;
                        }
                    }
                    Ok(())
                };
                let (kind, error) = run().err().unzip();
                emit(Event::Waking { mic: None, error, kind });
                None
            })
            .expect("spawn learn");
        Self { stop, thread: Some(thread) }
    }

    fn start(a: WakeArgs, load: Option<WakeLoader>, emit: Emit) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let st = stop.clone();
        let thread = std::thread::Builder::new()
            .name("folio-wake".into())
            .spawn(move || {
                // the model first: the microphone is not open for nothing
                let ear = load.ok_or_else(|| "this worker has no wake phrase".to_string()).and_then(|l| l(&a)).map_err(|e| (ProblemKind::ModelLoad, e));
                let r = ear.and_then(|mut ear| {
                    let mut src = open_source(&only_mic(a.source))?;
                    emit(Event::Waking { mic: src.names().0, error: None, kind: None });
                    let mut last: Vec<f32> = Vec::new();
                    let mut heard: Option<web_time::Instant> = None;
                    while !st.load(Ordering::SeqCst) {
                        if heard.is_some_and(|t| t.elapsed() >= WAITS) {
                            return Ok(None);
                        }
                        std::thread::sleep(web_time::Duration::from_millis(if heard.is_some() { 20 } else { 100 }));
                        let mut p = src.pull();
                        if let Some(e) = p.problems.drain(..).find(|(k, _)| *k != ProblemKind::Recovered)
                            && heard.is_none()
                        {
                            return Err(e);
                        }
                        last.extend(&p.mic);
                        if heard.is_some() {
                            continue;
                        }
                        if let Some(back) = ear(&p.mic.iter().map(|s| crate::dsp::to_i16(*s)).collect::<Vec<_>>()) {
                            last.drain(..last.len().saturating_sub(back.min(KEPT)));
                            heard = Some(web_time::Instant::now());
                            emit(Event::Heard);
                        } else if p.ended {
                            return Ok(None);
                        } else if last.len() > 2 * KEPT {
                            last.drain(..last.len() - KEPT);
                        }
                    }
                    Ok(heard.map(|_| Said { sound: last, src }))
                });
                let (said, e) = match r {
                    Ok(s) => (s, None),
                    Err(e) => (None, Some(e)),
                };
                if said.is_none() {
                    let (kind, error) = e.unzip();
                    emit(Event::Waking { mic: None, error, kind });
                }
                said
            })
            .expect("spawn wake");
        Self { stop, thread: Some(thread) }
    }

    /// What has been said since the phrase, if it was and nobody has waited too long.
    fn hand_over(mut self) -> Option<Said> {
        self.stop.store(true, Ordering::SeqCst);
        self.thread.take()?.join().ok().flatten()
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Who hears that it ended may ask for another at once: by then nothing is going on.
fn free_at_end(emit: Emit, busy: Arc<AtomicBool>) -> Emit {
    Arc::new(move |e| {
        if matches!(e, Event::Recorded { .. } | Event::Finished { .. }) {
            busy.store(false, Ordering::SeqCst);
        }
        emit(e)
    })
}

/// Serve commands until `shutdown` or the end of `input`. On the end of input a recording is finished
/// cleanly (its audio and journal complete) before returning.
pub fn serve(input: impl BufRead, emit: Emit, backend: Backend) {
    let backend = Arc::new(backend);
    let mut run = Running { ctl: None, busy: Arc::new(AtomicBool::new(false)), thread: None, monitor: None, wake: None };
    for line in input.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let cmd = match serde_json::from_str::<Command>(&line) {
            Ok(c) => c,
            Err(e) => {
                emit(Event::Log { message: format!("invalid command: {e}") });
                continue;
            }
        };
        match cmd {
            Command::Hello => emit(Event::Hello { version: backend.version.clone(), protocol: PROTOCOL, gpu_backend: backend.gpu_backend.clone(), pid: std::process::id() }),
            Command::Ping => emit(Event::Pong),
            Command::Status => {
                let (e, b) = (emit.clone(), backend.clone());
                std::thread::spawn(move || {
                    let (mics, outputs) = crate::capture::list_devices();
                    e(Event::Status(WorkerStatus { mics, outputs, gpus: (b.gpus)(), gpu_backend: b.gpu_backend.clone(), mic_consent: crate::sys::mic_consent(), threads: b.threads }));
                });
            }
            Command::Start(a) => {
                if run.busy.load(Ordering::SeqCst) {
                    emit(Event::Failed { kind: ProblemKind::Unexpected, message: folio_i18n::tr!("meet-lib-already-recording") });
                    continue;
                }
                if !a.far && !a.model.is_file() {
                    emit(Event::Failed { kind: ProblemKind::ModelMissing, message: folio_i18n::tr!("meet-lib-model-missing", path = a.model.display().to_string()) });
                    continue;
                }
                // the session owns the devices from here
                run.monitor = None;
                let said = run.wake.take().filter(|_| a.after_wake).and_then(Listening::hand_over);
                let (mic, system) = match &a.source {
                    Source::Devices { mic, system } => (mic.is_some(), system.is_some()),
                    Source::Files { mic, system, .. } => (mic.is_some(), system.is_some()),
                };
                let before = if said.is_some() { TAIL } else { 0 };
                let source = match said.map_or_else(|| open_source(&a.source), |s| Ok(Box::new(s) as Box<dyn AudioSource>)) {
                    Ok(s) => s,
                    Err((kind, message)) => {
                        emit(Event::Failed { kind, message });
                        continue;
                    }
                };
                let names = source.names();
                let cfg = Config {
                    dir: a.dir.clone(),
                    resume: a.resume,
                    language: a.language.clone(),
                    live: a.live,
                    model_name: a.model_name.clone(),
                    meta: a.meta.clone(),
                    mic: mic && names.0.is_some(),
                    system: system && names.1.is_some(),
                    speakers: diar(&backend, a.speakers.clone()),
                    patient: false,
                    far: a.far,
                    quick: crate::models::is_tiny(&a.model),
                    live_loader: a.live_model.clone().filter(|m| a.live && !a.far && m.is_file()).and_then(|m| backend.live.as_ref().map(|l| l(m))),
                };
                let loader = (backend.loader)(a.model.clone(), a.gpu);
                let (tx, rx) = std::sync::mpsc::channel();
                // its own: the one before cannot say that this one ended
                let busy = Arc::new(AtomicBool::new(true));
                run.busy = busy.clone();
                let e = free_at_end(emit.clone(), busy.clone());
                let t = std::thread::Builder::new()
                    .name("folio-session".into())
                    .spawn(move || {
                        if a.after_wake { session::record_spoken(cfg, source, loader, rx, e, before) } else { session::record(cfg, source, loader, rx, e) }
                        busy.store(false, Ordering::SeqCst);
                    })
                    .expect("spawn session");
                run.ctl = Some(tx);
                run.thread = Some(t);
            }
            Command::Recover(a) => {
                if run.busy.load(Ordering::SeqCst) {
                    emit(Event::Failed { kind: ProblemKind::Unexpected, message: folio_i18n::tr!("meet-lib-already-recording") });
                    continue;
                }
                let loader = (backend.loader)(a.model.clone(), a.gpu);
                let speakers = diar(&backend, a.speakers.clone());
                // its own: the one before cannot say that this one ended
                let busy = Arc::new(AtomicBool::new(true));
                run.busy = busy.clone();
                let e = free_at_end(emit.clone(), busy.clone());
                run.ctl = None;
                run.thread = Some(std::thread::spawn(move || {
                    session::recover(&a.dir, loader, a.language.clone(), a.model_name.clone(), speakers, e);
                    busy.store(false, Ordering::SeqCst);
                }));
            }
            Command::Pause => send(&run, Ctl::Pause),
            Command::Resume => send(&run, Ctl::Resume),
            Command::Bookmark { kind } => send(&run, Ctl::Bookmark(kind)),
            Command::Marks { marks } => send(&run, Ctl::Marks(marks)),
            Command::Mute { lane, on } => send(&run, Ctl::Mute(lane, on)),
            Command::Meta { meta } => send(&run, Ctl::Meta(meta)),
            Command::Stop => send(&run, Ctl::Stop),
            Command::Monitor { source } => {
                // the old one closes its devices before the new one opens them
                run.monitor = None;
                if let Some(s) = source {
                    run.monitor = Some(Monitor::start(s, emit.clone()));
                }
            }
            Command::Wake { listen } => {
                run.wake = None;
                if let Some(a) = listen {
                    run.wake = Some(if a.learn { Listening::learn(a, backend.teach.clone(), emit.clone()) } else { Listening::start(a, backend.wake.clone(), emit.clone()) });
                }
            }
            Command::Shutdown => break,
        }
    }
    // end of input or shutdown: a recording stops and finishes (dropping the control channel stops it)
    run.monitor = None;
    run.wake = None;
    run.ctl = None;
    if let Some(t) = run.thread.take() {
        let _ = t.join();
    }
}

/// The speaker models' loader when asked for and the files are there.
fn diar(backend: &Backend, m: Option<SpeakerModels>) -> Option<Split> {
    let m = m.filter(|m| m.segmentation.is_file() && m.embedding.is_file())?;
    backend.diarizer.as_ref().map(|f| (Lane::System, f(m)))
}

fn send(run: &Running, c: Ctl) {
    if let Some(tx) = &run.ctl {
        let _ = tx.send(c);
    }
}
