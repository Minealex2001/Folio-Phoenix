//! Transcription models on this computer, for Settings, the pre-flight sheet and the engine: where they
//! live, which one is used, and the download (one at a time, with progress, pause/resume, free-space check
//! and SHA-256, all in `folio_meeting::models`), and delete.
//!
//! Models live outside every notebook, in `<data dir>/models` (`FOLIO_MODELS_DIR` overrides it, for
//! tests): they are public files, large, and shared by all notebooks, so they are never encrypted.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use folio_meeting::models::{self, CATALOG, DlState, Download, ModelSpec, OnDisk};
use folio_meeting::proto::Gpu;

static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
static DL: Mutex<Option<Download>> = Mutex::new(None);
/// Models waiting for the running download to finish (speaker separation needs two files).
static NEXT: Mutex<Vec<&'static ModelSpec>> = Mutex::new(Vec::new());
/// How the last download ended when it was not a success (kept after the download is gone).
static ENDED: Mutex<Option<(&'static str, DlState)>> = Mutex::new(None);

/// Where models are kept, from the app's data folder (once, when the app starts).
pub fn init(data_dir: &Path) {
    let d = std::env::var_os("FOLIO_MODELS_DIR").map(PathBuf::from).unwrap_or_else(|| data_dir.join("models"));
    *DIR.lock().unwrap() = Some(d);
}

pub fn dir() -> Option<PathBuf> {
    DIR.lock().unwrap().clone()
}

/// What a model is doing on this computer.
#[derive(Clone, Debug, PartialEq)]
pub enum ModelState {
    Ready,
    Missing,
    /// Downloading now: bytes so far, total.
    Downloading(u64, u64),
    Verifying,
    /// A download stopped part-way (paused or cut): bytes kept, total.
    Paused(u64, u64),
    /// Not enough disk: MB needed, MB free.
    DiskLow(u32, u32),
    Failed(String),
}

pub fn state(m: &'static ModelSpec) -> ModelState {
    let Some(dir) = dir() else { return ModelState::Missing };
    {
        let mut dl = DL.lock().unwrap();
        if let Some(d) = dl.as_ref().filter(|d| d.model.id == m.id) {
            match d.state() {
                DlState::Running => {
                    let (a, b) = d.progress();
                    return ModelState::Downloading(a, b);
                }
                DlState::Verifying => return ModelState::Verifying,
                DlState::Done => {
                    *dl = next();
                }
                other => {
                    *ENDED.lock().unwrap() = Some((m.id, other));
                    *dl = None;
                }
            }
        }
    }
    let ended = ENDED.lock().unwrap().clone().filter(|(id, _)| *id == m.id).map(|e| e.1);
    match models::on_disk(&dir, m) {
        OnDisk::Ready => ModelState::Ready,
        on => match ended {
            Some(DlState::DiskLow { need, free }) => ModelState::DiskLow((need / 1_000_000) as u32, (free / 1_000_000) as u32),
            Some(DlState::Failed(e)) => ModelState::Failed(crate::model_source::explain_failure(e)),
            _ => match on {
                OnDisk::Partial(b) => ModelState::Paused(b, m.bytes),
                _ => ModelState::Missing,
            },
        },
    }
}

/// Start (or resume) downloading `m`; another download running is paused first.
pub fn download(m: &'static ModelSpec) {
    let Some(dir) = dir() else {
        crate::diag::warn("meetings: no models dir to download into", &[("model", crate::diag::text(m.name))]);
        return;
    };
    if let Err(e) = folio_store::fs::create_dir_all(&dir) {
        crate::diag::warn("meetings: could not create the models dir", &[("path", dir.as_path().into()), ("error", crate::diag::err(&e))]);
    }
    NEXT.lock().unwrap().retain(|n| n.id != m.id);
    let base = match base_url() {
        Ok(b) => b,
        Err(e) => {
            crate::diag::warn("meetings: invalid model source", &[("model", crate::diag::text(m.name)), ("error", crate::diag::text(&e))]);
            *ENDED.lock().unwrap() = Some((m.id, DlState::Failed(e)));
            return;
        }
    };
    let old = DL.lock().unwrap().replace(Download::start(&dir, m, &base));
    *ENDED.lock().unwrap() = None;
    if let Some(o) = old {
        // pausing joins the download thread: not on the caller's (UI) thread
        crate::threads::spawn(move || drop(o));
    }
}

/// Whisper's base URL: `FOLIO_MODELS_BASE_URL` (tests), else Hugging Face or the organisation's mirror
/// (Ajustes › «Origen de los modelos»). The speaker models keep their GitHub URL whatever this says.
fn base_url() -> Result<String, String> {
    if let Ok(b) = std::env::var("FOLIO_MODELS_BASE_URL") {
        return Ok(b);
    }
    crate::model_source::endpoint().map(|e| models::base_url_at(&e))
}

/// Stop the download of `m` if it runs (an import of the same model is about to put it in place).
pub fn pause_if(m: &ModelSpec) {
    let mut dl = DL.lock().unwrap();
    if dl.as_ref().is_some_and(|d| d.model.id == m.id)
        && let Some(mut d) = dl.take()
    {
        d.pause();
    }
    NEXT.lock().unwrap().retain(|n| n.id != m.id);
}

/// Stop downloading `specs` and forget what was fetched of them. Not on the UI thread: it waits for the download to end.
pub fn drop_download(specs: &'static [ModelSpec]) {
    for m in specs {
        pause_if(m);
        if let Some(d) = dir()
            && matches!(models::on_disk(&d, m), OnDisk::Partial(_))
        {
            models::delete(&d, m).ok();
        }
    }
    // (what was waiting behind them)
    let mut dl = DL.lock().unwrap();
    if dl.is_none() {
        *dl = next();
    }
}

/// Pause the download; what was fetched stays for a later [`download`].
pub fn pause() {
    NEXT.lock().unwrap().clear();
    if let Some(o) = DL.lock().unwrap().take() {
        crate::threads::spawn(move || drop(o));
    }
}

/// Delete a model (or what was downloaded of it).
pub fn delete(m: &'static ModelSpec) -> std::io::Result<()> {
    let Some(dir) = dir() else { return Ok(()) };
    let mut dl = DL.lock().unwrap();
    if dl.as_ref().is_some_and(|d| d.model.id == m.id) {
        if let Some(mut d) = dl.take() {
            d.pause();
        }
    }
    *ENDED.lock().unwrap() = None;
    models::delete(&dir, m)
}

/// Any download running (or waiting its turn)?
pub fn downloading() -> bool {
    let mut dl = DL.lock().unwrap();
    if dl.as_ref().is_some_and(|d| d.state() == DlState::Done) {
        *dl = next();
    }
    dl.as_ref().is_some_and(|d| matches!(d.state(), DlState::Running | DlState::Verifying))
}

/// The next queued model's download, started.
fn next() -> Option<Download> {
    let dir = dir()?;
    let mut q = NEXT.lock().unwrap();
    while !q.is_empty() {
        let m = q.remove(0);
        if models::on_disk(&dir, m) != OnDisk::Ready {
            // a mirror that is not valid fails at the next «Descargar» with its reason; the queue just stops here
            return base_url().ok().map(|b| Download::start(&dir, m, &b));
        }
    }
    None
}

/// Download each of `specs` that is not on disk, one after another.
pub fn download_all(specs: &'static [ModelSpec]) {
    let Some(dir) = dir() else { return };
    let mut todo: Vec<&'static ModelSpec> = specs.iter().filter(|m| models::on_disk(&dir, m) != OnDisk::Ready).collect();
    if todo.is_empty() {
        return;
    }
    let first = todo.remove(0);
    download(first);
    *NEXT.lock().unwrap() = todo;
}

/// The same without stopping another download that is going on: after it.
pub fn download_after(specs: &'static [ModelSpec]) {
    if !downloading() {
        return download_all(specs);
    }
    let Some(dir) = dir() else { return };
    let going = DL.lock().unwrap().as_ref().map(|d| d.model.id);
    let mut q = NEXT.lock().unwrap();
    for m in specs {
        if Some(m.id) != going && models::on_disk(&dir, m) != OnDisk::Ready && !q.iter().any(|n| n.id == m.id) {
            q.push(m);
        }
    }
}

/// Waiting for another download to finish.
pub fn queued(m: &ModelSpec) -> bool {
    NEXT.lock().unwrap().iter().any(|n| n.id == m.id)
}

/// The speaker separation models, when both are on disk; with the pyannote community-1 folder when all its
/// files are there too (the worker prefers it and keeps the other two as the fallback).
pub fn speaker_models() -> Option<folio_meeting::proto::SpeakerModels> {
    let dir = dir()?;
    let [s, e] = &models::SPEAKER_MODELS;
    (models::on_disk(&dir, s) == OnDisk::Ready && models::on_disk(&dir, e) == OnDisk::Ready).then(|| folio_meeting::proto::SpeakerModels { segmentation: models::path(&dir, s), embedding: models::path(&dir, e), community1: models::community1_dir(&dir) })
}

/// The model for what is said in `lang` (`None`: nobody said which it is): the automatic choice for this computer's GPUs, or
/// the one picked in Settings if it knows that language. Who already has Whisper goes on with it until TinyASR is downloaded.
pub fn chosen(auto: bool, id: &str, gpus: &[Gpu], lang: Option<&str>) -> &'static ModelSpec {
    if !auto
        && let Some(m) = models::by_id(id)
        && models::writes(m, lang)
    {
        return m;
    }
    let (m, whisper) = (models::auto_choice(gpus, lang), models::whisper_choice(gpus));
    if dir().is_some_and(|d| models::on_disk(&d, m) != OnDisk::Ready && models::on_disk(&d, whisper) == OnDisk::Ready) { whisper } else { m }
}

/// The light model that writes the text while somebody talks, beside `main`, on disk or not (`None`: `main` is as light, or it does
/// not know the language).
pub fn live(main: &ModelSpec, lang: Option<&str>) -> Option<&'static ModelSpec> {
    let m = models::tiny();
    (main.id != m.id && models::writes(m, lang)).then_some(m)
}

/// A model that is on disk and knows `lang`, preferring `first` (for recovering a recording when the chosen one is gone).
pub fn any_ready(first: &'static ModelSpec, lang: Option<&str>) -> Option<&'static ModelSpec> {
    let dir = dir()?;
    std::iter::once(first).chain(CATALOG.iter().rev()).find(|m| models::writes(m, lang) && models::on_disk(&dir, m) == OnDisk::Ready)
}

pub fn path(m: &ModelSpec) -> Option<PathBuf> {
    dir().map(|d| models::path(&d, m))
}

/// "82 MB", "0,8 GB".
pub fn size_label(bytes: u64) -> String {
    if bytes >= 1_000_000_000 { folio_i18n::tr!("meet-models-size-gb", n = folio_i18n::decimal(bytes as f64 / 1e9, 1)) } else { format!("{} MB", bytes / 1_000_000) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_automatic_choice_follows_the_gpu_and_a_manual_pick_wins() {
        let big = [Gpu { name: "x".into(), vram_mb: 8_000 }];
        let tiny = models::tiny();
        assert_eq!(chosen(true, "tiny", &big, None).id, "large-v3-turbo-q8_0");
        assert_eq!(chosen(true, "", &[], None).id, tiny.id);
        assert_eq!(chosen(true, "", &[], Some("ca")).id, models::whisper_choice(&[]).id);
        assert_eq!(chosen(false, "base-q8_0", &big, None).id, "base-q8_0");
        assert_eq!(chosen(false, "nonsense", &[], None).id, tiny.id);
        // picked by hand, but it does not know the language
        assert_eq!(chosen(false, tiny.id, &big, Some("en")).id, tiny.id);
        assert_eq!(chosen(false, tiny.id, &big, Some("eu")).id, "large-v3-turbo-q8_0");
        let turbo = models::by_id("large-v3-turbo-q8_0").unwrap();
        assert_eq!(live(turbo, Some("es")), Some(tiny));
        assert_eq!(live(turbo, Some("gl")), None);
        assert_eq!(live(tiny, Some("es")), None);
        assert_eq!(size_label(81_768_585), "81 MB");
        assert_eq!(size_label(874_188_075), "874 MB");
        assert_eq!(size_label(1_624_555_275), "1,6 GB");
    }
}
