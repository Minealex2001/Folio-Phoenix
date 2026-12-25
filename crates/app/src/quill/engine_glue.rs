//! Folio's own engine (llama-server driven by folio-llm-worker, `folio_llm::engine`) as the app uses it:
//! loaded on the first message (or when Quill opens, if its model is on disk), unloaded by the worker after
//! five minutes without use (`EngineChat` touches it while answering), and unloaded while a meeting records
//! so the transcription has the GPU. Nothing is started while Quill is off or uses another provider. The models live
//! outside every notebook, next to the transcription models (`<data dir>/models/llm`).
//!
//! `EngineHandle` is shared with Quill's threads (asking, indexing); `EngineGlue` is the hub's side.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use web_time::Duration;

use folio_llm::engine::{Engine, Slot};
use folio_llm::{CancelToken, ChatProvider, Embedder, ErrorKind, LlmError};

use super::prefs::QuillPrefs;

/// The engine unloads a model after this long without use (the worker's idle rule; `EngineChat` postpones it
/// while it answers).
pub const IDLE_UNLOAD: Duration = Duration::from_secs(5 * 60);

/// The idle unload in use: [`IDLE_UNLOAD`], or `FOLIO_QUILL_IDLE_SECS` in a debug build (test hook).
fn idle_secs() -> u64 {
    super::service::debug_env("FOLIO_QUILL_IDLE_SECS").and_then(|v| v.trim().parse::<u64>().ok()).filter(|s| *s > 0).unwrap_or(IDLE_UNLOAD.as_secs())
}

/// «5 minutos» (or the debug idle time), for Ajustes.
pub fn idle_label() -> String {
    match idle_secs() {
        s if s % 60 == 0 && s >= 120 => folio_i18n::tr!("quillui-misc-idle-minutes", n = s / 60),
        60 => folio_i18n::tr!("quillui-misc-idle-minute"),
        s => folio_i18n::tr!("quillui-misc-idle-seconds", n = s),
    }
}

/// GPU memory left free on top of the model while a meeting records (context, compute buffers and a margin
/// for the transcription, whose own model is already loaded when this is checked).
const RECORDING_MARGIN_MIB: u64 = 1536;

/// While a meeting records, the chat model is loaded only when the free GPU memory holds it with a margin
/// (study §5 and §7: «si la VRAM libre no da para los dos, el motor se descarga»).
pub fn fits_while_recording(usable_vram_mib: u64, model_bytes: u64) -> bool {
    usable_vram_mib >= model_bytes / (1024 * 1024) + RECORDING_MARGIN_MIB
}

/// What the engine is doing, for Ajustes and the set-up flow.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum EngineStatus {
    #[default]
    Off,
    Loading { model: String, first: bool },
    Ready { model: String },
    /// Unloaded because a meeting is recording.
    Yielded,
    Failed(String),
}

#[derive(Default)]
struct Inner {
    /// Created on first use: nothing runs while Quill is off or uses another provider.
    engine: Option<Engine>,
    status: EngineStatus,
    embedder: Option<Arc<dyn Embedder>>,
    /// A meeting is recording: nothing is loaded until it stops.
    held: bool,
    /// The model and context (`-c`) the chat slot was last loaded with.
    loaded: Option<(String, u32)>,
    /// Chat providers alive (a question being answered, learning, a summary): while any is, a new context level waits
    /// for the next load so nothing in progress is cut (llama-server restarts to change `-c`).
    in_use: Arc<std::sync::atomic::AtomicUsize>,
    /// Other work on the engine right now (the index computing vectors): see [`EngineHandle::working`].
    other_work: Arc<std::sync::atomic::AtomicUsize>,
}

/// Held while some work runs on the engine outside a chat provider (the index's vectors).
pub struct WorkGuard(Arc<std::sync::atomic::AtomicUsize>);

impl Drop for WorkGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Shared with Quill's threads. Cheap to clone.
#[derive(Clone, Default)]
pub struct EngineHandle(Arc<Mutex<Inner>>);

impl EngineHandle {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn engine(&self) -> Result<Engine, LlmError> {
        let mut g = self.lock();
        if let Some(e) = &g.engine {
            return Ok(e.clone());
        }
        let e = Engine::with_idle_secs(super::engine_impl::engine_paths()?, idle_secs());
        g.engine = Some(e.clone());
        Ok(e)
    }

    /// What the engine is doing (the worker's own idle unload shows as «Off»).
    pub fn status(&self) -> EngineStatus {
        let g = self.lock();
        match (&g.status, &g.engine) {
            (EngineStatus::Ready { .. }, Some(e)) if e.endpoint(Slot::Chat).is_none() => EngineStatus::Off,
            (s, _) => s.clone(),
        }
    }

    /// The engine as a chat provider with `model` loaded (blocking: loads it when needed and says so through
    /// `step`: «Preparando el modelo por primera vez…» the very first time on this computer).
    pub fn chat_provider(&self, model: &str, ctx: u32, cancel: &CancelToken, step: &mut dyn FnMut(&str)) -> Result<Box<dyn ChatProvider>, LlmError> {
        let held = self.lock().held;
        let engine = self.engine().inspect_err(|e| crate::diag::warn("quill: no local engine", &[("model", crate::diag::text(model)), ("detail", crate::diag::text(e.detail.as_deref().unwrap_or(&e.message)))]))?;
        // Another level while something still answers with the loaded one: keep the loaded one for now.
        let ctx = {
            let g = self.lock();
            match &g.loaded {
                Some((m, c)) if m == model && *c != ctx && g.in_use.load(std::sync::atomic::Ordering::SeqCst) > 0 && engine.endpoint(Slot::Chat).is_some() => *c,
                _ => ctx,
            }
        };
        let chat = super::engine_impl::chat(&engine, model, ctx).inspect_err(|e| crate::diag::warn("quill: could not prepare local model", &[("model", crate::diag::text(model)), ("detail", crate::diag::text(e.detail.as_deref().unwrap_or(&e.message)))]))?;
        let reload = engine.endpoint(Slot::Chat).is_some() && self.lock().loaded.as_ref().is_some_and(|(m, c)| m == model && *c != ctx);
        if engine.endpoint(Slot::Chat).is_none() || reload {
            // A meeting records: its transcription comes first. Load only if the GPU still has room for both.
            if held {
                step(&folio_i18n::tr!("quillui-misc-step-fit"));
                let room = engine.status(Duration::from_secs(15)).ok().map(|s| folio_llm::hardware::usable_vram_mib(&folio_llm::hardware::Machine::from_status(&s)));
                let need = super::engine_impl::model_path(model).map(|(m, _)| m.bytes).unwrap_or(u64::MAX);
                let fits = room.is_some_and(|r| fits_while_recording(r, need));
                crate::diag::info("quill: recording, does the model fit?", &[("free_mib", room.unwrap_or(0).into()), ("fits", fits.into())]);
                if !fits {
                    crate::diag::info("quill: model not loaded while recording", &[("model", crate::diag::text(model)), ("need_bytes", need.into()), ("free_mib", room.into())]);
                    return Err(engine_error(&folio_i18n::tr!("quillui-misc-err-recording-gpu")));
                }
            }
            let first = !super::engine_impl::warmed(model);
            step(&if first { folio_i18n::tr!("quillui-misc-step-first") } else if reload { folio_i18n::tr!("quillui-misc-step-reload") } else { folio_i18n::tr!("quillui-misc-step-load") });
            self.lock().status = EngineStatus::Loading { model: model.to_string(), first };
            let t0 = web_time::Instant::now();
            match chat.warm_up(cancel) {
                Ok(_) => {
                    super::engine_impl::mark_warmed(model);
                    crate::diag::info("quill: engine loaded", &[("first_time", first.into()), ("ms", (t0.elapsed().as_millis() as u64).into())]);
                }
                Err(e) => {
                    let mut g = self.lock();
                    g.status = if e.kind == ErrorKind::Cancelled { EngineStatus::Off } else { EngineStatus::Failed(e.message.clone()) };
                    if e.kind != ErrorKind::Cancelled {
                        crate::diag::warn("quill: engine did not start", &[("model", crate::diag::text(model)), ("context", ctx.into()), ("kind", "engine".into()), ("detail", crate::diag::text(e.detail.as_deref().unwrap_or(&e.message))), ("ms", t0.elapsed().into())]);
                    }
                    return Err(e);
                }
            }
        }
        let in_use = {
            let mut g = self.lock();
            g.status = EngineStatus::Ready { model: model.to_string() };
            g.loaded = Some((model.to_string(), ctx));
            g.in_use.clone()
        };
        Ok(Box::new(InUse::new(Box::new(chat), in_use)))
    }

    /// The level changed in Ajustes: reload the loaded model with it now if nothing is being answered (otherwise
    /// the next question does).
    pub fn apply_context(&self, model: &str, ctx: u32) {
        let (loaded, busy) = {
            let g = self.lock();
            (g.loaded.clone(), g.in_use.load(std::sync::atomic::Ordering::SeqCst) > 0)
        };
        let ready = matches!(self.status(), EngineStatus::Ready { .. });
        if busy || !ready || loaded.as_ref().is_none_or(|(m, c)| m != model || *c == ctx) {
            return;
        }
        let h = self.clone();
        let model = model.to_string();
        crate::threads::Builder::new()
            .name("folio-quill-ctx".into())
            .spawn(move || {
                let _ = h.chat_provider(&model, ctx, &CancelToken::new(), &mut |_| {});
            })
            .ok();
    }

    /// The local search model when it is on disk and the engine is here (`None`: full-text search only).
    pub fn embedder(&self) -> Option<Arc<dyn Embedder>> {
        if super::service::fake_mode() || self.lock().held {
            return None;
        }
        if let Some(e) = &self.lock().embedder {
            return Some(e.clone());
        }
        let engine = self.engine().ok()?;
        let e = super::engine_impl::embedder(&engine)?;
        self.lock().embedder = Some(e.clone());
        Some(e)
    }

    /// The user is still using Quill: postpone the idle unload.
    pub fn touch(&self) {
        if let Some(e) = &self.lock().engine {
            if e.endpoint(Slot::Chat).is_some() {
                e.touch(Slot::Chat);
            }
        }
    }

    /// Something computes on Folio's engine right now (a question, learning, a summary, the index's vectors): for
    /// `pc_load`, whose whole-card readings then say nothing about other programs.
    pub fn working(&self) -> bool {
        let g = self.lock();
        g.in_use.load(std::sync::atomic::Ordering::SeqCst) > 0 || g.other_work.load(std::sync::atomic::Ordering::SeqCst) > 0
    }

    /// Counts as [`working`](Self::working) while the guard lives.
    pub fn work_guard(&self) -> WorkGuard {
        let c = self.lock().other_work.clone();
        c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        WorkGuard(c)
    }

    /// The computer is busy with something else (`pc_load`): free the models once nothing uses them, so the other
    /// program gets the graphics card's memory back. Waits a few seconds for cancelled work to end; a question the
    /// user is being answered keeps the model (it unloads by itself when idle). Blocking: call it off the UI thread.
    pub fn unload_when_idle(&self) {
        let loaded = self.lock().engine.as_ref().is_some_and(|e| e.endpoint(Slot::Chat).is_some() || e.endpoint(Slot::Embed).is_some());
        if !loaded {
            return;
        }
        for _ in 0..30 {
            if !self.working() {
                crate::diag::info("quill: engine let go, the computer is busy", &[]);
                self.unload();
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        crate::diag::info("quill: engine kept, a question is being answered", &[]);
    }

    /// Free the models now (blocking: the worker is told).
    pub fn unload(&self) {
        let engine = {
            let mut g = self.lock();
            g.embedder = None;
            g.status = EngineStatus::Off;
            g.loaded = None;
            g.engine.clone()
        };
        if let Some(e) = engine {
            e.unload(Slot::Chat);
            e.unload(Slot::Embed);
            crate::diag::info("quill: engine unloaded", &[("worker_pid", e.worker_pid().into())]);
        }
    }
}

/// The hub's side.
#[derive(Default)]
pub struct EngineGlue {
    handle: EngineHandle,
}

impl EngineGlue {
    pub fn handle(&mut self) -> EngineHandle {
        self.handle.clone()
    }

    pub fn status(&self) -> EngineStatus {
        self.handle.status()
    }

    pub fn unload(&self) {
        let h = self.handle.clone();
        // Telling the worker waits for it: off the UI thread.
        crate::threads::spawn(move || h.unload());
    }

    pub fn touch(&self) {
        let h = self.handle.clone();
        crate::threads::spawn(move || h.touch());
    }

    /// A meeting started (`true`) or stopped recording: let go of the GPU while it records.
    pub fn set_recording(&self, recording: bool) {
        let h = self.handle.clone();
        h.lock().held = recording;
        if recording {
            crate::threads::spawn(move || {
                let had = h.lock().engine.as_ref().is_some_and(|e| e.endpoint(Slot::Chat).is_some() || e.endpoint(Slot::Embed).is_some());
                h.unload();
                if had {
                    h.lock().status = EngineStatus::Yielded;
                }
            });
        } else if h.lock().status == EngineStatus::Yielded {
            h.lock().status = EngineStatus::Off;
        }
    }

    /// Quill came into view: load the engine now if it is the provider and its model is on disk.
    pub fn warm_if_ready(&mut self, prefs: &QuillPrefs) {
        if !prefs.enabled || prefs.provider != Some(folio_llm::ProviderKind::Embedded) || self.handle.lock().held {
            return;
        }
        let model = prefs.model_for(folio_llm::ProviderKind::Embedded);
        if model.is_empty() || !super::engine_impl::model_ready(&model) {
            return;
        }
        if matches!(self.handle.status(), EngineStatus::Ready { .. } | EngineStatus::Loading { .. }) {
            return;
        }
        let h = self.handle.clone();
        let ctx = engine_ctx(prefs, &model);
        crate::threads::Builder::new()
            .name("folio-quill-warm".into())
            .spawn(move || {
                let _ = h.chat_provider(&model, ctx, &CancelToken::new(), &mut |_| {});
            })
            .ok();
    }

    /// The engine's level changed (Ajustes › Quill): reload now if it is loaded and idle.
    pub fn apply_context(&self, prefs: &QuillPrefs) {
        if prefs.provider != Some(folio_llm::ProviderKind::Embedded) {
            return;
        }
        let model = prefs.model_for(folio_llm::ProviderKind::Embedded);
        if model.is_empty() {
            return;
        }
        self.handle.apply_context(&model, engine_ctx(prefs, &model));
    }
}

/// The context Folio's engine runs `model` with, from the preferences.
pub fn engine_ctx(prefs: &QuillPrefs, model: &str) -> u32 {
    let setup = super::backend::ProviderSetup {
        kind: folio_llm::ProviderKind::Embedded,
        base_url: String::new(),
        model: model.to_string(),
        key: super::keys::KeyRef { id: super::prefs::ENGINE_ID.into(), kind: folio_llm::ProviderKind::Embedded, legacy: false },
        context: super::context::chosen_level(prefs, super::prefs::ENGINE_ID),
        cloud: Default::default(),
    };
    super::context::context_tokens(&setup) as u32
}

/// A chat provider counted while it lives (see `Inner::in_use`).
struct InUse {
    inner: Box<dyn ChatProvider>,
    count: Arc<std::sync::atomic::AtomicUsize>,
}

impl InUse {
    fn new(inner: Box<dyn ChatProvider>, count: Arc<std::sync::atomic::AtomicUsize>) -> Self {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Self { inner, count }
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        self.count.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

impl ChatProvider for InUse {
    fn kind(&self) -> folio_llm::ProviderKind {
        self.inner.kind()
    }
    fn egress(&self) -> folio_llm::Egress {
        self.inner.egress()
    }
    fn model(&self) -> &str {
        self.inner.model()
    }
    fn chat(&self, req: &folio_llm::ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(folio_llm::ChatEvent)) -> Result<folio_llm::ChatDone, LlmError> {
        self.inner.chat(req, cancel, on_event)
    }
    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        self.inner.list_models()
    }
}

/// The models folder (the engine's files go in its `llm` subfolder), the same one Meetings uses
/// (`FOLIO_MODELS_DIR` moves both).
pub fn models_dir() -> Option<PathBuf> {
    crate::meeting_models::dir()
}

/// An engine error with the app's words.
pub fn engine_error(msg: impl Into<String>) -> LlmError {
    LlmError::new(ErrorKind::Engine, msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// During a recording the chat model loads only with room to spare (the 4B model fits next to Whisper on a
    /// 16 GB card; it does not on an 8 GB one that already holds Whisper).
    #[test]
    fn the_model_loads_during_a_recording_only_with_room_to_spare() {
        let qwen4b = 3_032_091_584; // 2891 MiB
        assert!(fits_while_recording(12_000, qwen4b));
        assert!(fits_while_recording(2891 + 1536, qwen4b));
        assert!(!fits_while_recording(2891 + 1535, qwen4b));
        assert!(!fits_while_recording(3_500, qwen4b));
        assert!(!fits_while_recording(0, qwen4b));
    }
}
