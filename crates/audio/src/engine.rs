//! Whisper inference engine: the model is loaded once and lives on a dedicated thread.
//! Callers submit jobs and receive results over a channel; submission never blocks on inference.

use anyhow::{anyhow, Result};
use crossbeam_channel::Sender;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub model_path: PathBuf,
    /// Inference threads (0 = physical cores minus two, min 2).
    pub threads: usize,
    /// Try the GPU backend when one is compiled in (`gpu-vulkan` / `gpu-metal` / `cuda` features);
    /// falls back to CPU automatically if it fails to initialise.
    pub use_gpu: bool,
    /// GPU index (env `FOLIO_GPU_DEVICE` overrides the default 0). An invalid index makes whisper.cpp fall back to CPU.
    pub gpu_device: i32,
}

impl EngineConfig {
    pub fn new(model_path: impl Into<PathBuf>) -> Self {
        Self { model_path: model_path.into(), threads: 0, use_gpu: true, gpu_device: std::env::var("FOLIO_GPU_DEVICE").ok().and_then(|s| s.parse().ok()).unwrap_or(0) }
    }
}

/// Captures whisper.cpp / ggml log lines (installed once) so the app can learn which backend/device was really chosen.
mod logcap {
    use std::sync::{Mutex, Once};
    static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static ONCE: Once = Once::new();
    struct Cap;
    impl log::Log for Cap {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }
        fn log(&self, r: &log::Record) {
            let s = format!("{}", r.args());
            if std::env::var_os("FOLIO_WHISPER_LOG").is_some() {
                eprint!("{s}");
            }
            let mut l = LINES.lock().unwrap();
            if l.len() < 4000 {
                l.push(s.trim_end().to_string());
            }
        }
        fn flush(&self) {}
    }
    pub fn install() {
        ONCE.call_once(|| {
            let _ = log::set_logger(&Cap).map(|_| log::set_max_level(log::LevelFilter::Info));
            whisper_rs::install_logging_hooks();
        });
    }
    pub fn mark() -> usize {
        LINES.lock().unwrap().len()
    }
    pub fn since(m: usize) -> Vec<String> {
        let l = LINES.lock().unwrap();
        l[m.min(l.len())..].to_vec()
    }
}

/// Work out (backend, device) from the log lines produced while loading a model.
fn backend_from_log(lines: &[String]) -> (Option<String>, Option<String>) {
    let mut backend = None;
    let mut idx: Option<String> = None;
    for l in lines {
        if let Some(rest) = l.split("using ").nth(1) {
            if l.contains("whisper_backend_init_gpu") {
                if let Some(b) = rest.split_whitespace().next() {
                    backend = Some(b.to_string()); // e.g. "Vulkan0"
                    idx = Some(b.chars().filter(|c| c.is_ascii_digit()).collect());
                }
            }
        }
    }
    let device = backend.as_ref().and_then(|b| {
        let name = b.trim_end_matches(|c: char| c.is_ascii_digit()).to_lowercase();
        let i = idx.clone().unwrap_or_default();
        lines.iter().find(|l| l.starts_with(&format!("ggml_{name}: {i} = "))).map(|l| {
            l.split(" = ").nth(1).unwrap_or("").split(" | ").next().unwrap_or("").to_string()
        })
    });
    (backend.map(|b| b.trim_end_matches(|c: char| c.is_ascii_digit()).to_lowercase()), device)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    /// Live hypothesis; low priority, droppable, may be aborted when a final arrives.
    Partial,
    /// Completed segment; FIFO, never dropped.
    Final,
}

pub struct Job {
    pub id: u64,
    pub kind: JobKind,
    /// 16 kHz mono f32.
    pub audio: Vec<f32>,
    /// Text of previous segments, passed as the decoder prompt.
    pub prompt: Option<String>,
    /// ISO code, or None to auto-detect.
    pub language: Option<String>,
    /// Ignore whisper's own cross-call context (what the old fixed-chunk CLI effectively did).
    pub no_context: bool,
    /// Treat output as one segment without timestamps (fast path for VAD-cut audio).
    pub single_segment: bool,
    /// Shrink the encoder window to the audio length (faster, used for partials).
    pub short_audio_ctx: bool,
    /// Drop segments whisper itself flags as "no speech".
    pub filter_no_speech: bool,
    pub reply: Sender<JobResult>,
}

#[derive(Debug, Clone)]
pub struct JobResult {
    pub id: u64,
    pub kind: JobKind,
    pub text: String,
    pub language: Option<String>,
    pub infer_ms: f64,
    pub audio_ms: f64,
    pub aborted: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct EngineInfo {
    pub model: String,
    pub load_ms: f64,
    pub threads: usize,
    pub system_info: String,
    pub gpu: bool,
    /// Human-readable backend actually in use, e.g. "cpu", "vulkan", "metal", "cpu (gpu init failed: ...)".
    pub backend: String,
    /// GPU device name when a GPU backend is active.
    pub device: Option<String>,
}

/// GPU backend this binary was compiled with, if any.
pub const fn compiled_gpu_backend() -> Option<&'static str> {
    if cfg!(feature = "gpu-vulkan") {
        Some("vulkan")
    } else if cfg!(feature = "gpu-metal") || cfg!(target_os = "macos") {
        Some("metal")
    } else if cfg!(feature = "cuda") {
        Some("cuda")
    } else {
        None
    }
}

#[derive(Default)]
struct Queues {
    finals: VecDeque<Job>,
    partial: Option<Job>,
    shutdown: bool,
    running_partial: bool,
}

struct Shared {
    q: Mutex<Queues>,
    cv: Condvar,
    abort_partial: AtomicBool,
    dropped_partials: AtomicU64,
}

pub struct Engine {
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
    pub info: EngineInfo,
}

impl Engine {
    /// Load the model (blocking; call from a worker thread in an app) and start the inference thread.
    pub fn load(cfg: EngineConfig) -> Result<Arc<Engine>> {
        if !Path::new(&cfg.model_path).exists() {
            return Err(anyhow!("model not found: {}", cfg.model_path.display()));
        }
        let threads = if cfg.threads > 0 {
            cfg.threads
        } else {
            let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
            (n / 2).saturating_sub(1).max(2) // logical/2 = physical cores (SMT), minus 1 for the app
        };
        let shared = Arc::new(Shared {
            q: Mutex::new(Queues::default()),
            cv: Condvar::new(),
            abort_partial: AtomicBool::new(false),
            dropped_partials: AtomicU64::new(0),
        });
        let (ready_tx, ready_rx) = crossbeam_channel::bounded::<Result<(f64, String, Option<String>), String>>(1);
        let sh = shared.clone();
        let path = cfg.model_path.clone();
        let use_gpu = cfg.use_gpu;
        let gpu_device = cfg.gpu_device;
        let handle = std::thread::Builder::new()
            .name("folio-whisper".into())
            .spawn(move || {
                let t0 = Instant::now();
                logcap::install();
                let mark = logcap::mark();
                let want_gpu = use_gpu && compiled_gpu_backend().is_some();
                let mut backend = String::from("cpu");
                let mut ctx = None;
                if want_gpu {
                    let mut p = WhisperContextParameters::default();
                    p.use_gpu(true);
                    p.gpu_device(gpu_device);
                    match WhisperContext::new_with_params(&path, p) {
                        Ok(c) => {
                            backend = compiled_gpu_backend().unwrap().to_string();
                            ctx = Some(c);
                        }
                        Err(e) => backend = format!("cpu (gpu init failed: {e})"),
                    }
                } else if use_gpu {
                    backend = "cpu (no GPU backend compiled in)".into();
                }
                let ctx = match ctx {
                    Some(c) => c,
                    None => {
                        let mut p = WhisperContextParameters::default();
                        p.use_gpu(false);
                        match WhisperContext::new_with_params(&path, p) {
                            Ok(c) => c,
                            Err(e) => {
                                let _ = ready_tx.send(Err(format!("load failed: {e}")));
                                return;
                            }
                        }
                    }
                };
                let mut state = match ctx.create_state() {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!("state failed: {e}")));
                        return;
                    }
                };
                // warm-up: first inference compiles GPU pipelines / touches weights; keep that out of the first segment
                {
                    let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
                    p.set_n_threads(threads as i32);
                    p.set_language(Some("en"));
                    p.set_print_progress(false);
                    p.set_print_realtime(false);
                    p.set_print_timestamps(false);
                    p.set_single_segment(true);
                    p.set_no_timestamps(true);
                    let _ = state.full(p, &vec![0.0f32; 16_000]);
                }
                let (b, device) = backend_from_log(&logcap::since(mark));
                if want_gpu && backend == compiled_gpu_backend().unwrap() {
                    // whisper.cpp silently falls back to CPU when the requested device does not exist; trust its log
                    match b {
                        Some(b) => backend = b,
                        None => backend = "cpu (gpu requested but whisper.cpp selected none)".into(),
                    }
                }
                let _ = ready_tx.send(Ok((t0.elapsed().as_secs_f64() * 1000.0, backend, device)));
                worker_loop(&sh, &mut state, threads);
            })?;
        let (load_ms, backend, device) = ready_rx.recv().map_err(|e| anyhow!("engine thread died: {e}"))?.map_err(|e| anyhow!(e))?;
        Ok(Arc::new(Engine {
            shared,
            thread: Mutex::new(Some(handle)),
            info: EngineInfo {
                model: cfg.model_path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
                load_ms,
                threads,
                system_info: whisper_rs::print_system_info().to_string(),
                gpu: !backend.starts_with("cpu"),
                backend,
                device,
            },
        }))
    }

    /// Queue a job. Non-blocking. Partials replace any older pending partial.
    pub fn submit(&self, job: Job) {
        let mut q = self.shared.q.lock().unwrap();
        match job.kind {
            JobKind::Final => {
                q.finals.push_back(job);
                if q.running_partial {
                    self.shared.abort_partial.store(true, Ordering::SeqCst);
                }
            }
            JobKind::Partial => {
                if q.partial.replace(job).is_some() {
                    self.shared.dropped_partials.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        self.shared.cv.notify_one();
    }

    /// True when nothing is queued or running (used to avoid piling up partial requests).
    pub fn is_idle(&self) -> bool {
        let q = self.shared.q.lock().unwrap();
        q.finals.is_empty() && q.partial.is_none() && !q.running_partial
    }

    pub fn pending_finals(&self) -> usize {
        self.shared.q.lock().unwrap().finals.len()
    }

    pub fn dropped_partials(&self) -> u64 {
        self.shared.dropped_partials.load(Ordering::Relaxed)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shared.q.lock().unwrap().shutdown = true;
        self.shared.abort_partial.store(true, Ordering::SeqCst);
        self.shared.cv.notify_all();
        if let Some(h) = self.thread.lock().unwrap().take() {
            let _ = h.join();
        }
    }
}

fn worker_loop(sh: &Arc<Shared>, state: &mut whisper_rs::WhisperState, threads: usize) {
    loop {
        let job = {
            let mut q = sh.q.lock().unwrap();
            loop {
                if q.shutdown {
                    return;
                }
                if let Some(j) = q.finals.pop_front() {
                    break j;
                }
                if let Some(j) = q.partial.take() {
                    q.running_partial = true;
                    sh.abort_partial.store(false, Ordering::SeqCst);
                    break j;
                }
                q = sh.cv.wait(q).unwrap();
            }
        };
        let res = run_job(sh, state, &job, threads);
        sh.q.lock().unwrap().running_partial = false;
        let _ = job.reply.send(res);
    }
}

fn run_job(sh: &Arc<Shared>, state: &mut whisper_rs::WhisperState, job: &Job, threads: usize) -> JobResult {
    let t0 = Instant::now();
    let audio_ms = job.audio.len() as f64 / 16.0;
    let mut res = JobResult {
        id: job.id,
        kind: job.kind,
        text: String::new(),
        language: None,
        infer_ms: 0.0,
        audio_ms,
        aborted: false,
        error: None,
    };
    // whisper.cpp rejects input under ~1 s: pad with silence
    let mut padded;
    let audio: &[f32] = if job.audio.len() < 17_600 {
        padded = job.audio.clone();
        padded.resize(17_600, 0.0);
        &padded
    } else {
        &job.audio
    };

    let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    p.set_n_threads(threads as i32);
    p.set_translate(false);
    p.set_print_special(false);
    p.set_print_progress(false);
    p.set_print_realtime(false);
    p.set_print_timestamps(false);
    p.set_no_context(job.no_context);
    p.set_single_segment(job.single_segment);
    p.set_no_timestamps(job.single_segment);
    p.set_suppress_blank(true);
    p.set_suppress_nst(true);
    p.set_no_speech_thold(0.6);
    match job.language.as_deref() {
        Some(l) if l != "auto" => p.set_language(Some(l)),
        _ => {
            p.set_language(None);
            p.set_detect_language(true);
        }
    }
    if let Some(pr) = job.prompt.as_deref() {
        if !pr.is_empty() {
            p.set_initial_prompt(pr);
        }
    }
    if job.short_audio_ctx {
        let frames = (audio.len() as f32 / 320.0) as i32; // 50 encoder frames per second
        let ctx = (((frames + 128) / 64) * 64).clamp(256, 1500);
        p.set_audio_ctx(ctx);
    }
    if job.kind == JobKind::Partial {
        let sh2 = sh.clone();
        p.set_abort_callback_safe(move || sh2.abort_partial.load(Ordering::Relaxed));
    }
    match state.full(p, audio) {
        Ok(_) => {}
        Err(e) => {
            if job.kind == JobKind::Partial && sh.abort_partial.load(Ordering::Relaxed) {
                res.aborted = true;
            } else {
                res.error = Some(format!("{e}"));
            }
            res.infer_ms = t0.elapsed().as_secs_f64() * 1000.0;
            return res;
        }
    }
    if job.kind == JobKind::Partial && sh.abort_partial.load(Ordering::Relaxed) {
        res.aborted = true;
        res.infer_ms = t0.elapsed().as_secs_f64() * 1000.0;
        return res;
    }
    let mut text = String::new();
    for seg in state.as_iter() {
        if job.filter_no_speech && seg.no_speech_probability() > 0.7 {
            continue;
        }
        if let Ok(s) = seg.to_str_lossy() {
            text.push_str(&s);
        }
    }
    res.text = text.trim().to_string();
    let lid = state.full_lang_id_from_state();
    res.language = whisper_rs::get_lang_str(lid).map(|s| s.to_string());
    res.infer_ms = t0.elapsed().as_secs_f64() * 1000.0;
    res
}
