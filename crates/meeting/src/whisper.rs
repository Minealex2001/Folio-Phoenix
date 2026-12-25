//! whisper.cpp behind [`Transcriber`], for the worker of a computer and for the phone, which has no other process to
//! put it in ([`phone_loader`]).

use std::path::PathBuf;
use web_time::Instant;

use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState};

use crate::transcribe::{Abort, Loader, Ready, Transcriber};

pub struct Whisper {
    state: WhisperState,
    threads: i32,
}

impl Whisper {
    pub fn new(state: WhisperState, threads: i32) -> Self {
        Self { state, threads }
    }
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

/// On the processor: a phone has no backend whisper.cpp uses well.
pub fn phone_loader(model: PathBuf, threads: i32) -> Loader {
    Box::new(move || {
        let t0 = Instant::now();
        whisper_rs::install_logging_hooks();
        let name = model.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let mut p = WhisperContextParameters::default();
        p.use_gpu(false);
        let ctx = WhisperContext::new_with_params(&model, p).map_err(|e| folio_i18n::tr!("meet-lib-worker-model-load", name = name.clone(), error = e.to_string()))?;
        let state = ctx.create_state().map_err(|e| folio_i18n::tr!("meet-lib-worker-model-prepare", error = e.to_string()))?;
        let t: Box<dyn Transcriber> = Box::new(Whisper::new(state, threads));
        Ok((t, Ready { backend: "cpu".into(), device: None, model: name, load_ms: t0.elapsed().as_millis() as u64, gpu_fallback: None }))
    })
}
