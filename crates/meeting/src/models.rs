//! Models: the Whisper catalogue (official files of the `ggerganov/whisper.cpp` repository on Hugging
//! Face, sizes and SHA-256 from the repository's file list), the speaker separation models (official
//! k2-fsa/sherpa-onnx GitHub releases), what is on disk, the automatic choice for
//! this computer, and the download (resumable `.part` file, free-space check, checksum, atomic rename).
//!
//! Models live outside every notebook (they are public, large, and shared by all notebooks).

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use web_time::Duration;

use sha2::{Digest, Sha256};

use crate::proto::Gpu;

pub const BASE_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/";

const HF: &str = "https://huggingface.co/";
const WHISPER: &str = "ggerganov/whisper.cpp/resolve/main/";

/// The Whisper base URL on `endpoint`: Hugging Face or a mirror with its paths (`<endpoint>/<repo>/resolve/…`),
/// such as an organisation's Artifactory or Nexus. The speaker models come from GitHub and keep their URL; what is in another
/// repository of Hugging Face («Oye Quill») comes from the same endpoint.
pub fn base_url_at(endpoint: &str) -> String {
    format!("{}/{WHISPER}", endpoint.trim_end_matches('/'))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelSpec {
    pub id: &'static str,
    pub file: &'static str,
    pub name: &'static str,
    pub label: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
    /// The whole URL, when the file is not in Whisper's repository ([`ModelSpec::url`] changes Hugging Face for the mirror).
    pub url: Option<&'static str>,
    /// The download is a `.tar.bz2`: the member kept (as `file`). `bytes` and `sha256` are the archive's.
    pub unpack: Option<&'static str>,
}

impl ModelSpec {
    /// The model's name for the screen (the Whisper ones are proper names).
    pub fn name_text(&self) -> String {
        let id = format!("meet-lib-model-name-{}", self.id);
        if folio_i18n::has(&id) { folio_i18n::tr(&id) } else { self.name.to_string() }
    }
    /// What the model is for, for the screen, in the interface language.
    pub fn label_text(&self) -> String {
        let id = format!("meet-lib-model-label-{}", self.id.replace('_', "-").replace('.', "-"));
        if folio_i18n::has(&id) { folio_i18n::tr(&id) } else { self.label.to_string() }
    }
    pub fn size_mb(&self) -> u32 {
        (self.bytes / 1_000_000) as u32
    }
    pub fn url(&self, base: &str) -> String {
        match (self.url.map(|u| u.strip_prefix(HF).ok_or(u)), base.strip_suffix(WHISPER)) {
            (Some(Err(u)), _) => u.to_string(),
            // of another repository of the same place
            (Some(Ok(path)), Some(place)) => format!("{place}{path}"),
            _ => format!("{base}{}", self.file),
        }
    }
}

pub const CATALOG: [ModelSpec; 6] = [
    ModelSpec { id: "tiny", file: "ggml-tiny.bin", name: "Whisper Tiny", label: "Muy rápido, poco preciso", bytes: 77_691_713, sha256: "be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21", url: None, unpack: None },
    ModelSpec { id: "base-q8_0", file: "ggml-base-q8_0.bin", name: "Whisper Base", label: "Rápido", bytes: 81_768_585, sha256: "c577b9a86e7e048a0b7eada054f4dd79a56bbfa911fbdacf900ac5b567cbb7d9", url: None, unpack: None },
    ModelSpec { id: "small-q5_1", file: "ggml-small-q5_1.bin", name: "Whisper Small", label: "Preciso; también sin tarjeta gráfica", bytes: 190_085_487, sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb", url: None, unpack: None },
    ModelSpec {
        id: "tinyasr-en-es-it-pt",
        file: "tinyasr-en-es-it-pt.tzf.gz",
        name: "TinyASR",
        label: "Muy rápido y preciso; español, inglés, italiano y portugués",
        bytes: 32_201_841,
        sha256: "7f2dcfcf16abd076769291aff538afa48ae08697c1ec69b90c7b9896f28b2e20",
        url: Some("https://huggingface.co/TelegramMessenger/TinyASR/resolve/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models/en-es-it-pt.tzf.gz"),
        unpack: None,
    },
    ModelSpec { id: "medium-q8_0", file: "ggml-medium-q8_0.bin", name: "Whisper Medium", label: "Avanzado; necesita tarjeta gráfica", bytes: 823_369_779, sha256: "42a1ffcbe4167d224232443396968db4d02d4e8e87e213d3ee2e03095dea6502", url: None, unpack: None },
    ModelSpec { id: "large-v3-turbo-q8_0", file: "ggml-large-v3-turbo-q8_0.bin", name: "Whisper Large v3 Turbo", label: "Máxima calidad; necesita tarjeta gráfica", bytes: 874_188_075, sha256: "317eb69c11673c9de1e1f0d459b253999804ec71ac4c23c17ecf5fbe24e259a1", url: None, unpack: None },
];

/// What TinyASR ([`tiny`]) writes: the languages of its file. The rest, Folio's Catalan, Basque and Galician too, need Whisper.
pub const TINY_LANGS: [&str; 4] = ["es", "en", "it", "pt"];

/// TinyASR: writes the text while somebody talks, and all of it where there is no graphics card (`eval/2026-12-30/tinyasr.md`).
pub fn tiny() -> &'static ModelSpec {
    by_id("tinyasr-en-es-it-pt").unwrap()
}

/// Is this file a TinyASR model, and not one of Whisper?
pub fn is_tiny(file: &Path) -> bool {
    file.to_string_lossy().ends_with(".tzf.gz")
}

/// Can `m` write what is said in `lang`? With `None` nobody said which it is: the one of the interface is the most likely.
pub fn writes(m: &ModelSpec, lang: Option<&str>) -> bool {
    m.id != tiny().id || TINY_LANGS.contains(&lang.unwrap_or_else(|| folio_i18n::lang().code()))
}

/// Speaker separation: pyannote segmentation 3.0 (MIT, from its archive) and CAM++ VoxCeleb (Apache-2.0),
/// as converted by k2-fsa (docs/INVESTIGACION_DIARIZACION.md).
pub const SPEAKER_MODELS: [ModelSpec; 2] = [
    ModelSpec {
        id: "pyannote-segmentation-3-0",
        file: "pyannote-segmentation-3-0.onnx",
        name: "Segmentación de voces (pyannote 3.0)",
        label: "Dónde habla alguien",
        bytes: 6_958_444,
        sha256: "24615ee884c897d9d2ba09bb4d30da6bb1b15e685065962db5b02e76e4996488",
        url: Some("https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-segmentation-models/sherpa-onnx-pyannote-segmentation-3-0.tar.bz2"),
        unpack: Some("sherpa-onnx-pyannote-segmentation-3-0/model.onnx"),
    },
    ModelSpec {
        id: "campplus-voxceleb",
        file: "3dspeaker_speech_campplus_sv_en_voxceleb_16k.onnx",
        name: "Huella de voz (CAM++)",
        label: "Quién habla",
        bytes: 29_596_979,
        sha256: "98daf9bcf1c8abf3db374fec4c27a5eda7c58705bb3f180d057b085a72a88bb5",
        url: Some("https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/3dspeaker_speech_campplus_sv_en_voxceleb_16k.onnx"),
        unpack: None,
    },
];

/// Folder (inside the models folder) of pyannote speaker-diarization-community-1 as speakrs loads it on
/// the processor ([`COMMUNITY1_MODELS`]).
pub const COMMUNITY1_DIR: &str = "pyannote-community-1";

macro_rules! c1 {
    ($id:literal, $file:literal, $name:literal, $label:literal, $bytes:literal, $sha:literal) => {
        ModelSpec { id: $id, file: concat!("pyannote-community-1/", $file), name: $name, label: $label, bytes: $bytes, sha256: $sha, url: Some(concat!("https://huggingface.co/avencera/speakrs-models/resolve/67f963b6a1d94fcd4678948237b3cc8bd69bf1d8/", $file)), unpack: None }
    };
}

/// pyannote speaker-diarization-community-1 (CC-BY-4.0, © pyannote / CNRS; segmentation 3.0 is MIT,
/// WeSpeaker ResNet34 VoxCeleb and the VBx PLDA come with the pipeline under CC-BY-4.0), as exported for
/// speakrs' native processor engine (the `avencera/speakrs-models` repository at the revision speakrs
/// 0.8.1 pins). The preferred speaker separation since 2026-12-16 (docs/INVESTIGACION_DIARIZACION.md,
/// «Grabaciones reales»); [`SPEAKER_MODELS`] stay as the fallback. Sizes and SHA-256 from the
/// repository's file list, checked against the downloaded files.
pub const COMMUNITY1_MODELS: [ModelSpec; 9] = [
    c1!("c1-segmentation", "segmentation-3.0.safetensors", "Segmentación de voces (pyannote community-1)", "Dónde habla alguien", 5_897_576, "88e7883cf56f679170e162419efddf970f929915281ebce80e351c42b5a7115d"),
    c1!("c1-embedding", "wespeaker-multimask-tail.safetensors", "Huella de voz (WeSpeaker ResNet34)", "Quién habla", 26_527_656, "b97b090ceebcf10924732ad4552a2d867d76d38dcc1409a13687a6ba71ff1ef3"),
    c1!("c1-min-samples", "wespeaker-voxceleb-resnet34.min_num_samples.txt", "Ajuste de la huella de voz", "Parámetro", 4, "e4df891c484d7abb985dadf539fa1883a646dab6337af5cae4159c587b7050cc"),
    c1!("c1-plda-lda", "plda_lda.npy", "Agrupación de voces (PLDA, 1/6)", "Parámetros", 131_200, "e20c9b012bebd1aabda5a38a127e63a43cf35debdc502715fc143e2fb6bc3c4b"),
    c1!("c1-plda-tr", "plda_tr.npy", "Agrupación de voces (PLDA, 2/6)", "Parámetros", 131_200, "e700b68cb319de3fafb5fa093eb9222c23c447084741f8d3a533640d425510ee"),
    c1!("c1-plda-mu", "plda_mu.npy", "Agrupación de voces (PLDA, 3/6)", "Parámetros", 1_152, "d286d48acf99bbc1ed1502fed0a3e361ae5626ce1870c8be9f7397c5e47886c6"),
    c1!("c1-plda-psi", "plda_psi.npy", "Agrupación de voces (PLDA, 4/6)", "Parámetros", 1_152, "d7128c9ed2f28a9781971805131129f077c04f948e2df12e52dcdb99f2b4e5f5"),
    c1!("c1-plda-mean1", "plda_mean1.npy", "Agrupación de voces (PLDA, 5/6)", "Parámetros", 2_176, "e424c0c352182aa8e0f555dec1f3b30e29a20b9ed6b25d339f112af92e51e36f"),
    c1!("c1-plda-mean2", "plda_mean2.npy", "Agrupación de voces (PLDA, 6/6)", "Parámetros", 640, "6f6fb708a2037197b5b84ffeaa8f140cb878088fbecd6ab042ad26a7691bd2cf"),
];

/// The community-1 folder inside `dir` when all its files are there.
pub fn community1_dir(dir: &Path) -> Option<PathBuf> {
    COMMUNITY1_MODELS.iter().all(|m| on_disk(dir, m) == OnDisk::Ready).then(|| dir.join(COMMUNITY1_DIR))
}

pub fn by_id(id: &str) -> Option<&'static ModelSpec> {
    CATALOG.iter().find(|m| m.id == id)
}

/// The model for this computer: a GPU with 3 GB or more runs the large model in real time (measured
/// on an RTX 5080 with Vulkan). The processor alone: TinyASR, or, in a language that it does not write, Whisper Small (it keeps up on a
/// Ryzen 7 9700X), unless there are few threads: then Base, about three times lighter.
pub fn auto_choice(gpus: &[Gpu], lang: Option<&str>) -> &'static ModelSpec {
    choice(gpus, std::thread::available_parallelism().map_or(8, |n| n.get()), lang)
}

/// The same without TinyASR.
pub fn whisper_choice(gpus: &[Gpu]) -> &'static ModelSpec {
    auto_choice(gpus, Some("?"))
}

fn choice(gpus: &[Gpu], threads: usize, lang: Option<&str>) -> &'static ModelSpec {
    if gpus.iter().any(|g| g.vram_mb >= 3_000) { by_id("large-v3-turbo-q8_0").unwrap() } else if writes(tiny(), lang) { tiny() } else if threads < 4 { by_id("base-q8_0").unwrap() } else { by_id("small-q5_1").unwrap() }
}

/// Is the model a GPU model (too slow for live use on the processor)?
pub fn needs_gpu(m: &ModelSpec) -> bool {
    matches!(m.id, "medium-q8_0" | "large-v3-turbo-q8_0")
}

pub fn path(dir: &Path, m: &ModelSpec) -> PathBuf {
    dir.join(m.file)
}

fn part_path(dir: &Path, m: &ModelSpec) -> PathBuf {
    dir.join(format!("{}.part", m.file))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnDisk {
    /// Complete (its size is right; the checksum was checked when it was downloaded).
    Ready,
    /// A paused or broken download: bytes so far.
    Partial(u64),
    Missing,
}

pub fn on_disk(dir: &Path, m: &ModelSpec) -> OnDisk {
    // an unpacked member has its own size; it is only renamed into place once its archive was checked
    if std::fs::metadata(path(dir, m)).is_ok_and(|x| x.len() == m.bytes || (m.unpack.is_some() && x.len() > 0)) {
        return OnDisk::Ready;
    }
    match std::fs::metadata(part_path(dir, m)) {
        Ok(x) if x.len() > 0 => OnDisk::Partial(x.len()),
        _ => OnDisk::Missing,
    }
}

/// Delete a model (and any partial download of it).
pub fn delete(dir: &Path, m: &ModelSpec) -> std::io::Result<()> {
    for p in [path(dir, m), part_path(dir, m)] {
        match std::fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

pub fn sha256_file(p: &Path) -> std::io::Result<String> {
    let mut f = File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn import_path(dir: &Path, m: &ModelSpec) -> PathBuf {
    dir.join(format!("{}.import", m.file))
}

/// Install `src`, a copy of `m` the user already has (for a speaker model, its official download: the archive
/// when it is one), without the network: copied into `dir` while its SHA-256 is computed, checked against the
/// catalogue, then renamed (or unpacked) into place, as a download is. `src` is only read. `done` counts the
/// bytes copied; `cancel` stops and removes the copy. `Ok(false)` = cancelled. Blocking.
pub fn import(dir: &Path, m: &ModelSpec, src: &Path, done: &AtomicU64, cancel: &AtomicBool) -> Result<bool, String> {
    let t0 = web_time::Instant::now();
    folio_log::info("meetings: importing model from a file", &[("model", folio_log::text(m.name)), ("source", src.into())]);
    let r = import_inner(dir, m, src, done, cancel);
    match &r {
        Ok(true) => folio_log::info("meetings: model imported", &[("model", folio_log::text(m.name)), ("ms", folio_log::since(t0))]),
        Ok(false) => folio_log::info("meetings: model import cancelled", &[("model", folio_log::text(m.name))]),
        Err(e) => folio_log::warn("meetings: model import failed", &[("model", folio_log::text(m.name)), ("error", folio_log::text(e)), ("ms", folio_log::since(t0))]),
    }
    r
}

fn import_inner(dir: &Path, m: &ModelSpec, src: &Path, done: &AtomicU64, cancel: &AtomicBool) -> Result<bool, String> {
    let len = std::fs::metadata(src).map_err(|e| folio_i18n::tr!("meet-lib-import-read", kind = e.kind().to_string()))?.len();
    if len != m.bytes {
        return Err(folio_i18n::tr!("meet-lib-import-size", name = m.name_text(), len = len.to_string(), expected = m.bytes.to_string()));
    }
    // a model can live in a folder of its own (community-1)
    std::fs::create_dir_all(path(dir, m).parent().unwrap_or(dir)).map_err(|e| folio_i18n::tr!("meet-lib-import-mkdir", kind = e.kind().to_string()))?;
    if let Some(free) = crate::sys::disk_free(dir)
        && free < m.bytes + 100_000_000
    {
        return Err(folio_i18n::tr!("meet-lib-disk-low", need = m.bytes / 1_000_000, free = free / 1_000_000));
    }
    let tmp = import_path(dir, m);
    let sha = match copy_hashing(src, &tmp, done, cancel) {
        Ok(Some(h)) => h,
        other => {
            let _ = std::fs::remove_file(&tmp);
            return other.map(|_| false);
        }
    };
    if sha != m.sha256 {
        let _ = std::fs::remove_file(&tmp);
        return Err(folio_i18n::tr!("meet-lib-import-sha", name = m.name_text()));
    }
    let r = match m.unpack {
        Some(member) => unpack(&tmp, member, dir, &path(dir, m)),
        None => std::fs::rename(&tmp, path(dir, m)).map_err(|e| folio_i18n::tr!("meet-lib-import-save", kind = e.kind().to_string())),
    };
    let _ = std::fs::remove_file(&tmp);
    r?;
    // a paused download of the same model is no longer needed
    let _ = std::fs::remove_file(part_path(dir, m));
    Ok(true)
}

/// Copy `src` to `to`, returning the SHA-256 of what was copied (`None` when cancelled).
fn copy_hashing(src: &Path, to: &Path, done: &AtomicU64, cancel: &AtomicBool) -> Result<Option<String>, String> {
    let mut f = File::open(src).map_err(|e| folio_i18n::tr!("meet-lib-import-read", kind = e.kind().to_string()))?;
    let mut out = File::create(to).map_err(|e| folio_i18n::tr!("meet-lib-import-write", kind = e.kind().to_string()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut at = 0u64;
    done.store(0, Ordering::Relaxed);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = f.read(&mut buf).map_err(|e| folio_i18n::tr!("meet-lib-import-read", kind = e.kind().to_string()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| folio_i18n::tr!("meet-lib-import-copy", kind = e.kind().to_string()))?;
        at += n as u64;
        done.store(at, Ordering::Relaxed);
    }
    out.sync_all().map_err(|e| folio_i18n::tr!("meet-lib-import-copy", kind = e.kind().to_string()))?;
    Ok(Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect()))
}

#[derive(Clone, Debug, PartialEq)]
pub enum DlState {
    Running,
    Verifying,
    Done,
    Paused,
    /// Not enough free space: bytes needed and free.
    DiskLow { need: u64, free: u64 },
    Failed(String),
}

struct Shared {
    done: AtomicU64,
    cancel: AtomicBool,
    state: Mutex<DlState>,
}

/// A download running on its own thread. Dropping it pauses it (the `.part` file stays).
pub struct Download {
    pub model: &'static ModelSpec,
    sh: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Download {
    pub fn start(dir: &Path, model: &'static ModelSpec, base_url: &str) -> Self {
        let sh = Arc::new(Shared { done: AtomicU64::new(0), cancel: AtomicBool::new(false), state: Mutex::new(DlState::Running) });
        let (s2, dir, url) = (sh.clone(), dir.to_path_buf(), model.url(base_url));
        let thread = std::thread::Builder::new()
            .name("folio-model-download".into())
            .spawn(move || {
                let r = fetch(&dir, model, &url, &s2);
                *s2.state.lock().unwrap() = r;
            })
            .expect("spawn download");
        Self { model, sh, thread: Some(thread) }
    }

    pub fn progress(&self) -> (u64, u64) {
        (self.sh.done.load(Ordering::Relaxed), self.model.bytes)
    }

    pub fn state(&self) -> DlState {
        self.sh.state.lock().unwrap().clone()
    }

    /// Stop; what was downloaded stays for a later [`Download::start`].
    pub fn pause(&mut self) {
        self.sh.cancel.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        self.pause();
    }
}

/// The host of a URL, for the log (never the path or the query).
fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |x| x.1);
    rest.split(['/', '?', '#']).next().unwrap_or("").rsplit('@').next().unwrap_or("").to_string()
}

fn fetch(dir: &Path, m: &ModelSpec, url: &str, sh: &Shared) -> DlState {
    let t0 = web_time::Instant::now();
    let r = fetch_inner(dir, m, url, sh);
    let (have, _) = (sh.done.load(Ordering::Relaxed), ());
    let ms = t0.elapsed().as_millis().max(1) as u64;
    let f = |extra: (&'static str, folio_log::Value)| {
        vec![("model", folio_log::text(m.name)), ("host", folio_log::text(host_of(url))), ("bytes_done", have.into()), ("bytes_total", m.bytes.into()), ("ms", ms.into()), extra]
    };
    match &r {
        DlState::Done => folio_log::info("meetings: model downloaded", &f(("avg_kib_s", (have * 1000 / 1024 / ms).into()))),
        DlState::Paused => folio_log::info("meetings: model download paused", &f(("state", "paused".into()))),
        DlState::DiskLow { need, free } => folio_log::warn("meetings: not enough disk space for the model", &f(("missing_bytes", (*need).into())).into_iter().chain([("free_bytes", (*free).into())]).collect::<Vec<_>>()),
        DlState::Failed(e) => folio_log::warn("meetings: model download failed", &f(("error", folio_log::text(e)))),
        _ => {}
    }
    r
}

fn fetch_inner(dir: &Path, m: &ModelSpec, url: &str, sh: &Shared) -> DlState {
    if let Err(e) = std::fs::create_dir_all(path(dir, m).parent().unwrap_or(dir)) {
        return DlState::Failed(folio_i18n::tr!("meet-lib-dl-mkdir", dir = dir.display().to_string(), error = e.to_string()));
    }
    let part = part_path(dir, m);
    let mut tries = 0;
    folio_log::info("meetings: downloading model", &[("model", folio_log::text(m.name)), ("host", folio_log::text(host_of(url))), ("bytes_total", m.bytes.into()), ("already_bytes", std::fs::metadata(&part).map(|x| x.len()).unwrap_or(0).into())]);
    loop {
        let have = std::fs::metadata(&part).map(|x| x.len()).unwrap_or(0).min(m.bytes);
        sh.done.store(have, Ordering::Relaxed);
        if have < m.bytes {
            let need = m.bytes - have;
            if let Some(free) = crate::sys::disk_free(dir)
                && free < need + need / 10 + 100_000_000
            {
                return DlState::DiskLow { need, free };
            }
            match get_range(url, &part, have, m.bytes, sh) {
                Ok(true) => {}
                Ok(false) => return DlState::Paused,
                Err(e) => {
                    tries += 1;
                    folio_log::warn("meetings: model download interrupted", &[("model", folio_log::text(m.name)), ("attempt", tries.into()), ("error", folio_log::text(&e)), ("bytes_done", sh.done.load(Ordering::Relaxed).into())]);
                    if tries > 3 {
                        return DlState::Failed(e);
                    }
                    for _ in 0..(10 * (1 << (tries - 1))) {
                        if sh.cancel.load(Ordering::Relaxed) {
                            return DlState::Paused;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    continue;
                }
            }
        }
        *sh.state.lock().unwrap() = DlState::Verifying;
        let got = match sha256_file(&part) {
            Ok(h) => h,
            Err(e) => return DlState::Failed(e.to_string()),
        };
        if got != m.sha256 {
            folio_log::error("meetings: model checksum mismatch", &[("model", folio_log::text(m.name)), ("expected_sha256", folio_log::text(m.sha256)), ("got_sha256", folio_log::text(&got)), ("bytes", std::fs::metadata(&part).map(|x| x.len()).unwrap_or(0).into())]);
            let _ = std::fs::remove_file(&part);
            return DlState::Failed(folio_i18n::tr!("meet-lib-dl-sha"));
        }
        if let Some(member) = m.unpack {
            return match unpack(&part, member, dir, &path(dir, m)) {
                Ok(()) => {
                    let _ = std::fs::remove_file(&part);
                    DlState::Done
                }
                Err(e) => DlState::Failed(e),
            };
        }
        return match std::fs::rename(&part, path(dir, m)) {
            Ok(()) => DlState::Done,
            Err(e) => DlState::Failed(e.to_string()),
        };
    }
}

/// The system's `tar`: the one that comes with Windows (bsdtar, never another `tar.exe` on the PATH);
/// on macOS (bsdtar) and Linux (GNU tar + bzip2) the one on the PATH.
fn tar_exe() -> PathBuf {
    match std::env::var_os("SystemRoot") {
        Some(r) if cfg!(windows) => PathBuf::from(r).join("System32").join("tar.exe"),
        _ => "tar".into(),
    }
}

/// Take `member` out of the `.tar.bz2` `archive` as `to`, with the system's `tar`.
fn unpack(archive: &Path, member: &str, dir: &Path, to: &Path) -> Result<(), String> {
    let tmp = dir.join(format!("{}.unpack", to.file_name().unwrap_or_default().to_string_lossy()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let mut c = std::process::Command::new(tar_exe());
    c.arg("-xjf").arg(archive).arg("-C").arg(&tmp).arg(member).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let r = match c.output() {
        Ok(o) if o.status.success() => std::fs::rename(tmp.join(member), to).map_err(|e| e.to_string()),
        Ok(o) => {
            // tar's own complaint (a damaged archive, no bzip2): file names of the archive, not user data
            folio_log::warn("meetings: tar could not extract the model", &[("code", o.status.code().into()), ("stderr", folio_log::text(String::from_utf8_lossy(&o.stderr))), ("archive", archive.into())]);
            Err(folio_i18n::tr!("meet-lib-unpack-tar", status = o.status.to_string()))
        }
        Err(e) => {
            folio_log::warn("meetings: could not run tar", &[("program", tar_exe().as_path().into()), ("error", folio_log::err(&e))]);
            Err(folio_i18n::tr!("meet-lib-unpack", error = e.to_string()))
        }
    };
    let _ = std::fs::remove_dir_all(&tmp);
    r
}

/// Download bytes `from..total` into `part`. `Ok(false)` = cancelled.
fn get_range(url: &str, part: &Path, from: u64, total: u64, sh: &Shared) -> Result<bool, String> {
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .max_redirects(8)
            .user_agent("Folio")
            .http_status_as_error(false)
            .build(),
    );
    let mut req = agent.get(url);
    if from > 0 {
        req = req.header("Range", &format!("bytes={from}-"));
    }
    let resp = req.call().map_err(|e| folio_i18n::tr!("meet-lib-dl-offline", error = e.to_string()))?;
    let status = resp.status().as_u16();
    let (mut f, mut at) = match status {
        206 => (OpenOptions::new().append(true).open(part).map_err(|e| e.to_string())?, from),
        200 => (File::create(part).map_err(|e| e.to_string())?, 0),
        416 if from >= total => return Ok(true),
        s => return Err(folio_i18n::tr!("meet-lib-dl-status", status = s.to_string())),
    };
    sh.done.store(at, Ordering::Relaxed);
    let mut body = resp.into_body().into_reader();
    let mut buf = vec![0u8; 256 * 1024];
    let mut since_flush = 0usize;
    loop {
        if sh.cancel.load(Ordering::Relaxed) {
            let _ = f.flush();
            return Ok(false);
        }
        let n = body.read(&mut buf).map_err(|e| folio_i18n::tr!("meet-lib-dl-cut", error = e.to_string()))?;
        if n == 0 {
            break;
        }
        let n = n.min((total.saturating_sub(at)) as usize);
        f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        at += n as u64;
        since_flush += n;
        if since_flush > 8 << 20 {
            let _ = f.flush();
            since_flush = 0;
        }
        sh.done.store(at, Ordering::Relaxed);
        if at >= total {
            break;
        }
    }
    f.sync_all().map_err(|e| e.to_string())?;
    if at < total { Err(folio_i18n::tr!("meet-lib-dl-cut-at", at = at.to_string(), total = total.to_string())) } else { Ok(true) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    #[test]
    fn community1_files_live_in_their_folder_and_are_complete_only_together() {
        let ids: std::collections::BTreeSet<&str> = COMMUNITY1_MODELS.iter().map(|m| m.id).collect();
        assert_eq!(ids.len(), COMMUNITY1_MODELS.len());
        for m in &COMMUNITY1_MODELS {
            let name = m.file.strip_prefix("pyannote-community-1/").expect("in its folder");
            assert_eq!(m.url.unwrap().rsplit('/').next().unwrap(), name, "{}", m.id);
            assert_eq!(m.sha256.len(), 64);
            assert!(m.unpack.is_none());
        }
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(community1_dir(dir.path()), None);
        std::fs::create_dir_all(dir.path().join(COMMUNITY1_DIR)).unwrap();
        for m in &COMMUNITY1_MODELS[1..] {
            std::fs::write(path(dir.path(), m), vec![0u8; m.bytes as usize]).unwrap();
        }
        assert_eq!(community1_dir(dir.path()), None, "one file missing");
        let m = &COMMUNITY1_MODELS[0];
        std::fs::write(path(dir.path(), m), vec![0u8; m.bytes as usize]).unwrap();
        assert_eq!(community1_dir(dir.path()), Some(dir.path().join(COMMUNITY1_DIR)));
    }

    #[test]
    fn a_model_in_a_folder_is_imported_into_it() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("min.txt");
        std::fs::write(&src, b"400\n").unwrap();
        let spec = ModelSpec { sha256: "e4df891c484d7abb985dadf539fa1883a646dab6337af5cae4159c587b7050cc", ..COMMUNITY1_MODELS[2] };
        let models = dir.path().join("models");
        assert!(import_inner(&models, &spec, &src, &AtomicU64::new(0), &AtomicBool::new(false)).unwrap());
        assert_eq!(std::fs::read(path(&models, &spec)).unwrap(), b"400\n");
    }

    #[test]
    fn the_catalogue_is_sane_and_the_choice_follows_the_hardware() {
        for m in &CATALOG {
            assert_eq!(m.sha256.len(), 64, "{}", m.id);
            assert!(m.sha256.chars().all(|c| c.is_ascii_hexdigit()));
            let from = if m.id == tiny().id { "https://huggingface.co/TelegramMessenger/TinyASR/resolve/" } else { "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-" };
            assert!(m.url(BASE_URL).starts_with(from));
            assert_eq!(is_tiny(Path::new(m.file)), m.id == tiny().id);
        }
        for m in &SPEAKER_MODELS {
            assert_eq!(m.sha256.len(), 64, "{}", m.id);
            assert!(m.url(BASE_URL).starts_with("https://github.com/k2-fsa/sherpa-onnx/releases/download/"));
        }
        let wake = &crate::wake::MODELS[0];
        assert_eq!(Some(wake.url(BASE_URL).as_str()), wake.url);
        assert!(wake.url(&base_url_at("https://art.example.com/hf/")).starts_with("https://art.example.com/hf/bookbot/sherpa-onnx-"));
        assert_eq!(wake.url("http://127.0.0.1:9/"), format!("http://127.0.0.1:9/{}", wake.file));
        // (nobody said the language: the interface's, Spanish in the tests)
        for l in [None, Some("es"), Some("en"), Some("pt")] {
            assert_eq!(choice(&[], 8, l).id, tiny().id);
            assert_eq!(choice(&[], 2, l).id, tiny().id);
            assert_eq!(choice(&[Gpu { name: "iGPU".into(), vram_mb: 512 }], 8, l).id, tiny().id);
        }
        for l in ["ca", "eu", "gl", "fr"] {
            assert_eq!(choice(&[], 8, Some(l)).id, "small-q5_1");
            assert_eq!(choice(&[], 2, Some(l)).id, "base-q8_0");
        }
        assert_eq!(choice(&[Gpu { name: "RTX".into(), vram_mb: 16_000 }], 2, None).id, "large-v3-turbo-q8_0");
        assert!(needs_gpu(by_id("large-v3-turbo-q8_0").unwrap()) && !needs_gpu(by_id("base-q8_0").unwrap()));
    }

    /// A local HTTP server for `body` that honours `Range` and can drop the connection half way.
    fn serve(body: Vec<u8>, cut_first_at: Option<usize>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}/", l.local_addr().unwrap().port());
        let h = std::thread::spawn(move || {
            let mut ranges = Vec::new();
            for (i, s) in l.incoming().take(if cut_first_at.is_some() { 2 } else { 1 }).enumerate() {
                let mut s = s.unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut from = 0usize;
                loop {
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        from = v.trim().trim_end_matches('-').parse().unwrap();
                        ranges.push(line.trim().to_string());
                    }
                }
                let slice = &body[from..];
                let head = if from > 0 {
                    format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{}\r\nConnection: close\r\n\r\n", slice.len(), body.len() - 1, body.len())
                } else {
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", slice.len())
                };
                s.write_all(head.as_bytes()).unwrap();
                match cut_first_at {
                    Some(c) if i == 0 => {
                        let _ = s.write_all(&slice[..c]);
                    }
                    _ => {
                        let _ = s.write_all(slice);
                    }
                }
            }
            ranges
        });
        (base, h)
    }

    fn fake_spec(body: &[u8]) -> &'static ModelSpec {
        let sha: String = Sha256::digest(body).iter().map(|b| format!("{b:02x}")).collect();
        Box::leak(Box::new(ModelSpec { id: "t", file: "ggml-test.bin", name: "T", label: "", bytes: body.len() as u64, sha256: Box::leak(sha.into_boxed_str()), url: None, unpack: None }))
    }

    fn wait(d: &Download) -> DlState {
        for _ in 0..500 {
            let s = d.state();
            if !matches!(s, DlState::Running | DlState::Verifying) {
                return s;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        d.state()
    }

    #[test]
    fn a_cut_download_resumes_with_range_and_is_checked() {
        let body: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let spec = fake_spec(&body);
        let dir = tempfile::tempdir().unwrap();
        let (base, h) = serve(body.clone(), Some(100_000));
        let d = Download::start(dir.path(), spec, &base);
        assert_eq!(wait(&d), DlState::Done);
        let ranges = h.join().unwrap();
        assert_eq!(ranges.iter().map(|r| r.to_ascii_lowercase()).collect::<Vec<_>>(), vec!["range: bytes=100000-".to_string()], "the second request continued where the first stopped");
        assert_eq!(std::fs::read(path(dir.path(), spec)).unwrap(), body);
        assert_eq!(on_disk(dir.path(), spec), OnDisk::Ready);
        delete(dir.path(), spec).unwrap();
        assert_eq!(on_disk(dir.path(), spec), OnDisk::Missing);
    }

    #[test]
    fn an_archive_is_checked_then_only_its_member_stays() {
        let src = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(src.path().join("pkg")).unwrap();
        std::fs::write(src.path().join("pkg").join("model.onnx"), b"onnx!").unwrap();
        let arc = src.path().join("a.tar.bz2");
        assert!(std::process::Command::new(tar_exe()).arg("-cjf").arg(&arc).arg("-C").arg(src.path()).arg("pkg/model.onnx").status().unwrap().success());
        let body = std::fs::read(&arc).unwrap();
        let mut spec = *fake_spec(&body);
        spec.file = "m.onnx";
        spec.unpack = Some("pkg/model.onnx");
        let spec: &'static ModelSpec = Box::leak(Box::new(spec));
        let dir = tempfile::tempdir().unwrap();
        let (base, h) = serve(body, None);
        let d = Download::start(dir.path(), spec, &base);
        assert_eq!(wait(&d), DlState::Done);
        h.join().unwrap();
        assert_eq!(std::fs::read(path(dir.path(), spec)).unwrap(), b"onnx!");
        assert_eq!(on_disk(dir.path(), spec), OnDisk::Ready);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no archive or scratch folder left");
    }

    #[test]
    fn an_imported_file_or_archive_is_checked_and_installed_without_the_network() {
        let src = tempfile::tempdir().unwrap();
        let body: Vec<u8> = (0..2_000_000u32).map(|i| (i * 31 % 253) as u8).collect();
        let file = src.path().join("ggml-algo.bin");
        std::fs::write(&file, &body).unwrap();
        let spec = fake_spec(&body);
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(part_path(dir.path(), spec), [1u8; 4]).unwrap();
        let (done, cancel) = (AtomicU64::new(0), AtomicBool::new(false));
        assert_eq!(import(dir.path(), spec, &file, &done, &cancel), Ok(true));
        assert_eq!(std::fs::read(path(dir.path(), spec)).unwrap(), body);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no part or scratch file left");
        assert!(file.exists(), "the source stays");
        // an archive (speaker segmentation) is unpacked like a download
        std::fs::create_dir_all(src.path().join("pkg")).unwrap();
        std::fs::write(src.path().join("pkg").join("model.onnx"), b"onnx!").unwrap();
        let arc = src.path().join("a.tar.bz2");
        assert!(std::process::Command::new(tar_exe()).arg("-cjf").arg(&arc).arg("-C").arg(src.path()).arg("pkg/model.onnx").status().unwrap().success());
        let mut a = *fake_spec(&std::fs::read(&arc).unwrap());
        a.file = "m.onnx";
        a.unpack = Some("pkg/model.onnx");
        let dir2 = tempfile::tempdir().unwrap();
        assert_eq!(import(dir2.path(), &a, &arc, &done, &cancel), Ok(true));
        assert_eq!(std::fs::read(path(dir2.path(), &a)).unwrap(), b"onnx!");
        assert_eq!(on_disk(dir2.path(), &a), OnDisk::Ready);
        assert_eq!(std::fs::read_dir(dir2.path()).unwrap().count(), 1);
        // another file is refused and leaves nothing
        let mut wrong = *spec;
        wrong.sha256 = "0000000000000000000000000000000000000000000000000000000000000000";
        let dir3 = tempfile::tempdir().unwrap();
        assert!(import(dir3.path(), &wrong, &file, &done, &cancel).unwrap_err().contains("SHA-256"));
        assert_eq!(std::fs::read_dir(dir3.path()).unwrap().count(), 0);
        assert_eq!(base_url_at("https://mirror.example/hf/"), BASE_URL.replace("https://huggingface.co", "https://mirror.example/hf"));
    }

    #[test]
    fn a_wrong_checksum_is_refused_and_nothing_stays() {
        let body = vec![1u8; 50_000];
        let mut spec = *fake_spec(&body);
        spec.sha256 = "0000000000000000000000000000000000000000000000000000000000000000";
        let spec: &'static ModelSpec = Box::leak(Box::new(spec));
        let dir = tempfile::tempdir().unwrap();
        let (base, h) = serve(body, None);
        let d = Download::start(dir.path(), spec, &base);
        assert!(matches!(wait(&d), DlState::Failed(m) if m.contains("suma de control")));
        h.join().unwrap();
        assert_eq!(on_disk(dir.path(), spec), OnDisk::Missing);
    }

    #[test]
    fn an_unreachable_server_fails_after_retries_and_keeps_the_part() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}/", l.local_addr().unwrap().port());
        drop(l);
        let spec = fake_spec(&[9u8; 1000]);
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(part_path(dir.path(), spec), [9u8; 10]).unwrap();
        let mut d = Download::start(dir.path(), spec, &base);
        std::thread::sleep(Duration::from_millis(300));
        d.pause();
        assert!(matches!(d.state(), DlState::Paused | DlState::Failed(_)), "{:?}", d.state());
        assert_eq!(on_disk(dir.path(), spec), OnDisk::Partial(10));
    }
}
