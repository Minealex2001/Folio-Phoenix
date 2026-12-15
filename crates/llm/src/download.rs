//! Downloading the engine's models (the catalogue's GGUF files), as Meetings downloads Whisper
//! (`crates/meeting/src/models.rs`): a `.part` file that resumes with `Range`, a free-space check, the
//! SHA-256 of the catalogue, an atomic rename, pause and cancel, progress.
//!
//! Files go in `<models dir>/llm/` ([`dir`]), outside every notebook: the weights are public, large and shared
//! by all notebooks. The app decides the models dir (it honours `FOLIO_MODELS_DIR`); this module takes it.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::catalog::ModelSpec;

/// `<models dir>/llm`.
pub fn dir(models_dir: &Path) -> PathBuf {
    models_dir.join("llm")
}

/// Where the model is (or will be) in `llm_dir` (the folder [`dir`] returns).
pub fn path(llm_dir: &Path, m: &ModelSpec) -> PathBuf {
    llm_dir.join(m.file)
}

fn part_path(llm_dir: &Path, m: &ModelSpec) -> PathBuf {
    llm_dir.join(format!("{}.part", m.file))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnDisk {
    /// Complete (the size is right; the checksum was checked when it was downloaded).
    Ready,
    /// A paused or broken download: bytes so far.
    Partial(u64),
    Missing,
}

pub fn on_disk(llm_dir: &Path, m: &ModelSpec) -> OnDisk {
    if std::fs::metadata(path(llm_dir, m)).is_ok_and(|x| x.len() == m.bytes) {
        return OnDisk::Ready;
    }
    match std::fs::metadata(part_path(llm_dir, m)) {
        Ok(x) if x.len() > 0 => OnDisk::Partial(x.len()),
        _ => OnDisk::Missing,
    }
}

/// Delete a model and any partial download of it (cancel = pause, then this).
pub fn delete(llm_dir: &Path, m: &ModelSpec) -> std::io::Result<()> {
    for p in [path(llm_dir, m), part_path(llm_dir, m)] {
        match std::fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

fn import_path(llm_dir: &Path, m: &ModelSpec) -> PathBuf {
    llm_dir.join(format!("{}.import", m.file))
}

/// Install `src`, a copy of `m` the user already has (downloaded elsewhere, from a shared folder…), without the
/// network: it is copied into `llm_dir` while its SHA-256 is computed, checked against the catalogue and renamed
/// into place, as a download is. `src` is only read. `done` counts the bytes copied; `cancel` stops the copy and
/// removes it. `Ok(false)` = cancelled. Blocking: run it off the UI thread.
pub fn import(llm_dir: &Path, m: &ModelSpec, src: &Path, done: &AtomicU64, cancel: &AtomicBool) -> Result<bool, String> {
    let started = Instant::now();
    folio_log::info("llm: importar modelo, inicio", &[("modelo", folio_log::text(m.file)), ("origen", src.into()), ("bytes_esperados", m.bytes.into())]);
    let r = import_inner(llm_dir, m, src, done, cancel);
    match &r {
        Ok(true) => folio_log::info("llm: importar modelo, hecho", &[("modelo", folio_log::text(m.file)), ("bytes", m.bytes.into()), ("duración_ms", folio_log::since(started))]),
        Ok(false) => folio_log::info("llm: importar modelo, cancelado", &[("modelo", folio_log::text(m.file)), ("bytes_copiados", done.load(Ordering::Relaxed).into()), ("duración_ms", folio_log::since(started))]),
        Err(e) => folio_log::warn("llm: importar modelo, fallido", &[("modelo", folio_log::text(m.file)), ("origen", src.into()), ("error", folio_log::text(e)), ("duración_ms", folio_log::since(started))]),
    }
    r
}

fn import_inner(llm_dir: &Path, m: &ModelSpec, src: &Path, done: &AtomicU64, cancel: &AtomicBool) -> Result<bool, String> {
    let len = std::fs::metadata(src).map_err(|e| format!("No se puede leer el fichero: {}", e.kind()))?.len();
    if len != m.bytes {
        return Err(format!("El fichero no tiene el tamaño de {} ({} bytes y debería tener {}): está incompleto o es otra versión.", m.name, len, m.bytes));
    }
    std::fs::create_dir_all(llm_dir).map_err(|e| format!("No se puede crear la carpeta de modelos: {}", e.kind()))?;
    if let Some(free) = disk_free(llm_dir)
        && free < m.bytes + 100_000_000
    {
        return Err(format!("No hay espacio: hacen falta {} MB y quedan {} MB.", m.bytes / 1_000_000, free / 1_000_000));
    }
    let tmp = import_path(llm_dir, m);
    let r = copy_hashing(src, &tmp, done, cancel);
    let sha = match r {
        Ok(Some(h)) => h,
        Ok(None) => {
            let _ = std::fs::remove_file(&tmp);
            return Ok(false);
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    };
    if sha != m.sha256 {
        let _ = std::fs::remove_file(&tmp);
        folio_log::warn("llm: importar modelo, SHA-256 distinto", &[("modelo", folio_log::text(m.file)), ("esperado", folio_log::text(m.sha256)), ("obtenido", folio_log::text(&sha))]);
        return Err(format!("El fichero no coincide con la huella SHA-256 de {}: no es el modelo oficial o está dañado. No se ha copiado.", m.name));
    }
    std::fs::rename(&tmp, path(llm_dir, m)).map_err(|e| {
        folio_log::warn("llm: importar modelo, no se pudo renombrar", &[("error", folio_log::err(&e))]);
        let _ = std::fs::remove_file(&tmp);
        format!("No se pudo guardar el modelo: {}", e.kind())
    })?;
    // a paused download of the same model is no longer needed
    let _ = std::fs::remove_file(part_path(llm_dir, m));
    Ok(true)
}

/// Copy `src` to `to`, returning the SHA-256 of what was copied (`None` when cancelled).
pub(crate) fn copy_hashing(src: &Path, to: &Path, done: &AtomicU64, cancel: &AtomicBool) -> Result<Option<String>, String> {
    let mut f = File::open(src).map_err(|e| format!("No se puede leer el fichero: {}", e.kind()))?;
    let mut out = File::create(to).map_err(|e| format!("No se puede escribir en la carpeta de modelos: {}", e.kind()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut at = 0u64;
    done.store(0, Ordering::Relaxed);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = f.read(&mut buf).map_err(|e| format!("No se puede leer el fichero: {}", e.kind()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| format!("No se pudo copiar el modelo: {}", e.kind()))?;
        at += n as u64;
        done.store(at, Ordering::Relaxed);
    }
    out.sync_all().map_err(|e| format!("No se pudo copiar el modelo: {}", e.kind()))?;
    Ok(Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect()))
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

/// Free bytes for this user on the volume holding `path` (its nearest existing parent).
pub fn disk_free(path: &Path) -> Option<u64> {
    let mut p = path;
    while !p.exists() {
        p = p.parent()?;
    }
    sys::disk_free(p)
}

#[derive(Clone, Debug, PartialEq)]
pub enum DlState {
    Running,
    Verifying,
    Done,
    Paused,
    /// Cancelled: the partial file was deleted.
    Cancelled,
    /// Not enough free space: bytes needed and free.
    DiskLow { need: u64, free: u64 },
    Failed(String),
}

struct Shared {
    done: AtomicU64,
    stop: AtomicBool,
    cancel: AtomicBool,
    state: Mutex<DlState>,
}

/// A download on its own thread. Dropping it pauses it (the `.part` file stays for later).
pub struct Download {
    pub model: &'static ModelSpec,
    sh: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Download {
    /// Start (or resume) downloading `model` from its Hugging Face URL into `llm_dir` (a mirror: [`Download::start_from`]
    /// with [`ModelSpec::url_at`]).
    pub fn start(llm_dir: &Path, model: &'static ModelSpec) -> Self {
        Self::start_from(llm_dir, model, &model.url())
    }

    /// The same from another URL (tests serve the file locally).
    pub fn start_from(llm_dir: &Path, model: &'static ModelSpec, url: &str) -> Self {
        let sh = Arc::new(Shared { done: AtomicU64::new(0), stop: AtomicBool::new(false), cancel: AtomicBool::new(false), state: Mutex::new(DlState::Running) });
        let (s2, dir, url) = (sh.clone(), llm_dir.to_path_buf(), url.to_string());
        let thread = std::thread::Builder::new()
            .name("folio-llm-download".into())
            .spawn(move || {
                let started = Instant::now();
                let from = std::fs::metadata(part_path(&dir, model)).map(|x| x.len()).unwrap_or(0);
                folio_log::info("llm: descarga de modelo, inicio", &[("modelo", folio_log::text(model.file)), ("host", folio_log::text(crate::logged::download_host(&url))), ("bytes_esperados", model.bytes.into()), ("reanuda_desde", from.into())]);
                let mut r = fetch(&dir, model, &url, &s2);
                if s2.cancel.load(Ordering::SeqCst) {
                    let _ = std::fs::remove_file(part_path(&dir, model));
                    r = DlState::Cancelled;
                }
                let got = s2.done.load(Ordering::Relaxed);
                let secs = started.elapsed().as_secs_f64().max(0.001);
                let rate_kib = (got.saturating_sub(from) as f64 / 1024.0 / secs) as u64;
                let f = |state: &'static str| [("modelo", folio_log::text(model.file)), ("estado", state.into()), ("bytes", got.into()), ("bytes_esperados", model.bytes.into()), ("velocidad_media_kib_s", rate_kib.into()), ("duración_ms", folio_log::since(started))];
                match &r {
                    DlState::Done => folio_log::info("llm: descarga de modelo, fin", &f("hecha")),
                    DlState::Paused => folio_log::info("llm: descarga de modelo, fin", &f("pausada")),
                    DlState::Cancelled => folio_log::info("llm: descarga de modelo, fin", &f("cancelada")),
                    DlState::DiskLow { need, free } => folio_log::warn("llm: descarga de modelo sin espacio", &[("modelo", folio_log::text(model.file)), ("necesita_bytes", (*need).into()), ("libre_bytes", (*free).into())]),
                    DlState::Failed(e) => folio_log::warn("llm: descarga de modelo fallida", &[("modelo", folio_log::text(model.file)), ("host", folio_log::text(crate::logged::download_host(&url))), ("error", folio_log::text(e)), ("bytes", got.into()), ("bytes_esperados", model.bytes.into()), ("duración_ms", folio_log::since(started))]),
                    DlState::Running | DlState::Verifying => {}
                }
                *s2.state.lock().unwrap() = r;
            })
            .expect("spawn download");
        Self { model, sh, thread: Some(thread) }
    }

    /// (bytes so far, total).
    pub fn progress(&self) -> (u64, u64) {
        (self.sh.done.load(Ordering::Relaxed), self.model.bytes)
    }

    pub fn state(&self) -> DlState {
        self.sh.state.lock().unwrap().clone()
    }

    /// Ended (done, paused, cancelled or failed)?
    pub fn finished(&self) -> bool {
        !matches!(self.state(), DlState::Running | DlState::Verifying)
    }

    /// Stop; what was downloaded stays for a later [`Download::start`].
    pub fn pause(&mut self) {
        self.sh.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }

    /// Stop and delete the partial file.
    pub fn cancel(&mut self) {
        self.sh.cancel.store(true, Ordering::SeqCst);
        self.pause();
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        self.pause();
    }
}

fn fetch(dir: &Path, m: &ModelSpec, url: &str, sh: &Shared) -> DlState {
    if let Err(e) = std::fs::create_dir_all(dir) {
        folio_log::warn("llm: descarga de modelo, no se pudo crear la carpeta", &[("ruta", dir.into()), ("error", folio_log::err(&e))]);
        return DlState::Failed(format!("No se puede crear la carpeta de modelos: {}", e.kind()));
    }
    let part = part_path(dir, m);
    let mut tries = 0;
    loop {
        let have = std::fs::metadata(&part).map(|x| x.len()).unwrap_or(0).min(m.bytes);
        sh.done.store(have, Ordering::Relaxed);
        if have < m.bytes {
            let need = m.bytes - have;
            // room for the file and a margin (10 % + 100 MB), as Meetings does
            if let Some(free) = disk_free(dir)
                && free < need + need / 10 + 100_000_000
            {
                return DlState::DiskLow { need, free };
            }
            match get_range(url, &part, have, m.bytes, sh) {
                Ok(true) => {}
                Ok(false) => return DlState::Paused,
                Err(e) => {
                    tries += 1;
                    folio_log::warn("llm: descarga de modelo, intento fallido", &[("modelo", folio_log::text(m.file)), ("intento", tries.into()), ("de", 4.into()), ("bytes", sh.done.load(Ordering::Relaxed).into()), ("error", folio_log::text(&e))]);
                    if tries > 3 {
                        return DlState::Failed(e);
                    }
                    for _ in 0..(10 * (1 << (tries - 1))) {
                        if sh.stop.load(Ordering::Relaxed) {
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
            Err(e) => {
                folio_log::warn("llm: descarga de modelo, no se pudo leer para verificar", &[("error", folio_log::err(&e))]);
                return DlState::Failed(format!("No se pudo leer el modelo descargado: {}", e.kind()));
            }
        };
        if got != m.sha256 {
            folio_log::warn("llm: descarga de modelo, SHA-256 distinto", &[("modelo", folio_log::text(m.file)), ("esperado", folio_log::text(m.sha256)), ("obtenido", folio_log::text(&got)), ("bytes", m.bytes.into())]);
            let _ = std::fs::remove_file(&part);
            return DlState::Failed("El fichero descargado no coincide con su suma de control; se ha borrado.".into());
        }
        return match std::fs::rename(&part, path(dir, m)) {
            Ok(()) => DlState::Done,
            Err(e) => {
                folio_log::warn("llm: descarga de modelo, no se pudo renombrar", &[("error", folio_log::err(&e))]);
                DlState::Failed(format!("No se pudo guardar el modelo: {}", e.kind()))
            }
        };
    }
}

/// Download bytes `from..total` into `part`. `Ok(false)` = stopped.
fn get_range(url: &str, part: &Path, from: u64, total: u64, sh: &Shared) -> Result<bool, String> {
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_recv_body(None)
            .max_redirects(8)
            .user_agent("Folio")
            .http_status_as_error(false)
            .build(),
    );
    let mut req = agent.get(url);
    if from > 0 {
        req = req.header("Range", &format!("bytes={from}-"));
    }
    let resp = req.call().map_err(|e| format!("Sin conexión con el servidor de modelos: {e}"))?;
    let status = resp.status().as_u16();
    folio_log::debug("llm: descarga de modelo, respuesta", &[("estado", status.into()), ("desde", from.into()), ("host", folio_log::text(crate::logged::download_host(url)))]);
    let (mut f, mut at) = match status {
        206 => (OpenOptions::new().append(true).open(part).map_err(|e| e.to_string())?, from),
        200 => (File::create(part).map_err(|e| e.to_string())?, 0),
        416 if from >= total => return Ok(true),
        s => return Err(format!("El servidor de modelos respondió {s}")),
    };
    sh.done.store(at, Ordering::Relaxed);
    let mut body = resp.into_body().into_reader();
    let mut buf = vec![0u8; 256 * 1024];
    let mut since_flush = 0usize;
    loop {
        if sh.stop.load(Ordering::Relaxed) {
            let _ = f.flush();
            return Ok(false);
        }
        let n = body.read(&mut buf).map_err(|e| format!("La descarga se cortó: {e}"))?;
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
    if at < total { Err(format!("La descarga se cortó en {at} de {total} bytes")) } else { Ok(true) }
}

#[cfg(windows)]
mod sys {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    pub fn disk_free(p: &Path) -> Option<u64> {
        let w: Vec<u16> = p.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let mut free = 0u64;
        // SAFETY: NUL-terminated path; out pointers valid or null.
        let ok = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(w.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
        (ok != 0).then_some(free)
    }
}

#[cfg(unix)]
mod sys {
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    pub fn disk_free(p: &Path) -> Option<u64> {
        let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
        // SAFETY: valid C string; zeroed out struct the call fills.
        unsafe {
            let mut s: libc::statvfs = std::mem::zeroed();
            if libc::statvfs(c.as_ptr(), &mut s) != 0 {
                return None;
            }
            // blocks available to unprivileged users × fragment size
            #[allow(clippy::unnecessary_cast)]
            Some(s.f_bavail as u64 * s.f_frsize as u64)
        }
    }
}

#[cfg(not(any(windows, unix)))]
mod sys {
    pub fn disk_free(_: &std::path::Path) -> Option<u64> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Role;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    /// A local HTTP server for `body` that honours `Range` and can drop the connection half way.
    fn serve(body: Vec<u8>, cut_first_at: Option<usize>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/m.gguf", l.local_addr().unwrap().port());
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
                        ranges.push(line.trim().to_ascii_lowercase());
                    }
                }
                let slice = &body[from..];
                let head = if from > 0 {
                    format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{}\r\nConnection: close\r\n\r\n", slice.len(), body.len() - 1, body.len())
                } else {
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", slice.len())
                };
                s.write_all(head.as_bytes()).unwrap();
                let _ = match cut_first_at {
                    Some(c) if i == 0 => s.write_all(&slice[..c]),
                    _ => s.write_all(slice),
                };
            }
            ranges
        });
        (url, h)
    }

    fn spec(body: &[u8]) -> &'static ModelSpec {
        let sha: String = Sha256::digest(body).iter().map(|b| format!("{b:02x}")).collect();
        let mut m = *crate::catalog::get(crate::catalog::TINY_CHAT);
        m.file = "test-model.gguf";
        m.bytes = body.len() as u64;
        m.sha256 = Box::leak(sha.into_boxed_str());
        assert_eq!(m.role, Role::Chat);
        Box::leak(Box::new(m))
    }

    fn wait(d: &Download) -> DlState {
        for _ in 0..500 {
            if d.finished() {
                return d.state();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        d.state()
    }

    #[test]
    fn a_cut_download_resumes_with_range_and_is_checked() {
        let body: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let m = spec(&body);
        let root = tempfile::tempdir().unwrap();
        let d = dir(root.path());
        let (url, h) = serve(body.clone(), Some(100_000));
        let dl = Download::start_from(&d, m, &url);
        assert_eq!(wait(&dl), DlState::Done);
        assert_eq!(h.join().unwrap(), vec!["range: bytes=100000-".to_string()], "the second request continued where the first stopped");
        assert_eq!(std::fs::read(path(&d, m)).unwrap(), body);
        assert_eq!(on_disk(&d, m), OnDisk::Ready);
        assert_eq!(dl.progress(), (body.len() as u64, body.len() as u64));
        assert!(d.ends_with("llm"));
        delete(&d, m).unwrap();
        assert_eq!(on_disk(&d, m), OnDisk::Missing);
    }

    #[test]
    fn a_wrong_checksum_is_refused_and_nothing_stays() {
        let body = vec![1u8; 50_000];
        let mut m = *spec(&body);
        m.sha256 = "0000000000000000000000000000000000000000000000000000000000000000";
        let m: &'static ModelSpec = Box::leak(Box::new(m));
        let root = tempfile::tempdir().unwrap();
        let (url, h) = serve(body, None);
        let dl = Download::start_from(root.path(), m, &url);
        assert!(matches!(wait(&dl), DlState::Failed(e) if e.contains("suma de control")));
        h.join().unwrap();
        assert_eq!(on_disk(root.path(), m), OnDisk::Missing);
    }

    #[test]
    fn pause_keeps_the_part_and_cancel_deletes_it() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/m.gguf", l.local_addr().unwrap().port());
        drop(l);
        let m = spec(&[9u8; 1000]);
        let root = tempfile::tempdir().unwrap();
        std::fs::write(part_path(root.path(), m), [9u8; 10]).unwrap();
        let mut dl = Download::start_from(root.path(), m, &url);
        std::thread::sleep(Duration::from_millis(300));
        dl.pause();
        assert!(matches!(dl.state(), DlState::Paused | DlState::Failed(_)), "{:?}", dl.state());
        assert_eq!(on_disk(root.path(), m), OnDisk::Partial(10));
        let mut dl = Download::start_from(root.path(), m, &url);
        std::thread::sleep(Duration::from_millis(100));
        dl.cancel();
        assert_eq!(dl.state(), DlState::Cancelled);
        assert_eq!(on_disk(root.path(), m), OnDisk::Missing);
    }

    #[test]
    fn an_imported_file_is_checked_copied_and_left_where_it_was() {
        let body: Vec<u8> = (0..3_000_000u32).map(|i| (i * 13 % 251) as u8).collect();
        let m = spec(&body);
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("descargado.gguf");
        std::fs::write(&src, &body).unwrap();
        let d = dir(root.path());
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(part_path(&d, m), [1u8; 10]).unwrap();
        let (done, cancel) = (AtomicU64::new(0), AtomicBool::new(false));
        assert_eq!(import(&d, m, &src, &done, &cancel), Ok(true));
        assert_eq!(on_disk(&d, m), OnDisk::Ready);
        assert_eq!(std::fs::read(path(&d, m)).unwrap(), body);
        assert_eq!(std::fs::read(&src).unwrap(), body, "the source is only read");
        assert_eq!(done.load(Ordering::Relaxed), body.len() as u64);
        assert!(!part_path(&d, m).exists() && !import_path(&d, m).exists());
    }

    #[test]
    fn an_import_with_another_size_or_checksum_or_cancelled_leaves_nothing() {
        let body = vec![5u8; 200_000];
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("m.gguf");
        std::fs::write(&src, &body).unwrap();
        let (done, cancel) = (AtomicU64::new(0), AtomicBool::new(false));
        let mut short = *spec(&body);
        short.bytes += 1;
        assert!(import(root.path(), &short, &src, &done, &cancel).unwrap_err().contains("tamaño"));
        let mut wrong = *spec(&body);
        wrong.sha256 = "0000000000000000000000000000000000000000000000000000000000000000";
        assert!(import(root.path(), &wrong, &src, &done, &cancel).unwrap_err().contains("SHA-256"));
        assert_eq!(on_disk(root.path(), &wrong), OnDisk::Missing);
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(import(root.path(), spec(&body), &src, &done, &cancel), Ok(false));
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1, "only the source is left");
    }

    #[test]
    fn a_mirror_keeps_the_hugging_face_paths() {
        let m = crate::catalog::get(crate::catalog::TINY_CHAT);
        assert_eq!(m.url_at("https://artifactory.example/api/huggingfaceml/hf/"), m.url().replace("https://huggingface.co", "https://artifactory.example/api/huggingfaceml/hf"));
    }

    #[test]
    fn free_space_is_known() {
        let d = tempfile::tempdir().unwrap();
        if cfg!(any(windows, unix)) {
            assert!(disk_free(d.path()).unwrap() > 0);
            assert!(disk_free(&d.path().join("not").join("yet")).unwrap() > 0);
        }
    }
}
