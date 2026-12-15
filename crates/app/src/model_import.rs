//! «Importar desde un fichero»: install a model the user already has (downloaded on another computer, from a
//! shared folder or a USB stick) without the network. Folio recognises which model it is by its size among every
//! catalogue (Quill's engine, its vision projectors, Whisper, speaker separation), copies it while computing its
//! SHA-256 and keeps it only if it is that model's official file. The source is only read. One import at a time.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// A model of one of the catalogues.
#[derive(Clone, Copy, Debug)]
pub enum Target {
    Llm(&'static folio_llm::catalog::ModelSpec),
    Meeting(&'static folio_meeting::models::ModelSpec),
}

impl Target {
    pub fn name(&self) -> &'static str {
        match self {
            Target::Llm(m) => m.name,
            Target::Meeting(m) => m.name,
        }
    }
    pub fn bytes(&self) -> u64 {
        match self {
            Target::Llm(m) => m.bytes,
            Target::Meeting(m) => m.bytes,
        }
    }
    /// The name of the official download.
    fn file_name(&self) -> &'static str {
        match self {
            Target::Llm(m) => m.file,
            Target::Meeting(m) => m.url.and_then(|u| u.rsplit('/').next()).unwrap_or(m.file),
        }
    }
}

/// Every model Folio can import.
pub fn all() -> Vec<Target> {
    let llm = folio_llm::catalog::all().chain(folio_llm::catalog::PROJECTORS.iter().map(|(_, p)| p)).map(Target::Llm);
    let meeting = folio_meeting::models::CATALOG.iter().chain(folio_meeting::models::SPEAKER_MODELS.iter()).map(Target::Meeting);
    llm.chain(meeting).collect()
}

/// Which model a file of `len` bytes called `name` is, or why it is none (in the user's words).
pub fn identify(name: &str, len: u64) -> Result<Target, String> {
    let all = all();
    if let Some(t) = all.iter().find(|t| t.bytes() == len) {
        return Ok(*t);
    }
    if let Some(t) = all.iter().find(|t| t.file_name().eq_ignore_ascii_case(name)) {
        return Err(format!("Se llama como el fichero de {}, pero su tamaño no coincide: está incompleto o es otra versión.", t.name()));
    }
    Err("Este fichero no es ninguno de los modelos de Folio: hace falta el fichero oficial, tal cual se descarga.".into())
}

struct Job {
    target: Target,
    done: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    end: Arc<Mutex<Option<Result<bool, String>>>>,
}

static JOB: Mutex<Option<Job>> = Mutex::new(None);
/// How the last import ended (until it is dismissed or another starts): the model's name, or the error.
static LAST: Mutex<Option<Result<&'static str, String>>> = Mutex::new(None);

#[derive(Clone, Debug, PartialEq)]
pub enum ImportView {
    Idle,
    Running { name: &'static str, done: u64, total: u64 },
    Done(&'static str),
    Failed(String),
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Start importing `src` (identified at once; copied on a thread).
pub fn start(src: PathBuf) {
    if matches!(view(), ImportView::Running { .. }) {
        return;
    }
    let name = src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let target = std::fs::metadata(&src).map_err(|e| format!("No se puede leer el fichero: {}", e.kind())).and_then(|m| identify(&name, m.len()));
    let target = match target {
        Ok(t) => t,
        Err(e) => {
            crate::diag::warn("modelos: el fichero a importar no se reconoce", &[("origen", (&src).into()), ("motivo", crate::diag::text(&e))]);
            *lock(&LAST) = Some(Err(e));
            return;
        }
    };
    let Some(models) = crate::meeting_models::dir() else {
        crate::diag::warn("modelos: no hay carpeta de modelos para importar", &[]);
        *lock(&LAST) = Some(Err("No se sabe dónde guardar los modelos.".into()));
        return;
    };
    // the same model's download would write over it: stop it (what it fetched is removed once this one is in place)
    match target {
        Target::Llm(m) => crate::quill::engine_impl::pause_if(m.id),
        Target::Meeting(m) => crate::meeting_models::pause_if(m),
    }
    crate::diag::info("modelos: importar desde un fichero", &[("modelo", crate::diag::text(target.name())), ("bytes", target.bytes().into()), ("origen", (&src).into())]);
    let (done, cancel, end) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(None)));
    let (d2, c2, e2) = (done.clone(), cancel.clone(), end.clone());
    *lock(&LAST) = None;
    *lock(&JOB) = Some(Job { target, done, cancel, end });
    std::thread::Builder::new()
        .name("folio-model-import".into())
        .spawn(move || {
            let r = run(target, &models, &src, &d2, &c2);
            *lock(&e2) = Some(r);
        })
        .expect("spawn import");
}

fn run(target: Target, models: &Path, src: &Path, done: &AtomicU64, cancel: &AtomicBool) -> Result<bool, String> {
    match target {
        Target::Llm(m) => folio_llm::download::import(&folio_llm::download::dir(models), m, src, done, cancel),
        Target::Meeting(m) => {
            let started = std::time::Instant::now();
            let r = folio_meeting::models::import(models, m, src, done, cancel);
            match &r {
                Ok(true) => crate::diag::info("modelos: importación de modelo de reuniones hecha", &[("modelo", crate::diag::text(m.name)), ("ms", started.elapsed().into())]),
                Ok(false) => crate::diag::info("modelos: importación de modelo de reuniones cancelada", &[("modelo", crate::diag::text(m.name))]),
                Err(e) => crate::diag::warn("modelos: importación de modelo de reuniones fallida", &[("modelo", crate::diag::text(m.name)), ("origen", src.into()), ("error", crate::diag::text(e)), ("ms", started.elapsed().into())]),
            }
            r
        }
    }
}

/// What the import is doing (an ended one is moved to its result here).
pub fn view() -> ImportView {
    let mut job = lock(&JOB);
    if let Some(j) = job.as_ref() {
        let end = lock(&j.end).take();
        match end {
            None => return ImportView::Running { name: j.target.name(), done: j.done.load(Ordering::Relaxed), total: j.target.bytes() },
            Some(r) => {
                let name = j.target.name();
                *lock(&LAST) = match r {
                    Ok(true) => Some(Ok(name)),
                    Ok(false) => None,
                    Err(e) => Some(Err(e)),
                };
                *job = None;
            }
        }
    }
    match lock(&LAST).clone() {
        Some(Ok(n)) => ImportView::Done(n),
        Some(Err(e)) => ImportView::Failed(e),
        None => ImportView::Idle,
    }
}

/// Stop the copy (nothing is kept).
pub fn cancel() {
    if let Some(j) = lock(&JOB).as_ref() {
        j.cancel.store(true, Ordering::SeqCst);
    }
}

/// Forget the last result (the line under the button goes away).
pub fn dismiss() {
    *lock(&LAST) = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_model_is_recognised_by_its_size_alone() {
        let all = all();
        for (i, a) in all.iter().enumerate() {
            assert!(all.iter().skip(i + 1).all(|b| b.bytes() != a.bytes()), "{} has the size of another model", a.name());
            assert_eq!(identify("cualquiera.bin", a.bytes()).unwrap().name(), a.name());
        }
        assert!(all.iter().any(|t| matches!(t, Target::Meeting(m) if m.unpack.is_some()) && t.file_name().ends_with(".tar.bz2")));
    }

    #[test]
    fn a_file_that_is_no_model_says_why() {
        assert!(identify("ggml-small-q5_1.bin", 12).unwrap_err().contains("Whisper Small"));
        assert!(identify("vacaciones.jpg", 12).unwrap_err().contains("ninguno"));
    }
}
