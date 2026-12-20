//! What the installer carries: the prepared folder as a zstd-compressed tar stream appended to `folio-setup.exe`,
//! followed by a fixed footer (docs/INSTALADOR.md, «Fichero que se publica»):
//!
//! ```text
//! [folio-setup.exe][payload: tar.zst][footer: 80 bytes][Authenticode certificate table, once signed]
//! footer = MAGIC (16) · offset u64 · length u64 · unpacked bytes u64 · files u64 · SHA-256 of the payload (32)
//! ```
//!
//! Signing comes after packing and puts the certificate table at the end of the file. The table's place is in the
//! PE header (data directory 4, «Certificate Table», a *file offset*), and it is 8-byte aligned, so the footer is
//! looked for just before it, allowing a few bytes of padding. Authenticode hashes everything past the last section
//! except that table, so the payload is covered by the signature:
//! <https://learn.microsoft.com/en-us/windows/win32/debug/pe-format#the-attribute-certificate-table-image-only>
//! and <https://learn.microsoft.com/en-us/windows/win32/debug/pe-format#optional-header-data-directories-image-only>.
//!
//! `uninstall.exe` is the bytes before the payload: the same program without its load.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, anyhow, bail};
use sha2::{Digest, Sha256};

pub const MAGIC: &[u8; 16] = b"FolioSetupPack01";
pub const FOOTER_LEN: u64 = 80;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Footer {
    pub offset: u64,
    pub len: u64,
    /// Sum of the sizes of the files inside (what the installation takes on disk, before cluster rounding).
    pub unpacked: u64,
    pub files: u64,
    pub sha256: [u8; 32],
}

impl Footer {
    fn to_bytes(&self) -> [u8; FOOTER_LEN as usize] {
        let mut b = [0u8; FOOTER_LEN as usize];
        b[..16].copy_from_slice(MAGIC);
        b[16..24].copy_from_slice(&self.offset.to_le_bytes());
        b[24..32].copy_from_slice(&self.len.to_le_bytes());
        b[32..40].copy_from_slice(&self.unpacked.to_le_bytes());
        b[40..48].copy_from_slice(&self.files.to_le_bytes());
        b[48..80].copy_from_slice(&self.sha256);
        b
    }

    fn from_bytes(b: &[u8]) -> Option<Footer> {
        if b.len() < FOOTER_LEN as usize || &b[..16] != MAGIC {
            return None;
        }
        let u = |r: std::ops::Range<usize>| u64::from_le_bytes(b[r].try_into().unwrap());
        Some(Footer {
            offset: u(16..24),
            len: u(24..32),
            unpacked: u(32..40),
            files: u(40..48),
            sha256: b[48..80].try_into().unwrap(),
        })
    }
}

/// Is this file of the engines (meetings and Quill)? They go last in the payload, so the installer can say when it
/// reaches them («Motor de reuniones y de Quill»).
pub fn is_engine(rel: &str) -> bool {
    let rel = rel.replace('\\', "/");
    let first = rel.split('/').next().unwrap_or("");
    let lower = first.to_ascii_lowercase();
    lower == "llama"
        || lower.starts_with("folio-meeting-worker")
        || lower.starts_with("folio-llm-worker")
        || lower.ends_with(".dll")
}

/// Where the certificate table starts, if `exe` is a signed PE file (`None` for any other file).
fn certificate_table(f: &mut File) -> io::Result<Option<u64>> {
    let mut dos = [0u8; 64];
    f.seek(SeekFrom::Start(0))?;
    if f.read_exact(&mut dos).is_err() || &dos[..2] != b"MZ" {
        return Ok(None);
    }
    let pe = u32::from_le_bytes(dos[0x3c..0x40].try_into().unwrap()) as u64;
    // Signature (4) + COFF header (20) + optional header up to the data directories (PE32+: 112, PE32: 96) + 5 × 8.
    let mut head = [0u8; 4 + 20 + 112 + 5 * 8];
    f.seek(SeekFrom::Start(pe))?;
    if f.read_exact(&mut head).is_err() || &head[..4] != b"PE\0\0" {
        return Ok(None);
    }
    let opt = 24;
    let dirs = match u16::from_le_bytes([head[opt], head[opt + 1]]) {
        0x20b => opt + 112,
        0x10b => opt + 96,
        _ => return Ok(None),
    };
    let sec = dirs + 4 * 8;
    let addr = u32::from_le_bytes(head[sec..sec + 4].try_into().unwrap()) as u64;
    let size = u32::from_le_bytes(head[sec + 4..sec + 8].try_into().unwrap()) as u64;
    Ok((addr > 0 && size > 0).then_some(addr))
}

/// The footer of `exe`, or `None` when it carries nothing (`uninstall.exe`, a plain build).
pub fn read_footer(exe: &Path) -> Result<Option<Footer>> {
    let mut f = File::open(exe).with_context(|| format!("open {}", exe.display()))?;
    let len = f.metadata()?.len();
    let end = certificate_table(&mut f)?
        .filter(|&a| a <= len)
        .unwrap_or(len);
    if end < FOOTER_LEN {
        return Ok(None);
    }
    // The footer ends at `end`, or a few padding bytes before it.
    let window = (FOOTER_LEN + 16).min(end);
    let mut buf = vec![0u8; window as usize];
    f.seek(SeekFrom::Start(end - window))?;
    f.read_exact(&mut buf)?;
    for pad in 0..=16usize {
        let Some(stop) = buf.len().checked_sub(pad) else {
            break;
        };
        let Some(start) = stop.checked_sub(FOOTER_LEN as usize) else {
            break;
        };
        if let Some(ft) = Footer::from_bytes(&buf[start..stop]) {
            if ft.offset.checked_add(ft.len).is_none_or(|e| e > end) {
                bail!("payload footer points outside the file");
            }
            return Ok(Some(ft));
        }
    }
    Ok(None)
}

/// Hashes the payload and compares it with the footer. `progress(done, total)` goes with the bytes read.
pub fn verify(exe: &Path, ft: &Footer, mut progress: impl FnMut(u64, u64)) -> Result<()> {
    let mut f = File::open(exe)?;
    f.seek(SeekFrom::Start(ft.offset))?;
    let mut r = f.take(ft.len);
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut done = 0u64;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        done += n as u64;
        progress(done, ft.len);
    }
    if done != ft.len {
        bail!("payload truncated: {done} of {} bytes", ft.len);
    }
    let got: [u8; 32] = h.finalize().into();
    if got != ft.sha256 {
        return Err(anyhow!(Damaged));
    }
    Ok(())
}

/// The payload's SHA-256 did not match: the download is broken or the file was changed.
#[derive(Debug)]
pub struct Damaged;

impl std::fmt::Display for Damaged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("payload SHA-256 mismatch: the installer is damaged")
    }
}
impl std::error::Error for Damaged {}

/// The installer program without its payload (what becomes `uninstall.exe`).
pub fn write_stub(exe: &Path, ft: Option<&Footer>, out: &Path) -> Result<()> {
    let mut f = File::open(exe)?;
    let mut o = File::create(out).with_context(|| format!("create {}", out.display()))?;
    match ft {
        Some(ft) => {
            io::copy(&mut (&mut f).take(ft.offset), &mut o)?;
        }
        None => {
            io::copy(&mut f, &mut o)?;
        }
    }
    o.sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(out, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// The files of the folder to pack, as relative paths with `/`: engines last, the rest by name.
pub fn list(src: &Path) -> Result<Vec<(String, PathBuf, u64)>> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf, u64)>) -> Result<()> {
        let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<io::Result<_>>()?;
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            let t = e.file_type()?;
            if t.is_dir() {
                walk(root, &p, out)?;
            } else if t.is_file() {
                let rel = p
                    .strip_prefix(root)?
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push((rel, p.clone(), e.metadata()?.len()));
            } else {
                bail!("{} is neither a file nor a folder", p.display());
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(src, src, &mut out)?;
    out.sort_by(|a, b| (is_engine(&a.0), &a.0).cmp(&(is_engine(&b.0), &b.0)));
    Ok(out)
}

/// `--pack`: `stub` (this program) + `src` as a payload + the footer, into `out`.
pub fn pack(stub: &Path, src: &Path, out: &Path, level: i32) -> Result<Footer> {
    let files = list(src)?;
    if !files
        .iter()
        .any(|(r, ..)| r.eq_ignore_ascii_case("folio.exe"))
    {
        bail!("{} has no folio.exe", src.display());
    }
    let existing = read_footer(stub)?;
    let tmp = out.with_extension("partial");
    let mut o = File::create(&tmp).with_context(|| format!("create {}", tmp.display()))?;
    // The stub without any payload it might already carry.
    write_stub_into(stub, existing.as_ref(), &mut o)?;
    let offset = o.stream_position()?;
    let mut hashing = HashWriter {
        inner: &mut o,
        hash: Sha256::new(),
        len: 0,
    };
    let mut enc = zstd::stream::write::Encoder::new(&mut hashing, level)?;
    enc.include_checksum(true)?;
    let workers = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(1);
    if workers > 1 {
        enc.multithread(workers)?;
    }
    let mut unpacked = 0u64;
    {
        let mut tar = tar::Builder::new(&mut enc);
        tar.mode(tar::HeaderMode::Deterministic);
        for (rel, path, size) in &files {
            let mut h = tar::Header::new_gnu();
            h.set_entry_type(tar::EntryType::Regular);
            h.set_size(*size);
            h.set_mode(0o644);
            h.set_mtime(0);
            let mut f = File::open(path)?;
            tar.append_data(&mut h, rel, &mut f)
                .with_context(|| format!("pack {rel}"))?;
            unpacked += size;
        }
        tar.finish()?;
    }
    enc.finish()?;
    let len = hashing.len;
    let sha256: [u8; 32] = hashing.hash.finalize().into();
    let ft = Footer {
        offset,
        len,
        unpacked,
        files: files.len() as u64,
        sha256,
    };
    o.write_all(&ft.to_bytes())?;
    o.sync_all()?;
    drop(o);
    std::fs::rename(&tmp, out).with_context(|| format!("rename to {}", out.display()))?;
    // A program (only matters when trying it on Linux or macOS with FOLIO_SETUP_FAKE).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(out, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(ft)
}

fn write_stub_into(exe: &Path, ft: Option<&Footer>, o: &mut File) -> Result<()> {
    let mut f = File::open(exe)?;
    match ft {
        Some(ft) => io::copy(&mut (&mut f).take(ft.offset), o)?,
        None => io::copy(&mut f, o)?,
    };
    Ok(())
}

struct HashWriter<'a> {
    inner: &'a mut File,
    hash: Sha256,
    len: u64,
}

impl Write for HashWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hash.update(&buf[..n]);
        self.len += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// What extraction reports as it goes.
pub trait Sink {
    /// A file starts (`rel` with `/`).
    fn file(&mut self, rel: &str);
    /// `n` more bytes written.
    fn bytes(&mut self, n: u64);
}

/// Stopped because the person cancelled.
#[derive(Debug)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("cancelled")
    }
}
impl std::error::Error for Cancelled {}

/// Unpacks the payload into `dest` (which must exist). Returns the relative paths written. Paths that would leave
/// `dest` (absolute, `..`) are refused.
pub fn extract(
    exe: &Path,
    ft: &Footer,
    dest: &Path,
    sink: &mut dyn Sink,
    cancel: &AtomicBool,
) -> Result<Vec<String>> {
    let mut f = File::open(exe)?;
    f.seek(SeekFrom::Start(ft.offset))?;
    let dec = zstd::stream::read::Decoder::new(BufReader::new(f.take(ft.len)))?;
    let mut ar = tar::Archive::new(dec);
    let mut written = Vec::new();
    let mut buf = vec![0u8; 1 << 20];
    for entry in ar.entries()? {
        if cancel.load(Ordering::Relaxed) {
            return Err(anyhow!(Cancelled));
        }
        let mut entry = entry?;
        let rel_path = entry.path()?.into_owned();
        let rel = safe_rel(&rel_path)?;
        let target = dest.join(&rel);
        match entry.header().entry_type() {
            tar::EntryType::Directory => {
                std::fs::create_dir_all(&target)?;
                continue;
            }
            tar::EntryType::Regular | tar::EntryType::Continuous => {}
            other => bail!("unexpected entry type {other:?} for {rel}"),
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        sink.file(&rel);
        let mut out = File::create(&target).with_context(|| format!("create {rel}"))?;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(anyhow!(Cancelled));
            }
            let n = entry.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])
                .with_context(|| format!("write {rel}"))?;
            sink.bytes(n as u64);
        }
        out.sync_all()?;
        written.push(rel);
    }
    Ok(written)
}

/// A relative path made only of normal parts, with `/`.
fn safe_rel(p: &Path) -> Result<String> {
    let mut parts = Vec::new();
    for c in p.components() {
        match c {
            Component::Normal(s) => parts.push(s.to_string_lossy().into_owned()),
            Component::CurDir => {}
            _ => bail!("unsafe path in the payload: {}", p.display()),
        }
    }
    if parts.is_empty() {
        bail!("empty path in the payload");
    }
    Ok(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Count(Vec<String>, u64);
    impl Sink for Count {
        fn file(&mut self, rel: &str) {
            self.0.push(rel.to_string());
        }
        fn bytes(&mut self, n: u64) {
            self.1 += n;
        }
    }

    fn stage(dir: &Path) {
        std::fs::create_dir_all(dir.join("llama")).unwrap();
        std::fs::write(dir.join("folio.exe"), vec![7u8; 300_000]).unwrap();
        std::fs::write(dir.join("LICENSE.txt"), b"license").unwrap();
        std::fs::write(dir.join("folio-meeting-worker.exe"), b"worker").unwrap();
        std::fs::write(dir.join("sherpa-onnx-c-api.dll"), b"dll").unwrap();
        std::fs::write(dir.join("llama").join("llama-server.exe"), b"llama").unwrap();
    }

    #[test]
    fn engines_go_last() {
        let t = tempfile::tempdir().unwrap();
        stage(t.path());
        let names: Vec<String> = list(t.path()).unwrap().into_iter().map(|x| x.0).collect();
        assert_eq!(
            names,
            [
                "LICENSE.txt",
                "folio.exe",
                "folio-meeting-worker.exe",
                "llama/llama-server.exe",
                "sherpa-onnx-c-api.dll"
            ]
        );
    }

    #[test]
    fn pack_then_read_verify_and_extract() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("stage");
        stage(&src);
        let stub = t.path().join("stub.exe");
        std::fs::write(
            &stub,
            b"MZ not really a program, just bytes before the payload",
        )
        .unwrap();
        let out = t.path().join("setup.exe");
        let ft = pack(&stub, &src, &out, 3).unwrap();
        assert_eq!(ft.files, 5);
        assert_eq!(ft.unpacked, 300_000 + 7 + 6 + 3 + 5);
        assert_eq!(read_footer(&out).unwrap(), Some(ft.clone()));
        assert_eq!(read_footer(&stub).unwrap(), None);
        verify(&out, &ft, |_, _| {}).unwrap();

        let dest = t.path().join("dest");
        std::fs::create_dir_all(&dest).unwrap();
        let mut sink = Count(Vec::new(), 0);
        let files = extract(&out, &ft, &dest, &mut sink, &AtomicBool::new(false)).unwrap();
        assert_eq!(files.len(), 5);
        assert_eq!(sink.1, ft.unpacked);
        assert_eq!(
            std::fs::read(dest.join("llama/llama-server.exe")).unwrap(),
            b"llama"
        );

        // The stub is the program as it was.
        let un = t.path().join("uninstall.exe");
        write_stub(&out, Some(&ft), &un).unwrap();
        assert_eq!(std::fs::read(&un).unwrap(), std::fs::read(&stub).unwrap());

        // Packing again from the packed installer does not nest payloads.
        let again = t.path().join("again.exe");
        let ft2 = pack(&out, &src, &again, 3).unwrap();
        assert_eq!(ft2.offset, ft.offset);
    }

    #[test]
    fn a_changed_byte_is_refused() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("stage");
        stage(&src);
        let stub = t.path().join("stub.exe");
        std::fs::write(&stub, b"stub").unwrap();
        let out = t.path().join("setup.exe");
        let ft = pack(&stub, &src, &out, 3).unwrap();
        let mut bytes = std::fs::read(&out).unwrap();
        bytes[(ft.offset + ft.len / 2) as usize] ^= 0x40;
        std::fs::write(&out, &bytes).unwrap();
        let e = verify(&out, &ft, |_, _| {}).unwrap_err();
        assert!(e.downcast_ref::<Damaged>().is_some(), "{e}");
    }

    #[test]
    fn found_before_a_certificate_table() {
        // A minimal PE32+ header whose Certificate Table (data directory 4) starts after the footer and 8 bytes of
        // padding, as signtool leaves it.
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("stage");
        stage(&src);
        let mut pe = vec![0u8; 0x200];
        pe[0..2].copy_from_slice(b"MZ");
        pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x80 + 24..0x80 + 26].copy_from_slice(&0x20bu16.to_le_bytes());
        let stub = t.path().join("stub.exe");
        std::fs::write(&stub, &pe).unwrap();
        let out = t.path().join("setup.exe");
        let ft = pack(&stub, &src, &out, 3).unwrap();
        let mut bytes = std::fs::read(&out).unwrap();
        let cert_at = bytes.len() as u32 + 8;
        bytes.extend_from_slice(&[0u8; 8]);
        bytes.extend_from_slice(&[0xAB; 600]);
        let sec = 0x80 + 24 + 112 + 4 * 8;
        bytes[sec..sec + 4].copy_from_slice(&cert_at.to_le_bytes());
        bytes[sec + 4..sec + 8].copy_from_slice(&600u32.to_le_bytes());
        std::fs::write(&out, &bytes).unwrap();
        assert_eq!(read_footer(&out).unwrap(), Some(ft.clone()));
        verify(&out, &ft, |_, _| {}).unwrap();
    }

    #[test]
    fn unsafe_paths_are_refused() {
        assert!(safe_rel(Path::new("../evil.exe")).is_err());
        assert!(safe_rel(Path::new("/etc/passwd")).is_err());
        assert_eq!(safe_rel(Path::new("./llama/x.dll")).unwrap(), "llama/x.dll");
    }

    #[test]
    fn cancelling_stops_extraction() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("stage");
        stage(&src);
        let stub = t.path().join("stub.exe");
        std::fs::write(&stub, b"stub").unwrap();
        let out = t.path().join("setup.exe");
        let ft = pack(&stub, &src, &out, 3).unwrap();
        let dest = t.path().join("dest");
        std::fs::create_dir_all(&dest).unwrap();
        let e = extract(
            &out,
            &ft,
            &dest,
            &mut Count(Vec::new(), 0),
            &AtomicBool::new(true),
        )
        .unwrap_err();
        assert!(e.downcast_ref::<Cancelled>().is_some());
    }
}
