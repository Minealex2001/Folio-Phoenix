//! The calls into `folio_llm::{engine, catalog, download, hardware}`: the hardware verdict, the model
//! catalogue, downloads, and the engine's chat and search providers. Everything blocking runs off the UI
//! thread.
//!
//! Models go in `<models dir>/llm/`, next to the transcription models and outside every notebook. One
//! download at a time (like Meetings).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use folio_llm::catalog::{self, ModelSpec, Role};
use folio_llm::download::{self, DlState, Download, OnDisk};
use folio_llm::engine::{Engine, EngineChat, EngineEmbedder, EnginePaths, LoadOptions};
use folio_llm::hardware::{self, Machine};
use folio_llm::{Embedder, LlmError};

use super::engine_glue::engine_error;

/// One model of the catalogue, as the set-up flow and Ajustes show it.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelChoice {
    pub id: String,
    pub name: String,
    pub bytes: u64,
    /// One line: what it is good for.
    pub note: String,
    pub embedding: bool,
}

impl From<&ModelSpec> for ModelChoice {
    fn from(m: &ModelSpec) -> Self {
        Self { id: m.id.into(), name: m.name.into(), bytes: m.bytes, note: m.label.into(), embedding: m.role == Role::Embedding }
    }
}

/// «Este equipo puede / no puede».
#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    pub can: bool,
    /// Why, in one sentence.
    pub why: String,
    /// What was found («NVIDIA GeForce RTX 3060 · 12 GB»).
    pub hardware: String,
    pub recommended: Option<ModelChoice>,
    /// The embedding model when the computer can run it.
    pub embedding: Option<ModelChoice>,
}

/// A model's download, as the UI shows it.
#[derive(Clone, Debug, PartialEq)]
pub enum DlView {
    Missing,
    Downloading(u64, u64),
    Verifying,
    Paused(u64, u64),
    DiskLow { need_mb: u64, free_mb: u64 },
    Failed(String),
    Ready,
}

static DL: Mutex<Option<Download>> = Mutex::new(None);
/// How the last download of a model ended when it was not a success.
static ENDED: Mutex<Option<(&'static str, DlState)>> = Mutex::new(None);

fn llm_dir() -> Option<PathBuf> {
    super::engine_glue::models_dir().map(|d| download::dir(&d))
}

/// Every model of the catalogue (chat first).
pub fn catalog() -> Vec<ModelChoice> {
    catalog::all().map(ModelChoice::from).collect()
}

/// The search (embedding) model «Búsqueda por significado» uses.
pub fn embedding_choice() -> Option<ModelChoice> {
    catalog::by_id(catalog::DEFAULT_EMBED).map(ModelChoice::from)
}

/// A model of the catalogue or a vision projector (`catalog::PROJECTORS`) by id.
fn find(id: &str) -> Option<&'static ModelSpec> {
    catalog::by_id(id).or_else(|| catalog::PROJECTORS.iter().map(|(_, p)| p).find(|p| p.id == id))
}

/// The vision projector of a chat model and whether it is on disk: `None` when the model does not see pictures.
pub fn vision(chat_id: &str) -> Option<(&'static ModelSpec, bool)> {
    let p = catalog::vision_for(chat_id)?;
    Some((p, model_ready(p.id)))
}

pub fn dl_state(id: &str) -> DlView {
    let Some(m) = find(id) else { return DlView::Missing };
    let Some(dir) = llm_dir() else { return DlView::Missing };
    {
        let mut dl = DL.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(d) = dl.as_ref().filter(|d| d.model.id == m.id) {
            match d.state() {
                DlState::Running => {
                    let (a, b) = d.progress();
                    return DlView::Downloading(a, b);
                }
                DlState::Verifying => return DlView::Verifying,
                DlState::Done => *dl = None,
                other => {
                    *ENDED.lock().unwrap_or_else(|e| e.into_inner()) = Some((m.id, other));
                    *dl = None;
                }
            }
        }
    }
    match download::on_disk(&dir, m) {
        OnDisk::Ready => DlView::Ready,
        on => {
            let ended = ENDED.lock().unwrap_or_else(|e| e.into_inner()).clone().filter(|(id, _)| *id == m.id).map(|e| e.1);
            match ended {
                Some(DlState::DiskLow { need, free }) => DlView::DiskLow { need_mb: need / 1_000_000, free_mb: free / 1_000_000 },
                Some(DlState::Failed(e)) => DlView::Failed(crate::model_source::explain_failure(e)),
                _ => match on {
                    OnDisk::Partial(n) => DlView::Paused(n, m.bytes),
                    _ => DlView::Missing,
                },
            }
        }
    }
}

/// Whether a download is running (the views keep repainting).
pub fn any_downloading() -> bool {
    DL.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|d| !d.finished())
}

/// Start or resume a download (the running one, of another model, is paused first).
pub fn download(id: &str) {
    let (Some(m), Some(dir)) = (find(id), llm_dir()) else { return };
    let mut dl = DL.lock().unwrap_or_else(|e| e.into_inner());
    if dl.as_ref().is_some_and(|d| d.model.id == m.id && !d.finished()) {
        return;
    }
    if let Some(mut old) = dl.take() {
        old.pause();
    }
    *ENDED.lock().unwrap_or_else(|e| e.into_inner()) = None;
    // from Hugging Face or the organisation's mirror (Ajustes › «Origen de los modelos»); checked by SHA-256 either way
    let endpoint = match crate::model_source::endpoint() {
        Ok(e) => e,
        Err(e) => {
            crate::diag::warn("quill: no se puede descargar el modelo, origen no válido", &[("modelo", crate::diag::text(m.id)), ("error", crate::diag::text(&e))]);
            *ENDED.lock().unwrap_or_else(|e| e.into_inner()) = Some((m.id, DlState::Failed(e)));
            return;
        }
    };
    crate::diag::info("quill: descarga de modelo", &[("bytes", m.bytes.into()), ("replica", (endpoint != crate::model_source::HF).into())]);
    *dl = Some(Download::start_from(&dir, m, &m.url_at(&endpoint)));
}

/// Stop the download of `id` if it runs (an import of the same model is about to put it in place).
pub fn pause_if(id: &str) {
    let mut dl = DL.lock().unwrap_or_else(|e| e.into_inner());
    if dl.as_ref().is_some_and(|d| d.model.id == id)
        && let Some(mut d) = dl.take()
    {
        d.pause();
    }
}

pub fn pause() {
    let taken = DL.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(mut d) = taken {
        d.pause();
    }
}

pub fn delete(id: &str) -> Result<(), String> {
    let (Some(m), Some(dir)) = (find(id), llm_dir()) else { return Ok(()) };
    {
        let mut dl = DL.lock().unwrap_or_else(|e| e.into_inner());
        if dl.as_ref().is_some_and(|d| d.model.id == m.id) {
            if let Some(mut d) = dl.take() {
                d.cancel();
            }
        }
    }
    crate::diag::info("quill: borrar modelo descargado", &[("modelo", crate::diag::text(m.id))]);
    download::delete(&dir, m).map_err(|e| {
        crate::diag::warn("quill: no se pudo borrar el modelo", &[("modelo", crate::diag::text(m.id)), ("error", crate::diag::err(&e))]);
        format!("No se pudo borrar el modelo: {}", e.kind())
    })
}

pub fn model_ready(id: &str) -> bool {
    match (find(id), llm_dir()) {
        (Some(m), Some(dir)) => download::on_disk(&dir, m) == OnDisk::Ready,
        _ => false,
    }
}

/// The model was loaded at least once on this computer (the first load compiles GPU shaders: it says so).
pub fn warmed(model: &str) -> bool {
    llm_dir().is_some_and(|d| d.join(format!(".cargado-{model}")).is_file())
}

pub fn mark_warmed(model: &str) {
    if let Some(d) = llm_dir() {
        if let Err(e) = std::fs::write(d.join(format!(".cargado-{model}")), b"") {
            crate::diag::debug("quill: no se pudo marcar el modelo como cargado", &[("error", crate::diag::err(&e))]);
        }
    }
}

/// Where a catalogue model is on disk (only when it is there, complete).
pub fn model_path(id: &str) -> Option<(&'static ModelSpec, PathBuf)> {
    let (m, dir) = (catalog::by_id(id)?, llm_dir()?);
    (download::on_disk(&dir, m) == OnDisk::Ready).then(|| (m, download::path(&dir, m)))
}

fn model_path_of(m: &'static ModelSpec) -> Option<PathBuf> {
    let dir = llm_dir()?;
    (download::on_disk(&dir, m) == OnDisk::Ready).then(|| download::path(&dir, m))
}

/// The engine's files next to Folio (`folio-llm-worker` and `llama/`); `None` when this build has none.
pub fn engine_paths() -> Result<EnginePaths, LlmError> {
    EnginePaths::locate()
}

/// «Este equipo puede / no puede»: asks the worker once (`--status`, nothing kept running) and applies the
/// hardware rule of `folio_llm::hardware`. Blocking.
pub fn verdict() -> Verdict {
    let embedding = catalog::by_id(catalog::DEFAULT_EMBED).map(ModelChoice::from);
    let paths = match engine_paths() {
        Ok(p) => p,
        Err(e) => {
            crate::diag::warn("quill: no se encuentra el motor local", &[("detalle", crate::diag::text(e.detail.as_deref().unwrap_or(&e.message)))]);
            return Verdict { can: false, why: e.message, hardware: String::new(), recommended: None, embedding: None };
        }
    };
    let status = match Engine::probe(&paths) {
        Ok(s) => s,
        Err(e) => {
            crate::diag::warn("quill: el motor local no dio su estado", &[("detalle", crate::diag::text(e.detail.as_deref().unwrap_or(&e.message)))]);
            return Verdict { can: false, why: e.message, hardware: String::new(), recommended: None, embedding: None };
        }
    };
    if !status.server_found || !status.server_ok {
        crate::diag::warn("quill: llama-server no responde en el estado", &[("encontrado", status.server_found.into()), ("responde", status.server_ok.into())]);
        return Verdict { can: false, why: "Falta una parte del motor de Folio (llama-server). Reinstala Folio.".into(), hardware: String::new(), recommended: None, embedding: None };
    }
    let machine = Machine::from_status(&status);
    let hardware = describe(&machine);
    let rec = hardware::recommend(&machine);
    let why = rec.reason().to_string();
    match rec.chat_model() {
        Some(m) => Verdict { can: true, why, hardware, recommended: Some(ModelChoice::from(m)), embedding },
        None => {
            // «Solo en segundo plano» still runs the search model on the processor.
            let background = matches!(rec, hardware::Recommendation::BackgroundOnly { .. });
            Verdict { can: false, why, hardware, recommended: None, embedding: if background { embedding } else { None } }
        }
    }
}

/// «NVIDIA GeForce RTX 3060 · 12 GB · 32 GB de memoria».
fn describe(m: &Machine) -> String {
    let gpu = m
        .devices
        .iter()
        .filter(|d| d.id != "CPU" && !hardware::is_software(&d.name))
        .max_by_key(|d| d.total_mib)
        .map(|d| format!("{} · {}", d.name, gb(d.total_mib)));
    let ram = format!("{} de memoria", gb(m.ram_mib));
    match gpu {
        Some(g) => format!("{g} · {ram}"),
        None => format!("Sin tarjeta gráfica útil · {ram}"),
    }
}

fn gb(mib: u64) -> String {
    format!("{} GB", (mib as f64 / 1024.0).round() as u64)
}

/// The engine as a chat provider for `model` with a context of `ctx` tokens (llama-server `-c`; a different context
/// reloads the server). Loads on demand; postpones the idle unload while answering.
pub fn chat(engine: &Engine, model: &str, ctx: u32) -> Result<EngineChat, LlmError> {
    let Some((spec, path)) = model_path(model) else {
        crate::diag::warn("quill: el modelo local no está en disco", &[("modelo", crate::diag::text(model))]);
        return Err(engine_error("El modelo no está descargado. Descárgalo en Ajustes › Quill."));
    };
    let make: folio_llm::engine::MakeProvider = Arc::new(folio_llm::provider_for);
    // The vision projector, when it is on disk: the model then sees the pictures of a question.
    let mmproj = catalog::vision_for(spec.id).and_then(|p| model_path_of(p));
    let ctx = if spec.max_ctx > 0 { ctx.min(spec.max_ctx) } else { ctx };
    Ok(EngineChat::new(engine.clone(), spec.name, path, LoadOptions { mmproj, ctx, ..LoadOptions::for_model(spec) }, make))
}

/// The local search model, when it is on disk.
pub fn embedder(engine: &Engine) -> Option<Arc<dyn Embedder>> {
    let (spec, path) = model_path(catalog::DEFAULT_EMBED)?;
    EngineEmbedder::new(engine.clone(), spec, path)
        .inspect_err(|e| crate::diag::warn("quill: no se pudo preparar el modelo de búsqueda", &[("modelo", crate::diag::text(spec.id)), ("detalle", crate::diag::text(e.detail.as_deref().unwrap_or(&e.message)))]))
        .ok()
        .map(|e| Arc::new(e) as Arc<dyn Embedder>)
}
