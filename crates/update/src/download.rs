//! Downloads: HTTPS only, redirects followed by hand and only to the allowed hosts, resume after a
//! cut, size and SHA-256 checked before the file counts. A file that fails a check is deleted.
//!
//! The file is written to `<dest>.partial` and renamed to `<dest>` only once its size and hash match
//! the signed index. Resuming re-hashes what is already on disk and asks for the rest with `Range`;
//! a server that answers 200 instead of 206 restarts it from zero.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::error::{Result, UpdateError};
use crate::index::Asset;

/// Hosts the release files are served from: GitHub releases redirect from github.com to one of the
/// asset hosts (https://docs.github.com/en/repositories/releasing-projects-on-github/linking-to-releases).
pub const GITHUB_HOSTS: &[&str] = &["github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com"];
const MAX_REDIRECTS: usize = 5;
const CHUNK: usize = 256 * 1024;

/// A file on disk whose size and SHA-256 matched the index when it was checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedFile {
    pub path: PathBuf,
    pub size: u64,
    pub sha256: String,
}

/// Progress: (bytes done, bytes total).
pub type Progress<'a> = &'a (dyn Fn(u64, u64) + Sync);

#[derive(Clone, Debug)]
pub struct Fetcher {
    hosts: Vec<String>,
    /// Tests only: plain HTTP to 127.0.0.1 / localhost.
    allow_http_loopback: bool,
    timeout: Duration,
}

impl Fetcher {
    pub fn github() -> Fetcher {
        Fetcher { hosts: GITHUB_HOSTS.iter().map(|s| s.to_string()).collect(), allow_http_loopback: false, timeout: Duration::from_secs(30) }
    }

    /// For tests against a local server: these hosts, plus plain HTTP to the loopback address.
    pub fn for_tests(hosts: &[&str]) -> Fetcher {
        Fetcher { hosts: hosts.iter().map(|s| s.to_string()).collect(), allow_http_loopback: true, timeout: Duration::from_secs(10) }
    }

    fn agent(&self) -> ureq::Agent {
        ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(self.timeout))
            .timeout_per_read(Some(self.timeout))
            .user_agent(concat!("Folio-updater/", env!("CARGO_PKG_VERSION")))
            .build()
            .into()
    }

    /// Whether Folio may fetch from this URL.
    pub fn check_url(&self, url: &str) -> Result<()> {
        let uri: ureq::http::Uri = url.parse().map_err(|_| UpdateError::ForbiddenUrl(url.into()))?;
        let host = uri.host().unwrap_or("").to_ascii_lowercase();
        let loopback = matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]" | "::1");
        let ok = match uri.scheme_str() {
            Some("https") => self.hosts.contains(&host),
            Some("http") => self.allow_http_loopback && loopback && self.hosts.contains(&host),
            _ => false,
        };
        if ok && uri.authority().is_some_and(|a| !a.as_str().contains('@')) { Ok(()) } else { Err(UpdateError::ForbiddenUrl(url.into())) }
    }

    /// GET with redirects checked hop by hop. Returns the final response (2xx or 416).
    fn get(&self, url: &str, range_from: Option<u64>) -> Result<ureq::http::Response<ureq::Body>> {
        let agent = self.agent();
        let mut url = url.to_string();
        for _ in 0..=MAX_REDIRECTS {
            self.check_url(&url)?;
            let mut req = agent.get(&url);
            if let Some(n) = range_from {
                req = req.header("Range", format!("bytes={n}-"));
            }
            let t0 = std::time::Instant::now();
            let resp = req.call().map_err(|e| {
                folio_log::warn("actualizar: la petición no llegó", &[("host", host_of(&url)), ("rango_desde", range_from.into()), ("tiempo_ms", folio_log::since(t0)), ("error", folio_log::err(&e))]);
                UpdateError::Network(e.to_string())
            })?;
            let status = resp.status().as_u16();
            folio_log::debug("actualizar: respuesta", &[("host", host_of(&url)), ("estado", status.into()), ("tiempo_ms", folio_log::since(t0))]);
            match status {
                200..=299 | 416 => return Ok(resp),
                301 | 302 | 303 | 307 | 308 => {
                    let loc = resp.headers().get("location").and_then(|v| v.to_str().ok()).ok_or(UpdateError::Http(status))?;
                    url = resolve(&url, loc).ok_or_else(|| UpdateError::ForbiddenUrl(loc.into()))?;
                    folio_log::debug("actualizar: redirección", &[("estado", status.into()), ("a_host", host_of(&url))]);
                }
                _ => {
                    folio_log::warn("actualizar: el servidor respondió con error", &[("host", host_of(&url)), ("estado", status.into())]);
                    return Err(UpdateError::Http(status));
                }
            }
        }
        Err(UpdateError::TooManyRedirects)
    }

    /// A small file (an index), at most `max` bytes.
    pub fn get_small(&self, url: &str, max: u64) -> Result<Vec<u8>> {
        let resp = self.get(url, None)?;
        if resp.status().as_u16() != 200 {
            return Err(UpdateError::Http(resp.status().as_u16()));
        }
        let mut out = Vec::new();
        resp.into_body().into_with_config().limit(max + 1).reader().read_to_end(&mut out).map_err(|e| UpdateError::Network(e.to_string()))?;
        if out.len() as u64 > max {
            return Err(UpdateError::BadIndex("demasiado grande".into()));
        }
        Ok(out)
    }

    /// Download `asset` to `dest`, resuming `<dest>.partial` if it is there.
    pub fn download(&self, asset: &Asset, dest: &Path, progress: Progress, cancel: &AtomicBool) -> Result<VerifiedFile> {
        let partial = partial_path(dest);
        let t0 = std::time::Instant::now();
        let already = fs::metadata(&partial).map(|m| m.len()).unwrap_or(0);
        folio_log::info("actualizar: empieza la descarga", &[("host", host_of(&asset.url)), ("bytes_totales", asset.size.into()), ("bytes_ya_bajados", already.into())]);
        let r = self.download_inner(asset, dest, &partial, progress, cancel);
        match &r {
            Ok(v) => folio_log::info("actualizar: descarga terminada y verificada", &[("bytes", v.size.into()), ("sha256", folio_log::text(&v.sha256)), ("tiempo_ms", folio_log::since(t0))]),
            Err(UpdateError::Cancelled) => folio_log::info("actualizar: descarga cancelada", &[("tiempo_ms", folio_log::since(t0))]),
            Err(e) => folio_log::warn("actualizar: la descarga falló", &[("host", host_of(&asset.url)), ("error", folio_log::err(e)), ("tiempo_ms", folio_log::since(t0))]),
        }
        match &r {
            // Keep what arrived for a later resume; drop anything proven wrong.
            Err(UpdateError::Network(_) | UpdateError::Cancelled | UpdateError::Http(_) | UpdateError::Io(_)) => {}
            Err(_) => {
                let _ = fs::remove_file(&partial);
            }
            Ok(_) => {}
        }
        r
    }

    fn download_inner(&self, asset: &Asset, dest: &Path, partial: &Path, progress: Progress, cancel: &AtomicBool) -> Result<VerifiedFile> {
        self.check_url(&asset.url)?;
        if let Some(dir) = dest.parent() {
            fs::create_dir_all(dir)?;
        }
        // What is already there (a previous, cut download).
        let mut hasher = Sha256::new();
        let mut have = 0u64;
        if let Ok(mut f) = File::open(partial) {
            let len = f.metadata()?.len();
            if len <= asset.size {
                have = hash_into(&mut f, &mut hasher)?;
            }
        }
        if have > asset.size || (have == 0 && partial.exists()) {
            fs::remove_file(partial)?;
            have = 0;
            hasher = Sha256::new();
        }
        if have < asset.size {
            let resp = self.get(&asset.url, (have > 0).then_some(have))?;
            let status = resp.status().as_u16();
            let mut out = match status {
                206 if have > 0 => {
                    if !content_range_starts_at(&resp, have) {
                        return Err(UpdateError::Network("el servidor no reanudó donde se pidió".into()));
                    }
                    OpenOptions::new().append(true).open(partial)?
                }
                416 => {
                    // Nothing more to send: what is there must already be complete.
                    return Err(UpdateError::WrongSize { expected: asset.size, got: have });
                }
                _ => {
                    // 200: the whole file again.
                    have = 0;
                    hasher = Sha256::new();
                    File::create(partial)?
                }
            };
            let mut body = resp.into_body().into_with_config().limit(asset.size - have + 1).reader();
            let mut buf = vec![0u8; CHUNK];
            progress(have, asset.size);
            loop {
                if cancel.load(Ordering::Relaxed) {
                    out.sync_all()?;
                    return Err(UpdateError::Cancelled);
                }
                let n = match body.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) => {
                        out.sync_all()?;
                        // The body limit trips when the server sends more than announced.
                        if have + 1 > asset.size {
                            return Err(UpdateError::WrongSize { expected: asset.size, got: have + 1 });
                        }
                        return Err(UpdateError::Network(e.to_string()));
                    }
                };
                if have + n as u64 > asset.size {
                    return Err(UpdateError::WrongSize { expected: asset.size, got: have + n as u64 });
                }
                out.write_all(&buf[..n])?;
                hasher.update(&buf[..n]);
                have += n as u64;
                progress(have, asset.size);
            }
            out.sync_all()?;
        }
        if have != asset.size {
            // A connection that ended early is resumed later; this is a short file from a server that said it was done.
            return Err(UpdateError::Network(format!("la descarga se cortó ({have} de {} bytes)", asset.size)));
        }
        let got = hex(&hasher.finalize());
        if got != asset.sha256 {
            folio_log::error("actualizar: la descarga no coincide con el SHA-256 firmado", &[("esperado", folio_log::text(&asset.sha256)), ("obtenido", folio_log::text(&got)), ("bytes", have.into())]);
            return Err(UpdateError::HashMismatch);
        }
        fs::rename(partial, dest)?;
        Ok(VerifiedFile { path: dest.to_path_buf(), size: asset.size, sha256: got })
    }
}

/// The host of a URL, for the log (a path may carry a token).
pub(crate) fn host_of(url: &str) -> folio_log::Value {
    let host = url.parse::<ureq::http::Uri>().ok().and_then(|u| u.host().map(str::to_string));
    folio_log::text(host.unwrap_or_else(|| "?".into()))
}

fn content_range_starts_at(resp: &ureq::http::Response<ureq::Body>, at: u64) -> bool {
    // `Content-Range: bytes <start>-<end>/<total>` (RFC 9110 §14.4).
    resp.headers()
        .get("content-range")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().strip_prefix("bytes "))
        .and_then(|s| s.split('-').next())
        .and_then(|s| s.trim().parse::<u64>().ok())
        == Some(at)
}

pub fn partial_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_owned();
    s.push(".partial");
    PathBuf::from(s)
}

/// Absolute `Location`, or a path on the same origin.
fn resolve(base: &str, loc: &str) -> Option<String> {
    if loc.starts_with("https://") || loc.starts_with("http://") {
        return Some(loc.to_string());
    }
    if loc.starts_with('/') && !loc.starts_with("//") {
        let uri: ureq::http::Uri = base.parse().ok()?;
        return Some(format!("{}://{}{}", uri.scheme_str()?, uri.authority()?.as_str(), loc));
    }
    None
}

fn hash_into(f: &mut File, h: &mut Sha256) -> std::io::Result<u64> {
    let mut buf = vec![0u8; CHUNK];
    let mut n = 0u64;
    loop {
        let k = f.read(&mut buf)?;
        if k == 0 {
            return Ok(n);
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
}

pub(crate) fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// SHA-256 and size of a file on disk.
pub fn hash_file(path: &Path) -> std::io::Result<(String, u64)> {
    let mut h = Sha256::new();
    let n = hash_into(&mut File::open(path)?, &mut h)?;
    Ok((hex(&h.finalize()), n))
}

/// Check that a file on disk is still exactly the verified one (before using it after a restart).
pub fn reverify(path: &Path, size: u64, sha256: &str) -> Result<VerifiedFile> {
    let (h, n) = hash_file(path)?;
    if n != size {
        return Err(UpdateError::WrongSize { expected: size, got: n });
    }
    if h != sha256 {
        return Err(UpdateError::HashMismatch);
    }
    Ok(VerifiedFile { path: path.to_path_buf(), size, sha256: h })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::{Behaviour, TestServer};

    fn asset_for(server: &TestServer, path: &str, body: &[u8]) -> Asset {
        Asset { url: server.url(path), size: body.len() as u64, sha256: hex(&Sha256::digest(body)) }
    }

    fn body() -> Vec<u8> {
        (0..700_000u32).map(|i| (i * 31 % 251) as u8).collect()
    }

    fn noprog() -> impl Fn(u64, u64) + Sync {
        |_, _| {}
    }

    #[test]
    fn https_only_and_allowed_hosts_only() {
        let f = Fetcher::github();
        assert!(f.check_url("https://github.com/Minealex2001/Folio-Phoenix/releases/download/nightly/x").is_ok());
        assert!(f.check_url("https://release-assets.githubusercontent.com/x").is_ok());
        assert!(f.check_url("http://github.com/x").is_err());
        assert!(f.check_url("https://evil.example/x").is_err());
        assert!(f.check_url("https://github.com.evil.example/x").is_err());
        assert!(f.check_url("https://user@github.com/x").is_err());
        assert!(f.check_url("ftp://github.com/x").is_err());
        assert!(f.check_url("http://127.0.0.1:1/x").is_err(), "loopback HTTP only in tests");
        assert_eq!(resolve("https://github.com/a/b", "/c/d").as_deref(), Some("https://github.com/c/d"));
        assert_eq!(resolve("https://github.com/a/b", "//evil.example/x"), None);
    }

    #[test]
    fn a_complete_download_is_verified() {
        let b = body();
        let s = TestServer::start(vec![("/f".into(), b.clone(), Behaviour::Normal)]);
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("f.bin");
        let v = s.fetcher().download(&asset_for(&s, "/f", &b), &dest, &noprog(), &AtomicBool::new(false)).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b);
        assert_eq!(v.size, b.len() as u64);
        assert!(!partial_path(&dest).exists());
    }

    #[test]
    fn a_cut_download_resumes_where_it_stopped() {
        let b = body();
        let s = TestServer::start(vec![("/f".into(), b.clone(), Behaviour::CutAfter(300_000))]);
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("f.bin");
        let a = asset_for(&s, "/f", &b);
        let r = s.fetcher().download(&a, &dest, &noprog(), &AtomicBool::new(false));
        assert!(matches!(r, Err(UpdateError::Network(_))), "{r:?}");
        let kept = fs::metadata(partial_path(&dest)).unwrap().len();
        assert!(kept > 0 && kept < b.len() as u64, "kept {kept}");
        // Second try: the server now honours Range from where it stopped.
        let v = s.fetcher().download(&a, &dest, &noprog(), &AtomicBool::new(false)).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b);
        assert_eq!(v.sha256, a.sha256);
        let ranges = s.ranges();
        assert_eq!(ranges.last().copied().flatten(), Some(kept), "asked for the rest only: {ranges:?}");
    }

    #[test]
    fn a_server_that_ignores_range_restarts_from_zero() {
        let b = body();
        let s = TestServer::start(vec![("/f".into(), b.clone(), Behaviour::IgnoreRange)]);
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("f.bin");
        fs::write(partial_path(&dest), &b[..1000]).unwrap();
        s.fetcher().download(&asset_for(&s, "/f", &b), &dest, &noprog(), &AtomicBool::new(false)).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b);
    }

    #[test]
    fn a_tampered_file_is_refused_and_deleted() {
        let b = body();
        let mut evil = b.clone();
        evil[123] ^= 0xff;
        let s = TestServer::start(vec![("/f".into(), evil, Behaviour::Normal)]);
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("f.bin");
        let r = s.fetcher().download(&asset_for(&s, "/f", &b), &dest, &noprog(), &AtomicBool::new(false));
        assert!(matches!(r, Err(UpdateError::HashMismatch)), "{r:?}");
        assert!(!dest.exists() && !partial_path(&dest).exists());
    }

    #[test]
    fn a_file_of_the_wrong_size_is_refused() {
        let b = body();
        let s = TestServer::start(vec![("/f".into(), b.clone(), Behaviour::Normal)]);
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("f.bin");
        // The index says smaller than what is served.
        let mut a = asset_for(&s, "/f", &b);
        a.size = 1000;
        let r = s.fetcher().download(&a, &dest, &noprog(), &AtomicBool::new(false));
        assert!(matches!(r, Err(UpdateError::WrongSize { .. })), "{r:?}");
        assert!(!dest.exists() && !partial_path(&dest).exists());
        // The index says bigger: the server ends early; the size never matches the hash.
        let mut a = asset_for(&s, "/f", &b);
        a.size += 10;
        let r = s.fetcher().download(&a, &dest, &noprog(), &AtomicBool::new(false));
        assert!(r.is_err());
        assert!(!dest.exists());
    }

    #[test]
    fn a_redirect_to_another_host_is_refused() {
        let b = body();
        let s = TestServer::start(vec![
            ("/f".into(), b"https://evil.example/f".to_vec(), Behaviour::Redirect),
            ("/ok".into(), b"/real".to_vec(), Behaviour::Redirect),
            ("/real".into(), b.clone(), Behaviour::Normal),
            ("/loop".into(), b"/loop".to_vec(), Behaviour::Redirect),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("f.bin");
        let r = s.fetcher().download(&asset_for(&s, "/f", &b), &dest, &noprog(), &AtomicBool::new(false));
        assert!(matches!(r, Err(UpdateError::ForbiddenUrl(ref u)) if u.contains("evil.example")), "{r:?}");
        assert_eq!(s.hits("/real"), 0);
        // A redirect on the same allowed host is followed.
        s.fetcher().download(&asset_for(&s, "/ok", &b), &dest, &noprog(), &AtomicBool::new(false)).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b);
        let r = s.fetcher().download(&asset_for(&s, "/loop", &b), &dir.path().join("g"), &noprog(), &AtomicBool::new(false));
        assert!(matches!(r, Err(UpdateError::TooManyRedirects)), "{r:?}");
    }

    #[test]
    fn cancel_keeps_the_partial_file_for_later() {
        let b = body();
        let s = TestServer::start(vec![("/f".into(), b.clone(), Behaviour::Normal)]);
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("f.bin");
        let cancel = AtomicBool::new(false);
        let prog = |done: u64, _| {
            if done > 0 {
                cancel.store(true, Ordering::Relaxed);
            }
        };
        let r = s.fetcher().download(&asset_for(&s, "/f", &b), &dest, &prog, &cancel);
        assert!(matches!(r, Err(UpdateError::Cancelled)), "{r:?}");
        assert!(partial_path(&dest).exists());
        assert!(!dest.exists());
    }

    #[test]
    fn reverify_spots_a_changed_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x");
        fs::write(&p, b"hello").unwrap();
        let (h, n) = hash_file(&p).unwrap();
        assert!(reverify(&p, n, &h).is_ok());
        fs::write(&p, b"hellO").unwrap();
        assert!(matches!(reverify(&p, n, &h), Err(UpdateError::HashMismatch)));
        fs::write(&p, b"hello!").unwrap();
        assert!(matches!(reverify(&p, n, &h), Err(UpdateError::WrongSize { .. })));
    }
}
