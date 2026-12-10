//! The worker's command loop: reads commands (one JSON per line), runs one session at a time on its own
//! thread, writes events (one JSON per line). The binary (`folio-meeting-worker`) only supplies Whisper.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use crate::proto::{Command, Event, Gpu, PROTOCOL, ProblemKind, Source, WorkerStatus};
use crate::session::{self, Config, Ctl, Emit};
use crate::source::{AudioSource, FileSource};
use crate::transcribe::Loader;

/// What the binary provides.
pub struct Backend {
    pub version: String,
    /// `vulkan` when compiled with a GPU backend.
    pub gpu_backend: Option<String>,
    pub gpus: Box<dyn Fn() -> Vec<Gpu> + Send + Sync>,
    pub threads: u32,
    /// A loader for `model` (on the GPU when `gpu`).
    pub loader: Box<dyn Fn(PathBuf, bool) -> Loader + Send + Sync>,
}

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
}

/// Serve commands until `shutdown` or the end of `input`. On the end of input a recording is finished
/// cleanly (its audio and journal complete) before returning.
pub fn serve(input: impl BufRead, emit: Emit, backend: Backend) {
    let backend = Arc::new(backend);
    let mut run = Running { ctl: None, busy: Arc::new(AtomicBool::new(false)), thread: None };
    for line in input.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let cmd = match serde_json::from_str::<Command>(&line) {
            Ok(c) => c,
            Err(e) => {
                emit(Event::Log { message: format!("orden no válida: {e}") });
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
                    emit(Event::Failed { kind: ProblemKind::Unexpected, message: "Ya hay una grabación en marcha.".into() });
                    continue;
                }
                if !a.model.is_file() {
                    emit(Event::Failed { kind: ProblemKind::ModelMissing, message: format!("Falta el modelo {}", a.model.display()) });
                    continue;
                }
                let (mic, system) = match &a.source {
                    Source::Devices { mic, system } => (mic.is_some(), system.is_some()),
                    Source::Files { mic, system, .. } => (mic.is_some(), system.is_some()),
                };
                let source: Result<Box<dyn AudioSource>, (ProblemKind, String)> = match a.source.clone() {
                    Source::Devices { mic, system } => crate::capture::DeviceSource::open(mic, system).map(|s| Box::new(s) as Box<dyn AudioSource>),
                    Source::Files { mic, system, speed } => FileSource::open(mic.as_deref(), system.as_deref(), speed).map(|s| Box::new(s) as Box<dyn AudioSource>).map_err(|e| (ProblemKind::Unexpected, e)),
                };
                let source = match source {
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
                };
                let loader = (backend.loader)(a.model.clone(), a.gpu);
                let (tx, rx) = std::sync::mpsc::channel();
                let busy = run.busy.clone();
                busy.store(true, Ordering::SeqCst);
                let e = emit.clone();
                let t = std::thread::Builder::new()
                    .name("folio-session".into())
                    .spawn(move || {
                        session::record(cfg, source, loader, rx, e);
                        busy.store(false, Ordering::SeqCst);
                    })
                    .expect("spawn session");
                run.ctl = Some(tx);
                run.thread = Some(t);
            }
            Command::Recover(a) => {
                if run.busy.load(Ordering::SeqCst) {
                    emit(Event::Failed { kind: ProblemKind::Unexpected, message: "Ya hay una grabación en marcha.".into() });
                    continue;
                }
                let loader = (backend.loader)(a.model.clone(), a.gpu);
                let busy = run.busy.clone();
                busy.store(true, Ordering::SeqCst);
                let e = emit.clone();
                run.ctl = None;
                run.thread = Some(std::thread::spawn(move || {
                    session::recover(&a.dir, loader, a.language.clone(), a.model_name.clone(), e);
                    busy.store(false, Ordering::SeqCst);
                }));
            }
            Command::Pause => send(&run, Ctl::Pause),
            Command::Resume => send(&run, Ctl::Resume),
            Command::Bookmark { kind } => send(&run, Ctl::Bookmark(kind)),
            Command::Meta { meta } => send(&run, Ctl::Meta(meta)),
            Command::Stop => send(&run, Ctl::Stop),
            Command::Shutdown => break,
        }
    }
    // end of input or shutdown: a recording stops and finishes (dropping the control channel stops it)
    run.ctl = None;
    if let Some(t) = run.thread.take() {
        let _ = t.join();
    }
}

fn send(run: &Running, c: Ctl) {
    if let Some(tx) = &run.ctl {
        let _ = tx.send(c);
    }
}
