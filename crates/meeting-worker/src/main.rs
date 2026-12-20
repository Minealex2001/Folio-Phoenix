//! `folio-meeting-worker`: Folio's recorder and transcriber, a separate process so that a crash in
//! whisper.cpp, ggml or a GPU driver cannot take Folio down. Commands on stdin, events on stdout, one
//! JSON object per line (see `folio_meeting::proto`). Diagnostics go to stderr.
//!
//! `--version` prints the version; `--gpus` lists the GPUs whisper.cpp can use.

use std::io::BufReader;
use std::path::PathBuf;
use std::time::Instant;

use folio_meeting::proto::Gpu;
use folio_meeting::transcribe::{Abort, Loader, Ready, Transcriber};
use folio_meeting::worker::{Backend, emitter, serve};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState};

const GPU_BACKEND: Option<&str> = if cfg!(feature = "vulkan") {
    Some("vulkan")
} else if cfg!(feature = "metal") {
    Some("metal")
} else {
    None
};

/// whisper.cpp's log, kept so the backend really chosen can be read from it (and quiet otherwise).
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
            let mut l = LINES.lock().unwrap();
            // Folio reads this process's stderr into its log: the loading lines (backend, device, memory)
            // always, a bounded number of them; the rest only when asked. whisper.cpp's log never carries
            // the transcribed text (that goes by stdout, as events).
            if std::env::var_os("FOLIO_WHISPER_LOG").is_some() {
                eprint!("{s}");
            } else if l.len() < 300 && !s.trim().is_empty() {
                eprintln!("[whisper] {}", s.trim_end());
            }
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

/// Which GPU whisper.cpp picked, from its log ("whisper_backend_init_gpu: using Vulkan0 backend").
fn gpu_from_log(lines: &[String]) -> Option<String> {
    let l = lines.iter().find(|l| l.contains("whisper_backend_init_gpu") && l.contains("using "))?;
    let b = l.split("using ").nth(1)?.split_whitespace().next()?.to_string();
    let name = b.trim_end_matches(|c: char| c.is_ascii_digit()).to_lowercase();
    let idx: String = b.chars().filter(|c| c.is_ascii_digit()).collect();
    let dev = lines
        .iter()
        .find(|l| l.starts_with(&format!("ggml_{name}: {idx} = ")))
        .map(|l| l.split(" = ").nth(1).unwrap_or("").split(" | ").next().unwrap_or("").to_string());
    Some(dev.unwrap_or(b))
}

fn gpus() -> Vec<Gpu> {
    // Both read ggml's generic device registry (ggml-backend.h), never `whisper_rs::vulkan::list_devices`:
    // that one calls `ggml_backend_vk_get_device_count` straight, which throws a C++ exception when the PC
    // has no Vulkan driver (no ICD, or below Vulkan 1.2), and an exception crossing into Rust aborts the
    // worker ("Rust cannot catch foreign exceptions"). The registry builds the Vulkan backend inside a
    // try/catch (`ggml_backend_vk_reg`) and just leaves it out, so such a PC gets no GPUs and the processor.
    // Metal (macOS): one device per Apple GPU; its memory is Metal's `recommendedMaxWorkingSetSize`
    // (ggml-metal-device.m, `ggml_metal_device_get_memory`), on Apple silicon the share of unified memory
    // the GPU may use.
    #[cfg(any(feature = "vulkan", feature = "metal"))]
    {
        logcap::install();
        ggml_gpus()
    }
    #[cfg(not(any(feature = "vulkan", feature = "metal")))]
    Vec::new()
}

/// Every GPU in ggml's device registry (dedicated or integrated), with its usable memory.
#[cfg(any(feature = "vulkan", feature = "metal"))]
fn ggml_gpus() -> Vec<Gpu> {
    use whisper_rs::whisper_rs_sys as sys;
    let mut out = Vec::new();
    // SAFETY: ggml's registry is built once on first use and lives for the whole process; each index
    // below `ggml_backend_dev_count()` names a device, whose name and description are C strings it owns.
    unsafe {
        for i in 0..sys::ggml_backend_dev_count() {
            let dev = sys::ggml_backend_dev_get(i);
            if dev.is_null() {
                continue;
            }
            let ty = sys::ggml_backend_dev_type(dev);
            if ty != sys::ggml_backend_dev_type_GGML_BACKEND_DEVICE_TYPE_GPU && ty != sys::ggml_backend_dev_type_GGML_BACKEND_DEVICE_TYPE_IGPU {
                continue;
            }
            let (mut free, mut total) = (0usize, 0usize);
            sys::ggml_backend_dev_memory(dev, &mut free, &mut total);
            let text = |p: *const std::os::raw::c_char| if p.is_null() { String::new() } else { std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned() };
            let desc = text(sys::ggml_backend_dev_description(dev));
            let name = if desc.trim().is_empty() { text(sys::ggml_backend_dev_name(dev)) } else { desc };
            out.push(Gpu { name, vram_mb: (total / 1_048_576) as u64 });
        }
    }
    out
}

fn threads() -> usize {
    // physical cores minus one for Folio and the capture, at least 2, at most 8 (more slows the UI and
    // gains little; see the prototype's responsiveness measurements)
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    (n / 2).saturating_sub(1).clamp(2, 8)
}

struct Whisper {
    state: WhisperState,
    threads: i32,
}

impl Transcriber for Whisper {
    fn run(&mut self, audio: &[f32], partial: bool, language: Option<&str>, prompt: Option<&str>, abort: Abort) -> Result<String, String> {
        // whisper.cpp wants at least ~1 s: pad with silence
        let padded;
        let audio = if audio.len() < 17_600 {
            let mut p = audio.to_vec();
            p.resize(17_600, 0.0);
            padded = p;
            &padded[..]
        } else {
            audio
        };
        let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        p.set_n_threads(self.threads);
        p.set_translate(false);
        p.set_print_special(false);
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_timestamps(false);
        p.set_no_context(true);
        p.set_single_segment(true);
        p.set_no_timestamps(true);
        p.set_suppress_blank(true);
        p.set_suppress_nst(true);
        p.set_no_speech_thold(0.6);
        // "auto" detects the language and transcribes (`set_detect_language` would only detect it)
        p.set_language(Some(language.filter(|l| !l.is_empty()).unwrap_or("auto")));
        if let Some(pr) = prompt.filter(|p| !p.is_empty()) {
            p.set_initial_prompt(pr);
        }
        if partial {
            // a smaller encoder window for the audio length: much faster, good enough for a live hint
            let frames = (audio.len() as f32 / 320.0) as i32;
            p.set_audio_ctx((((frames + 128) / 64) * 64).clamp(256, 1500));
        }
        // whisper-rs 0.16's `set_abort_callback_safe` passes a `Box<Box<dyn FnMut>>` to a trampoline
        // that reads it as the closure itself (undefined behaviour: whisper.cpp hung on the first real
        // utterance here). The raw API with our own trampoline instead; `abort` outlives `full`.
        unsafe extern "C" fn trampoline(data: *mut std::ffi::c_void) -> bool {
            // SAFETY: `data` is the `&Abort` set below, alive until `full` returns.
            let f = unsafe { &*(data as *const Abort) };
            f()
        }
        // SAFETY: the pointer is to `abort`, which lives on this stack frame past `full`.
        unsafe {
            p.set_abort_callback(Some(trampoline));
            p.set_abort_callback_user_data(&abort as *const Abort as *mut std::ffi::c_void);
        }
        let dbg = std::env::var_os("FOLIO_WHISPER_LOG").is_some();
        if dbg {
            eprintln!("[run] {} samples partial={partial}", audio.len());
        }
        let t0 = Instant::now();
        self.state.full(p, audio).map_err(|e| e.to_string())?;
        if dbg {
            eprintln!("[run] done in {} ms", t0.elapsed().as_millis());
        }
        let mut text = String::new();
        for seg in self.state.as_iter() {
            if seg.no_speech_probability() > 0.7 {
                continue;
            }
            if let Ok(s) = seg.to_str_lossy() {
                text.push_str(&s);
            }
        }
        Ok(text.trim().to_string())
    }
}

fn loader(model: PathBuf, want_gpu: bool) -> Loader {
    Box::new(move || {
        let t0 = Instant::now();
        logcap::install();
        let mark = logcap::mark();
        let name = model.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let mut fallback = None;
        let mut ctx = None;
        let mut backend = "cpu".to_string();
        if want_gpu && GPU_BACKEND.is_some() {
            let mut p = WhisperContextParameters::default();
            p.use_gpu(true);
            match WhisperContext::new_with_params(&model, p) {
                Ok(c) => {
                    ctx = Some(c);
                    backend = GPU_BACKEND.unwrap().into();
                }
                Err(e) => fallback = Some(folio_meeting::folio_i18n::tr!("meet-lib-worker-gpu-failed", error = e.to_string())),
            }
        } else if want_gpu {
            fallback = Some(folio_meeting::folio_i18n::tr!("meet-lib-worker-no-gpu-engine"));
        }
        let ctx = match ctx {
            Some(c) => c,
            None => {
                let mut p = WhisperContextParameters::default();
                p.use_gpu(false);
                WhisperContext::new_with_params(&model, p).map_err(|e| folio_meeting::folio_i18n::tr!("meet-lib-worker-model-load", name = name.to_string(), error = e.to_string()))?
            }
        };
        let mut state = ctx.create_state().map_err(|e| folio_meeting::folio_i18n::tr!("meet-lib-worker-model-prepare", error = e.to_string()))?;
        // warm-up: compiles GPU pipelines and touches the weights outside the first real utterance
        {
            let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
            p.set_n_threads(threads() as i32);
            p.set_language(Some("es"));
            p.set_print_progress(false);
            p.set_print_realtime(false);
            p.set_print_timestamps(false);
            p.set_single_segment(true);
            p.set_no_timestamps(true);
            let _ = state.full(p, &vec![0.0f32; 16_000]);
        }
        let log = logcap::since(mark);
        let mut device = None;
        if backend != "cpu" {
            // whisper.cpp falls back to the processor by itself when no device is usable: trust its log
            match gpu_from_log(&log) {
                Some(d) => device = Some(d),
                None => {
                    backend = "cpu".into();
                    fallback = Some(folio_meeting::folio_i18n::tr!("meet-lib-worker-no-gpu-found"));
                }
            }
        }
        // the state keeps the context alive (it holds a reference to it)
        drop(ctx);
        let t: Box<dyn Transcriber> = Box::new(Whisper { state, threads: threads() as i32 });
        Ok((t, Ready { backend, device, model: name, load_ms: t0.elapsed().as_millis() as u64, gpu_fallback: fallback }))
    })
}

/// Speaker separation on the processor (docs/INVESTIGACION_DIARIZACION.md): sherpa-onnx (segmentation 3.0 +
/// CAM++, in blocks). A worker built with the `community1` feature tries pyannote community-1 through
/// speakrs first when the app sends its models, with sherpa as the fallback; off by default, because on
/// real recordings (AMI, VoxConverse, 2026-12-16) it did not beat sherpa.
mod diar {
    #[cfg(feature = "community1")]
    use folio_meeting::community1::Community1;
    use folio_meeting::proto::SpeakerModels;
    use folio_meeting::speakers::{DiarLoader, Diarizer};
    use sherpa_onnx::{OfflineSpeakerDiarization, OfflineSpeakerDiarizationConfig, SpeakerEmbeddingExtractor, SpeakerEmbeddingExtractorConfig};

    /// On Windows sherpa needs its DLLs ([`sherpa_ready`]); community-1, when built in, needs nothing
    /// beside the worker.
    pub fn available() -> bool {
        cfg!(feature = "community1") || sherpa_ready()
    }

    /// Windows: sherpa's DLLs are next to the worker (they are delay-loaded: without them the worker still
    /// records, and calling into sherpa would end the process). macOS links it statically; Linux loads its
    /// two shared libraries at start from the worker's folder (`$ORIGIN`), so a worker that runs has them.
    #[cfg(not(windows))]
    fn sherpa_ready() -> bool {
        true
    }
    #[cfg(windows)]
    fn sherpa_ready() -> bool {
        let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) else { return false };
        ["sherpa-onnx-c-api.dll", "onnxruntime.dll"].iter().all(|d| dir.join(d).is_file())
    }

    /// sherpa's clustering threshold, inside each block. 0.7 (the study's pick) joined three of the four
    /// Windows TTS voices into one; at 0.5 a block may split one person into several groups, which
    /// `speakers::cluster` joins again across the whole meeting (docs/INVESTIGACION_DIARIZACION.md).
    const THRESHOLD: f32 = 0.5;

    struct Sherpa {
        sd: OfflineSpeakerDiarization,
        ex: SpeakerEmbeddingExtractor,
        note: Option<String>,
    }

    /// Without the `community1` feature: sherpa, whatever the app sends (protocol 8's `community1` is
    /// ignored, with a note in the log).
    #[cfg(not(feature = "community1"))]
    pub fn loader(m: SpeakerModels, threads: i32) -> DiarLoader {
        Box::new(move || {
            let note = m.community1.as_ref().map(|_| "community-1 not in this build; using segmentation-3.0 + cam++".to_string());
            sherpa(&m, threads, note)
        })
    }

    /// community-1 first (when `m.community1` is given and loads), sherpa otherwise; the sherpa loader
    /// always rides along as the fallback.
    #[cfg(feature = "community1")]
    pub fn loader(m: SpeakerModels, threads: i32) -> DiarLoader {
        Box::new(move || {
            let Some(dir) = &m.community1 else { return sherpa(&m, threads, None) };
            match Community1::load(dir) {
                Ok(c) => {
                    let fb = m.clone();
                    Ok(Box::new(c.with_fallback(Box::new(move || sherpa(&fb, threads, None)))) as Box<dyn Diarizer>)
                }
                Err(e) => sherpa(&m, threads, Some(format!("community-1 not loaded ({e}); using segmentation-3.0 + cam++"))),
            }
        })
    }

    fn sherpa(m: &SpeakerModels, threads: i32, note: Option<String>) -> Result<Box<dyn Diarizer>, String> {
        if !sherpa_ready() {
            return Err(folio_meeting::folio_i18n::tr!("meet-lib-worker-sherpa-libs"));
        }
        let emb = Some(m.embedding.to_string_lossy().into_owned());
        let mut cfg = OfflineSpeakerDiarizationConfig::default();
        cfg.segmentation.pyannote.model = Some(m.segmentation.to_string_lossy().into_owned());
        cfg.segmentation.num_threads = threads;
        cfg.segmentation.provider = Some("cpu".into());
        cfg.embedding.model = emb.clone();
        cfg.embedding.num_threads = threads;
        cfg.embedding.provider = Some("cpu".into());
        // calibration knob for tests: `FOLIO_DIAR_THRESHOLD`
        cfg.clustering.threshold = std::env::var("FOLIO_DIAR_THRESHOLD").ok().and_then(|v| v.parse().ok()).unwrap_or(THRESHOLD);
        let sd = OfflineSpeakerDiarization::create(&cfg).ok_or_else(|| folio_meeting::folio_i18n::tr!("meet-lib-worker-speaker-models"))?;
        let ex = SpeakerEmbeddingExtractor::create(&SpeakerEmbeddingExtractorConfig { model: emb, num_threads: threads, provider: Some("cpu".into()), ..Default::default() }).ok_or_else(|| folio_meeting::folio_i18n::tr!("meet-lib-worker-voice-model"))?;
        Ok(Box::new(Sherpa { sd, ex, note }))
    }

    impl Diarizer for Sherpa {
        fn turns(&mut self, x: &[f32], progress: &mut dyn FnMut(f32)) -> Result<Vec<(f32, f32, usize)>, String> {
            let r = self.sd.process_with_callback(x, |a, b| progress(a as f32 / b.max(1) as f32)).ok_or_else(|| folio_meeting::folio_i18n::tr!("meet-lib-worker-diar-failed"))?;
            Ok(r.sort_by_start_time().iter().map(|s| (s.start, s.end, s.speaker.max(0) as usize)).collect())
        }

        fn take_note(&mut self) -> Option<String> {
            self.note.take()
        }

        fn embed(&mut self, x: &[f32]) -> Option<Vec<f32>> {
            let s = self.ex.create_stream()?;
            s.accept_waveform(16_000, x);
            s.input_finished();
            if !self.ex.is_ready(&s) {
                return None;
            }
            self.ex.compute(&s)
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.iter().any(|a| a == "--gpus") {
        for g in gpus() {
            println!("{} · {} MB", g.name, g.vram_mb);
        }
        return;
    }
    if args.iter().any(|a| a == "--status") {
        // one `status` event and exit (Settings asks this without starting a session)
        let (mics, outputs) = folio_meeting::capture::list_devices();
        let st = folio_meeting::proto::WorkerStatus { mics, outputs, gpus: gpus(), gpu_backend: GPU_BACKEND.map(str::to_string), mic_consent: folio_meeting::sys::mic_consent(), threads: threads() as u32 };
        println!("{}", folio_meeting::proto::Event::Status(st).to_line());
        return;
    }
    // Lower priority than Folio: transcription must never make the app stutter.
    lower_priority();
    folio_meeting::set_lang_from_env();
    let backend = Backend {
        version: env!("CARGO_PKG_VERSION").into(),
        gpu_backend: GPU_BACKEND.map(str::to_string),
        gpus: Box::new(gpus),
        threads: threads() as u32,
        loader: Box::new(loader),
        diarizer: diar::available().then(|| Box::new(|m| diar::loader(m, threads() as i32)) as Box<dyn Fn(_) -> _ + Send + Sync>),
    };
    let emit = emitter(Box::new(std::io::stdout()));
    serve(BufReader::new(std::io::stdin()), emit, backend);
}

#[cfg(unix)]
fn lower_priority() {
    // SAFETY: plain call; raising our own niceness needs no privilege.
    unsafe {
        libc::nice(10);
    }
}

#[cfg(windows)]
fn lower_priority() {
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut core::ffi::c_void;
        fn SetPriorityClass(h: *mut core::ffi::c_void, class: u32) -> i32;
    }
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    // SAFETY: plain Win32 calls on the current process.
    unsafe {
        SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS);
    }
}
