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
                    *dl = None;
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
            Some(DlState::Failed(e)) => ModelState::Failed(e),
            _ => match on {
                OnDisk::Partial(b) => ModelState::Paused(b, m.bytes),
                _ => ModelState::Missing,
            },
        },
    }
}

/// Start (or resume) downloading `m`; another download running is paused first.
pub fn download(m: &'static ModelSpec) {
    let Some(dir) = dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    let base = std::env::var("FOLIO_MODELS_BASE_URL").unwrap_or_else(|_| models::BASE_URL.into());
    let old = DL.lock().unwrap().replace(Download::start(&dir, m, &base));
    *ENDED.lock().unwrap() = None;
    if let Some(o) = old {
        // pausing joins the download thread: not on the caller's (UI) thread
        std::thread::spawn(move || drop(o));
    }
}

/// Pause the download; what was fetched stays for a later [`download`].
pub fn pause() {
    if let Some(o) = DL.lock().unwrap().take() {
        std::thread::spawn(move || drop(o));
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

/// Any download running?
pub fn downloading() -> bool {
    DL.lock().unwrap().as_ref().is_some_and(|d| matches!(d.state(), DlState::Running | DlState::Verifying))
}

/// The model to use: the automatic choice for this computer's GPUs, or the one picked in Settings.
pub fn chosen(auto: bool, id: &str, gpus: &[Gpu]) -> &'static ModelSpec {
    if !auto && let Some(m) = models::by_id(id) {
        return m;
    }
    models::auto_choice(gpus)
}

/// A model that is on disk, preferring `first` (for recovering a recording when the chosen one is gone).
pub fn any_ready(first: &'static ModelSpec) -> Option<&'static ModelSpec> {
    let dir = dir()?;
    std::iter::once(first).chain(CATALOG.iter().rev()).find(|m| models::on_disk(&dir, m) == OnDisk::Ready)
}

pub fn path(m: &ModelSpec) -> Option<PathBuf> {
    dir().map(|d| models::path(&d, m))
}

/// "82 MB", "0,8 GB".
pub fn size_label(bytes: u64) -> String {
    if bytes >= 1_000_000_000 { format!("{:.1} GB", bytes as f64 / 1e9).replace('.', ",") } else { format!("{} MB", bytes / 1_000_000) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_automatic_choice_follows_the_gpu_and_a_manual_pick_wins() {
        let big = [Gpu { name: "x".into(), vram_mb: 8_000 }];
        assert_eq!(chosen(true, "tiny", &big).id, "large-v3-turbo-q8_0");
        assert_eq!(chosen(true, "", &[]).id, "small-q5_1");
        assert_eq!(chosen(false, "base-q8_0", &big).id, "base-q8_0");
        assert_eq!(chosen(false, "nonsense", &[]).id, "small-q5_1");
        assert_eq!(size_label(81_768_585), "81 MB");
        assert_eq!(size_label(874_188_075), "874 MB");
        assert_eq!(size_label(1_624_555_275), "1,6 GB");
    }
}
