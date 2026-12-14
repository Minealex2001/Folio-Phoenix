//! Folio's own engine (llama-server driven by folio-llm-worker, `folio_llm::engine`) as the app uses it:
//! loaded on the first message (or when Quill opens, if its model is on disk), unloaded by the worker after
//! five minutes without use (`EngineChat` touches it while answering), and unloaded while a meeting records
//! so the transcription has the GPU. Nothing is started while Quill is off or uses another provider. The models live
//! outside every notebook, next to the transcription models (`<data dir>/models/llm`).
//!
//! `EngineHandle` is shared with Quill's threads (asking, indexing); `EngineGlue` is the hub's side.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
        s if s % 60 == 0 && s >= 120 => format!("{} minutos", s / 60),
        60 => "1 minuto".into(),
        s => format!("{s} segundos"),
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
    pub fn chat_provider(&self, model: &str, cancel: &CancelToken, step: &mut dyn FnMut(&str)) -> Result<Box<dyn ChatProvider>, LlmError> {
        let held = self.lock().held;
        let engine = self.engine()?;
        let chat = super::engine_impl::chat(&engine, model)?;
        if engine.endpoint(Slot::Chat).is_none() {
            // A meeting records: its transcription comes first. Load only if the GPU still has room for both.
            if held {
                step("Mirando si cabe junto a la grabación…");
                let room = engine.status(Duration::from_secs(15)).ok().map(|s| folio_llm::hardware::usable_vram_mib(&folio_llm::hardware::Machine::from_status(&s)));
                let need = super::engine_impl::model_path(model).map(|(m, _)| m.bytes).unwrap_or(u64::MAX);
                let fits = room.is_some_and(|r| fits_while_recording(r, need));
                crate::diag::info("quill: grabando, ¿cabe el modelo?", &[("libre_mib", room.unwrap_or(0).into()), ("cabe", fits.into())]);
                if !fits {
                    return Err(engine_error("Se está grabando una reunión y la tarjeta gráfica no tiene memoria libre para la transcripción y el modelo a la vez. Quill podrá responder al terminar la grabación."));
                }
            }
            let first = !super::engine_impl::warmed(model);
            step(if first { "Preparando el modelo por primera vez…" } else { "Cargando el modelo…" });
            self.lock().status = EngineStatus::Loading { model: model.to_string(), first };
            let t0 = std::time::Instant::now();
            match chat.warm_up(cancel) {
                Ok(_) => {
                    super::engine_impl::mark_warmed(model);
                    crate::diag::info("quill: motor cargado", &[("primera_vez", first.into()), ("ms", (t0.elapsed().as_millis() as u64).into())]);
                }
                Err(e) => {
                    let mut g = self.lock();
                    g.status = if e.kind == ErrorKind::Cancelled { EngineStatus::Off } else { EngineStatus::Failed(e.message.clone()) };
                    if e.kind != ErrorKind::Cancelled {
                        crate::diag::warn("quill: el motor no arrancó", &[]);
                    }
                    return Err(e);
                }
            }
        }
        self.lock().status = EngineStatus::Ready { model: model.to_string() };
        Ok(Box::new(chat))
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

    /// Free the models now (blocking: the worker is told).
    pub fn unload(&self) {
        let engine = {
            let mut g = self.lock();
            g.embedder = None;
            g.status = EngineStatus::Off;
            g.engine.clone()
        };
        if let Some(e) = engine {
            e.unload(Slot::Chat);
            e.unload(Slot::Embed);
            crate::diag::info("quill: motor descargado", &[]);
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
        std::thread::spawn(move || h.unload());
    }

    pub fn touch(&self) {
        let h = self.handle.clone();
        std::thread::spawn(move || h.touch());
    }

    /// A meeting started (`true`) or stopped recording: let go of the GPU while it records.
    pub fn set_recording(&self, recording: bool) {
        let h = self.handle.clone();
        h.lock().held = recording;
        if recording {
            std::thread::spawn(move || {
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
        std::thread::Builder::new()
            .name("folio-quill-warm".into())
            .spawn(move || {
                let _ = h.chat_provider(&model, &CancelToken::new(), &mut |_| {});
            })
            .ok();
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
