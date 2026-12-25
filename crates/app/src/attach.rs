//! Pictures and the store: reading the bytes of an image block's source and
//! adding pasted / dropped pictures as attachments.
//!
//! Everything here is blocking and meant to run on a background thread; the
//! store work itself runs on the writer thread (`WriterHandle::run_job`), the
//! only owner of the store connection. Nothing touches the UI thread.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use web_time::Duration;

use anyhow::{Result, anyhow, bail};
use folio_store::Store;
use gpui::ImageFormat;

use crate::image::{self, MAX_BYTES, Source};
use crate::writer::WriterHandle;

/// How many times attachments came from another device since Folio started.
static ARRIVALS: AtomicU64 = AtomicU64::new(0);

/// Attachments of the open notebook came from another device. What a view could not find may be here now: the
/// views notice in their next frame ([`Arrivals::news`]), so the caller repaints.
pub fn arrived() {
    ARRIVALS.fetch_add(1, Ordering::Relaxed);
}

/// Whether the open notebook is synced: what it lacks may still be on its way from another device.
static SYNCED: AtomicBool = AtomicBool::new(false);

/// Said by the window in every frame.
pub fn set_synced(yes: bool) {
    if SYNCED.swap(yes, Ordering::Relaxed) != yes {
        arrived();
    }
}

/// Whether the file at `addr`, that is not here, is expected from another device. (One of this computer's own folders
/// never is.)
pub fn awaited(addr: &str) -> bool {
    SYNCED.load(Ordering::Relaxed) && matches!(image::classify(addr), Source::Attachment(_) | Source::V1Path(_))
}

/// The notebook does not have the attachment: not here yet, or lost. Unlike one that is here and cannot be shown.
#[derive(Debug)]
pub struct Absent;

impl std::fmt::Display for Absent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the attachment is not in the notebook")
    }
}

impl std::error::Error for Absent {}

/// What a view has seen of [`arrived`]. A block often arrives before its file, so a view that keeps «not found»
/// must forget it when [`Arrivals::news`] says so.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Arrivals(u64);

impl Default for Arrivals {
    fn default() -> Self {
        Self::now()
    }
}

impl Arrivals {
    pub fn now() -> Self {
        Self(ARRIVALS.load(Ordering::Relaxed))
    }

    /// Whether attachments came since the last time (once per arrival).
    pub fn news(&mut self) -> bool {
        let now = Self::now();
        std::mem::replace(self, now) != now
    }

    /// Whether attachments came since this was taken: a failure found meanwhile may no longer be one.
    pub fn stale(self) -> bool {
        self != Self::now()
    }
}

/// How long a background caller waits for the writer thread.
const WAIT: Duration = Duration::from_secs(60);

/// What was stored for a new picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    pub hash: String,
    /// The `attachments/<hash>.<ext>` path the image block holds in its text.
    pub path: String,
}

/// A picture ready to draw.
pub struct Loaded {
    pub image: Arc<gpui::Image>,
    pub size: Option<(u32, u32)>,
}

pub fn format_of(b: &[u8]) -> Option<ImageFormat> {
    Some(match image::extension_for(b) {
        _ if image::natural_size(b).is_none() && !b.starts_with(b"\x89PNG") => return None,
        "png" => ImageFormat::Png,
        "jpg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        "bmp" => ImageFormat::Bmp,
        _ => return None,
    })
}

/// Turn bytes into a drawable image (cheap: decoding happens later, in GPUI's loader).
pub fn loaded_from_bytes(bytes: Vec<u8>) -> Result<Loaded> {
    let Some(format) = format_of(&bytes) else { bail!("not a picture Folio can show") };
    let size = image::natural_size(&bytes);
    Ok(Loaded { image: Arc::new(gpui::Image::from_bytes(format, bytes)), size })
}

// ---------------------------------------------------------------- store side

/// Store `bytes` as an attachment (`name` gives the extension) and return its block text.
pub fn add_bytes(store: &mut Store, bytes: &[u8], name: Option<&str>) -> Result<Stored> {
    if bytes.len() as u64 > MAX_BYTES {
        bail!("the picture is larger than {} MiB", MAX_BYTES / (1024 * 1024));
    }
    let owned_name;
    let name = match name {
        Some(n) if !n.is_empty() => n,
        _ => {
            owned_name = format!("image.{}", image::extension_for(bytes));
            &owned_name
        }
    };
    let info = store.add_attachment_bytes(bytes, Some(name), None)?;
    Ok(Stored { path: info.v1_relative_path(), hash: info.hash })
}

/// Store the file at `path` (streamed by the store, never read whole).
pub fn add_file(store: &mut Store, path: &Path) -> Result<Stored> {
    let len = folio_store::fs::metadata(path)?.len();
    if len > MAX_BYTES {
        bail!("the picture is larger than {} MiB", MAX_BYTES / (1024 * 1024));
    }
    let info = store.add_attachment_file(path)?;
    Ok(Stored { path: info.v1_relative_path(), hash: info.hash })
}

/// The blob a source names: the hash itself, or the one a v1 path (`attachments/<name>`) maps to.
pub fn resolve_hash(store: &Store, source: &Source) -> Result<String> {
    match source {
        Source::Attachment(h) => Ok(h.clone()),
        Source::V1Path(p) => {
            let name = p.strip_prefix("attachments/").unwrap_or(p);
            store
                .list_attachments()?
                .into_iter()
                .find(|a| a.original_name.as_deref() == Some(name) || a.v1_relative_path() == *p)
                .map(|a| a.hash)
                .ok_or_else(|| Absent.into())
        }
        _ => bail!("not an attachment"),
    }
}

/// Bytes of the attachment `hash`, or of the one a v1 path (`attachments/<uuid>.png`) names.
pub fn read_source(store: &Store, source: &Source) -> Result<Vec<u8>> {
    let hash = resolve_hash(store, source)?;
    if store.attachment_info(&hash)?.ok_or(Absent)?.size > MAX_BYTES {
        bail!("the picture is too large to show");
    }
    store.read_attachment(&hash)
}

/// Name, size and type of an attached file (for the file, audio and video cards).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileInfo {
    pub name: String,
    pub size: u64,
    pub mime: String,
}

/// What the store knows about the attachment a source names.
pub fn file_info(store: &Store, source: &Source) -> Result<FileInfo> {
    let hash = resolve_hash(store, source)?;
    let info = store.attachment_info(&hash)?.ok_or_else(|| anyhow!("attachment {hash} is not in the notebook"))?;
    let fallback = match source {
        Source::V1Path(p) => p.rsplit('/').next().unwrap_or("").to_string(),
        _ => format!("{}{}", &hash[..8], info.ext),
    };
    Ok(FileInfo { name: info.original_name.clone().filter(|n| !n.is_empty()).unwrap_or(fallback), size: info.size, mime: info.mime })
}

/// Store any file (not only pictures) and return what the block keeps (`url` and a display name).
pub fn add_any_file(store: &mut Store, path: &Path) -> Result<(Stored, FileInfo)> {
    let info = store.add_attachment_file(path)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("archivo").to_string();
    Ok((Stored { path: info.v1_relative_path(), hash: info.hash.clone() }, FileInfo { name, size: info.size, mime: info.mime }))
}

/// Copy the attachment `source` names to `dest` (streamed, decrypted for encrypted notebooks).
/// The file is created new; an existing `dest` is replaced.
pub fn export_to(store: &Store, source: &Source, dest: &Path) -> Result<u64> {
    let hash = resolve_hash(store, source)?;
    let mut reader = store.open_attachment_reader(&hash)?;
    if let Some(dir) = dest.parent() {
        folio_store::fs::create_dir_all(dir)?;
    }
    let mut out = folio_store::fs::File::create(dest)?;
    Ok(std::io::copy(&mut reader, &mut out)?)
}

/// A file name that is safe on Windows (backslash, slash, `:*?"<>|` and controls become `_`, at most 100 chars).
pub fn safe_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '_' } else { c }).collect();
    let clean = clean.trim().trim_matches('.').to_string();
    let clean: String = clean.chars().take(100).collect();
    if clean.is_empty() { "archivo".into() } else { clean }
}

/// Delete the temporary copies in `dir` that are older than `max_age` (best effort: a copy that
/// an application still holds open cannot be deleted and stays until a later cleanup).
pub fn purge_temp(dir: &Path, max_age: Duration) {
    let Ok(entries) = folio_store::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age >= max_age);
        if old {
            let p = e.path();
            if let Err(e) = if folio_store::fs::is_dir(&p) { folio_store::fs::remove_dir_all(&p) } else { folio_store::fs::remove_file(&p) } {
                crate::diag::debug("attachments: could not delete an old temporary copy", &[("path", p.as_path().into()), ("error", crate::diag::err(&e))]);
            }
        }
    }
}

// ---------------------------------------------------------------- background callers

pub fn on_writer<T: Send + 'static>(
    writer: &WriterHandle,
    f: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
) -> Result<T> {
    // What goes wrong comes back as text: that it is not here goes apart, so that who asked can tell.
    let rx = writer.run_job_now("attachment", move |s| match f(s) {
        Err(e) if e.is::<Absent>() => Ok(None),
        r => r.map(Some),
    });
    rx.recv_timeout(WAIT)
        .map_err(|_| {
            crate::diag::error("attachments: the store did not respond in time", &[("wait_ms", crate::diag::ms(WAIT))]);
            anyhow!("timed out talking to the store")
        })?
        .map_err(|e| {
            crate::diag::warn("attachments: the store returned an error", &[("error", crate::diag::text(&e))]);
            anyhow!(e)
        })?
        .ok_or_else(|| Absent.into())
}

/// Get the picture a block points at. Blocking: run it off the UI thread.
pub fn fetch(source: &Source, writer: Option<&WriterHandle>) -> Result<Loaded> {
    let r = fetch_inner(source, writer);
    if let Err(e) = &r {
        let kind = match source {
            Source::Attachment(_) => "attachment",
            Source::V1Path(_) => "old path",
            Source::File(_) => "local file",
            Source::Remote(_) => "remote",
            Source::Empty => "empty",
        };
        crate::diag::warn("image: could not load a block image", &[("source", kind.into()), ("error", crate::diag::err(e))]);
    }
    r
}

fn fetch_inner(source: &Source, writer: Option<&WriterHandle>) -> Result<Loaded> {
    match source {
        Source::Attachment(_) | Source::V1Path(_) => {
            let writer = writer.ok_or_else(|| anyhow!("no notebook open"))?;
            let src = source.clone();
            let bytes = on_writer(writer, move |s| read_source(s, &src))?;
            loaded_from_bytes(bytes)
        }
        Source::File(p) => {
            let path = Path::new(p);
            if !path.is_absolute() {
                bail!("relative file paths are not supported");
            }
            if folio_store::fs::metadata(path)?.len() > MAX_BYTES {
                bail!("the picture is too large to show");
            }
            loaded_from_bytes(folio_store::fs::read(path)?)
        }
        Source::Remote(_) => bail!("remote pictures are not downloaded yet"),
        Source::Empty => bail!("no picture"),
    }
}

// ---------------------------------------------------------------- remote pictures

/// Never download more than this for one remote picture.
pub const REMOTE_MAX_BYTES: u64 = 20 * 1024 * 1024;
/// The whole request (connect, redirects, body) must finish in this time.
const REMOTE_TIMEOUT: Duration = Duration::from_secs(20);
/// A small file can unpack into a huge picture: more pixels than this are not decoded.
const REMOTE_MAX_PIXELS: u64 = 100_000_000;
/// What the remembered pictures take on disk, at most; the ones not seen for longest go first.
const CACHE_MAX_BYTES: u64 = 256 * 1024 * 1024;
/// And none is kept this long without being seen.
const CACHE_MAX_AGE: Duration = Duration::from_secs(90 * 86_400);

/// The cache is a plain folder beside the notebooks: what an encrypted notebook shows is not remembered in it.
static REMEMBER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Where remote pictures are remembered in the data folder.
pub fn remote_cache(data: &Path) -> std::path::PathBuf {
    data.join("cache").join("pictures")
}

/// A notebook opened: whether its remote pictures may be remembered on disk.
pub fn remember_remote(data: &Path, on: bool) {
    REMEMBER.store(on, std::sync::atomic::Ordering::Relaxed);
    // The cache of before did not tell encrypted notebooks apart.
    let _ = folio_store::fs::remove_dir_all(data.join("cache").join("remote-images"));
}

/// The files of the cache: path, size and when it was last seen, since 1970 (the web's files have std's dates, and its
/// clock another type). (Only plain files: a link is not followed.)
fn cached_files(dir: &Path) -> Vec<(std::path::PathBuf, u64, Duration)> {
    let Ok(rd) = folio_store::fs::read_dir(dir) else { return Vec::new() };
    rd.flatten()
        .filter_map(|e| {
            let m = folio_store::fs::symlink_metadata(e.path()).ok().filter(|m| m.is_file())?;
            Some((e.path(), m.len(), m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?))
        })
        .collect()
}

/// What the cache takes.
pub fn cache_size(dir: &Path) -> u64 {
    cached_files(dir).iter().map(|f| f.1).sum()
}

/// «Vaciar».
pub fn empty_cache(dir: &Path) {
    trim_cache(dir, 0, Duration::ZERO);
}

fn trim_cache(dir: &Path, max: u64, age: Duration) {
    let mut files = cached_files(dir);
    files.sort_by_key(|f| std::cmp::Reverse(f.2));
    let now = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).unwrap_or_default();
    let mut kept = 0u64;
    for (p, len, seen) in files {
        let old = now.checked_sub(seen).is_some_and(|e| e >= age);
        if old || kept + len > max {
            // (another window or Folio may have been first)
            let _ = folio_store::fs::remove_file(&p);
        } else {
            kept += len;
        }
    }
}

/// `http://` or `https://` and nothing else (no `file:`, `ftp:`, ...).
pub fn is_http_url(url: &str) -> bool {
    let u = url.trim();
    let l = u.get(..8).unwrap_or(u).to_ascii_lowercase();
    (l.starts_with("http://") || l.starts_with("https://")) && !u.chars().any(char::is_whitespace)
}

/// File name of `url` in the cache: two independent 64-bit FNV-1a style hashes of the address.
pub fn cache_name(url: &str) -> String {
    let mut a: u64 = 0xcbf2_9ce4_8422_2325;
    let mut b: u64 = 0x8422_2325_cbf2_9ce4 ^ url.len() as u64;
    for &x in url.as_bytes() {
        a = (a ^ x as u64).wrapping_mul(0x0000_0100_0000_01b3);
        b = (b.rotate_left(5) ^ x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    format!("{a:016x}{b:016x}")
}

/// Get a remote picture: from `cache_dir` if it was downloaded before, else from the network
/// (http/https only, at most [`REMOTE_MAX_BYTES`], [`REMOTE_TIMEOUT`]) and then stored there.
/// What comes back must be a picture by its first bytes, whatever the server claims.
/// Blocking: run it off the UI thread.
pub fn fetch_remote(url: &str, cache_dir: Option<&Path>) -> Result<Loaded> {
    let cache_dir = cache_dir.filter(|_| REMEMBER.load(std::sync::atomic::Ordering::Relaxed));
    fetch_remote_with(url, cache_dir, REMOTE_MAX_BYTES, REMOTE_TIMEOUT)
}

/// The host of an http(s) address, for the log (never the path or the query, they may carry data).
fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map(|x| x.1).unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    authority.rsplit('@').next().unwrap_or("").to_string()
}

fn fetch_remote_with(url: &str, cache_dir: Option<&Path>, max: u64, timeout: Duration) -> Result<Loaded> {
    let t0 = web_time::Instant::now();
    let r = fetch_remote_inner(url, cache_dir, max, timeout);
    if let Err(e) = &r {
        crate::diag::warn("image: could not fetch a remote image", &[("host", crate::diag::text(host_of(url.trim()))), ("error", crate::diag::err(e)), ("ms", crate::diag::since(t0))]);
    }
    r
}

fn fetch_remote_inner(url: &str, cache_dir: Option<&Path>, max: u64, timeout: Duration) -> Result<Loaded> {
    let url = url.trim();
    let t0 = web_time::Instant::now();
    if !is_http_url(url) {
        bail!("only http and https pictures can be loaded");
    }
    let cached = cache_dir.map(|d| d.join(cache_name(url)));
    if let Some(p) = &cached
        && let Ok(meta) = folio_store::fs::metadata(p)
        && meta.len() <= max
        && let Ok(bytes) = folio_store::fs::read(p)
        && let Ok(l) = loaded_from_bytes(bytes)
    {
        // Seen now: it is the last one to go.
        #[cfg(not(target_arch = "wasm32"))]
        let _ = std::fs::File::options().append(true).open(p).and_then(|f| f.set_modified(std::time::SystemTime::now()));
        crate::diag::debug("image: remote image from cache", &[("host", crate::diag::text(host_of(url))), ("bytes", meta.len().into())]);
        return Ok(l);
    }
    // Never this computer nor the local network, not even through a redirect (`folio_web::guard`).
    let bytes = folio_web::fetch::picture(url, max, timeout, cfg!(test)).map_err(|e| anyhow!("download failed: {e:?}"))?;
    if image::natural_size(&bytes).is_some_and(|(w, h)| w as u64 * h as u64 > REMOTE_MAX_PIXELS) {
        bail!("the picture has too many pixels");
    }
    let loaded = loaded_from_bytes(bytes.clone())?;
    crate::diag::debug("image: remote image downloaded", &[("host", crate::diag::text(host_of(url))), ("bytes", bytes.len().into()), ("ms", crate::diag::since(t0))]);
    if let Some(p) = cached {
        // Best effort: a cache that cannot be written only costs a download next time.
        if let Some(dir) = p.parent()
            && folio_store::fs::create_dir_all(dir).is_ok()
        {
            let tmp = p.with_extension("part");
            if folio_store::fs::write(&tmp, &bytes).is_ok() && folio_store::fs::rename(&tmp, &p).is_err() {
                let _ = folio_store::fs::remove_file(&tmp);
            }
            trim_cache(dir, CACHE_MAX_BYTES, CACHE_MAX_AGE);
        }
    }
    Ok(loaded)
}

/// Where a new picture comes from.
pub enum Incoming {
    Bytes { bytes: Vec<u8>, name: Option<String> },
    File(std::path::PathBuf),
}

/// Store a pasted / dropped picture. Blocking: run it off the UI thread.
pub fn store_incoming(writer: &WriterHandle, incoming: Incoming) -> Result<(Stored, Loaded)> {
    match incoming {
        Incoming::Bytes { bytes, name } => {
            let loaded = loaded_from_bytes(bytes.clone())?;
            let stored = on_writer(writer, move |s| add_bytes(s, &bytes, name.as_deref()))?;
            Ok((stored, loaded))
        }
        Incoming::File(path) => {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !image::is_image_name(name) {
                bail!("{name} is not a picture");
            }
            let len = folio_store::fs::metadata(&path)?.len();
            if len > MAX_BYTES {
                bail!("the picture is larger than {} MiB", MAX_BYTES / (1024 * 1024));
            }
            let loaded = loaded_from_bytes(folio_store::fs::read(&path)?)?;
            let p = path.clone();
            let stored = on_writer(writer, move |s| add_file(s, &p))?;
            Ok((stored, loaded))
        }
    }
}

/// Record that block `block_id` of `page_id` uses attachment `hash` (fire and forget).
pub fn record_ref(writer: &WriterHandle, hash: String, page_id: String, block_id: String) {
    let _ = writer.run_job_now("attachment-ref", move |s| {
        s.add_attachment_ref(&hash, &page_id, &block_id).map(|_| ()).inspect_err(|e| {
            crate::diag::warn("attachments: could not record the use of an attachment", &[("page", crate::diag::text(&page_id)), ("block", crate::diag::text(&block_id)), ("error", crate::diag::err(e))]);
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_store::StoreOptions;

    pub(crate) fn png(w: u32, h: u32) -> Vec<u8> {
        let mut v = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        v.extend(w.to_be_bytes());
        v.extend(h.to_be_bytes());
        v.extend([8, 2, 0, 0, 0]);
        v
    }

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::create(&dir.path().join("n.db"), StoreOptions::default()).unwrap();
        (dir, s)
    }

    #[test]
    fn arrivals_are_noticed_once() {
        let mut seen = Arrivals::now();
        let since = seen;
        arrived();
        assert!(since.stale());
        assert!(seen.news());
        assert!(!seen.news());

        // Here too, because the tests share the counter: only what a synced notebook lacks is on its way.
        let hash = "a".repeat(64);
        assert!(!awaited(&format!("attachments/{hash}.png")), "a notebook that is only here waits for nobody");
        set_synced(true);
        assert!(seen.news(), "what was not found is looked at again");
        assert!(awaited(&format!("attachments/{hash}.png")));
        assert!(!awaited("/tmp/a.png"));
        assert!(!awaited("https://x.org/a.png"));
        set_synced(false);
    }

    #[test]
    fn only_http_addresses_are_remote() {
        assert!(is_http_url("http://127.0.0.1:1/a.png"));
        assert!(is_http_url(" HTTPS://x.org/a "));
        assert!(!is_http_url("file:///c:/a.png"));
        assert!(!is_http_url("ftp://x/a.png"));
        assert!(!is_http_url("c:\\a.png"));
        assert!(!is_http_url("https://x.org/a b"));
        assert!(fetch_remote("file:///c:/a.png", None).is_err());
    }

    #[test]
    fn cache_names_differ_per_address_and_are_stable() {
        assert_eq!(cache_name("http://a/x.png"), cache_name("http://a/x.png"));
        assert_ne!(cache_name("http://a/x.png"), cache_name("http://a/y.png"));
        assert_eq!(cache_name("http://a/x.png").len(), 32);
    }

    /// One-shot HTTP server on 127.0.0.1 (no third-party host is ever contacted by tests).
    fn serve(body: Vec<u8>, content_type: &'static str) -> (String, std::thread::JoinHandle<()>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/pic", l.local_addr().unwrap().port());
        let h = std::thread::spawn(move || {
            if let Ok((mut s, _)) = l.accept() {
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&body);
            }
        });
        (url, h)
    }

    #[test]
    fn a_remote_picture_is_downloaded_once_and_then_served_from_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let (url, h) = serve(png(30, 20), "image/png");
        let l = fetch_remote_with(&url, Some(dir.path()), 1 << 20, Duration::from_secs(5)).unwrap();
        assert_eq!(l.size, Some((30, 20)));
        h.join().unwrap();
        // The server is gone: the second call can only succeed from the cache.
        let again = fetch_remote_with(&url, Some(dir.path()), 1 << 20, Duration::from_secs(2)).unwrap();
        assert_eq!(again.size, Some((30, 20)));
        assert_eq!(folio_store::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_remote_answer_that_is_not_a_picture_is_refused_whatever_it_claims() {
        let dir = tempfile::tempdir().unwrap();
        let (url, h) = serve(b"<html>not a picture</html>".to_vec(), "image/png");
        assert!(fetch_remote_with(&url, Some(dir.path()), 1 << 20, Duration::from_secs(5)).is_err());
        h.join().unwrap();
        assert_eq!(folio_store::fs::read_dir(dir.path()).unwrap().count(), 0, "nothing cached");
    }

    #[test]
    fn a_remote_picture_over_the_cap_is_refused() {
        let mut big = png(30, 20);
        big.resize(5000, 0);
        let (url, h) = serve(big, "image/png");
        assert!(fetch_remote_with(&url, None, 1000, Duration::from_secs(5)).is_err());
        h.join().unwrap();
    }

    #[test]
    fn a_remote_picture_with_too_many_pixels_is_refused() {
        let (url, h) = serve(png(60_000, 60_000), "image/png");
        assert!(fetch_remote_with(&url, None, 1 << 20, Duration::from_secs(5)).is_err());
        h.join().unwrap();
    }

    #[test]
    fn the_cache_forgets_what_was_seen_longest_ago() {
        let dir = tempfile::tempdir().unwrap();
        let now = std::time::SystemTime::now();
        for (name, days) in [("old", 100), ("a", 3), ("b", 2), ("c", 1)] {
            let f = std::fs::File::create(dir.path().join(name)).unwrap();
            f.set_len(100).unwrap();
            f.set_modified(now - Duration::from_secs(days * 86_400)).unwrap();
        }
        let left = || {
            let mut v: Vec<String> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            v.sort();
            v
        };
        trim_cache(dir.path(), 1000, CACHE_MAX_AGE);
        assert_eq!(left(), ["a", "b", "c"]);
        trim_cache(dir.path(), 250, CACHE_MAX_AGE);
        assert_eq!(left(), ["b", "c"]);
        assert_eq!(cache_size(dir.path()), 200);
        empty_cache(dir.path());
        assert!(left().is_empty());
    }

    #[test]
    fn an_unreachable_server_fails_without_hanging() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/x.png", l.local_addr().unwrap().port());
        drop(l);
        let t = web_time::Instant::now();
        assert!(fetch_remote_with(&url, None, 1000, Duration::from_secs(3)).is_err());
        assert!(t.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn pasted_bytes_become_an_attachment_with_a_canonical_path_and_a_reference() {
        let (_d, mut s) = store();
        let page = s.create_page(None, "p").unwrap().id;
        let bytes = png(30, 20);
        let st = add_bytes(&mut s, &bytes, None).unwrap();
        assert!(st.path.starts_with("attachments/") && st.path.ends_with(".png"), "{}", st.path);
        assert_eq!(image::classify(&st.path), Source::Attachment(st.hash.clone()));
        s.add_attachment_ref(&st.hash, &page, "blk1").unwrap();
        assert_eq!(s.attachment_refs(&st.hash).unwrap().len(), 1);
        // the same picture again is stored once
        assert_eq!(add_bytes(&mut s, &bytes, Some("again.png")).unwrap().hash, st.hash);
        assert_eq!(s.list_attachments().unwrap().len(), 1);
        // and reads back through the source the block holds
        assert_eq!(read_source(&s, &Source::Attachment(st.hash)).unwrap(), bytes);
    }

    #[test]
    fn dropped_files_are_stored_by_content_and_v1_names_resolve_by_original_name() {
        let (d, mut s) = store();
        let f = d.path().join("cat.png");
        folio_store::fs::write(&f, png(5, 4)).unwrap();
        let st = add_file(&mut s, &f).unwrap();
        let by_name = read_source(&s, &Source::V1Path("attachments/cat.png".into())).unwrap();
        assert_eq!(by_name, png(5, 4));
        assert!(read_source(&s, &Source::V1Path("attachments/missing.png".into())).is_err());
        assert!(read_source(&s, &Source::Remote("https://x".into())).is_err());
        assert_eq!(st.path, format!("attachments/{}.png", st.hash));
    }

    #[test]
    fn loading_checks_the_bytes_and_reads_the_size_from_the_header() {
        let l = loaded_from_bytes(png(640, 480)).unwrap();
        assert_eq!(l.size, Some((640, 480)));
        assert!(loaded_from_bytes(b"not a picture".to_vec()).is_err());
        assert!(fetch(&Source::Remote("https://x/a.png".into()), None).is_err());
        assert!(fetch(&Source::Attachment("0".repeat(64)), None).is_err());
    }

    #[test]
    fn file_sources_must_be_absolute_and_readable() {
        let (d, _s) = store();
        let f = d.path().join("a.png");
        folio_store::fs::write(&f, png(2, 2)).unwrap();
        assert_eq!(fetch(&Source::File(f.to_string_lossy().into()), None).unwrap().size, Some((2, 2)));
        assert!(fetch(&Source::File("a.png".into()), None).is_err());
    }
}
