//! Content-addressed attachments.
//!
//! # On-disk layout
//!
//! The bytes live next to the database file, not inside it:
//!
//! ```text
//! <notebook>.folio                      SQLite database
//! <notebook>.folio.attachments/         = Store::attachments_dir()
//!     ab/cd/<64 hex sha256>             blob; the first two bytes of the hash shard the tree
//!     .tmp/<uuid>                       staging files (written, fsynced, then renamed)
//! ```
//!
//! A blob's name is the lowercase hex SHA-256 of its content, so identical
//! content is stored once whatever it is called. The `attachments` table records
//! size, MIME type, extension, the original file name and times; `attachment_refs`
//! records which page/block uses which attachment; `attachment_v1_names` keeps
//! the `attachments/<name>` paths an imported v1 vault used.
//!
//! Adding never reads a whole file into memory: the content is streamed through
//! the hasher into a temp file in 256 KiB steps, fsynced and renamed into place
//! (an existing blob is kept, the temp file dropped). The database row is
//! written afterwards in one transaction. A crash in between leaves a stray
//! file (never a row without a file), which [`Store::gc_attachments`] sweeps.
//!
//! # How a block refers to an attachment
//!
//! Like v1 (`attachments/<name>` in the block's `text`). The canonical name of
//! an attachment is [`AttachmentInfo::v1_relative_path`], `attachments/<hash><ext>`,
//! so a v2 notebook exports to a v1 vault the old app can read. Keeping the
//! references table in step with block edits is the caller's job
//! ([`Store::add_attachment_ref`], [`Store::remove_attachment_ref`]).
//!
//! # v1 vaults
//!
//! v1 keeps attachments in `<vault>/attachments/<uuid>.<ext>`, a sibling of
//! `repo/` (the directory `import_v1` is given), and a block refers to one by
//! putting that relative path in its `text`. [`Store::import_v1`] imports
//! `<repo>/../attachments` (when the directory is called `repo`) and
//! `<repo>/attachments`, remembers each v1 name, and adds a reference for every
//! block whose text is such a path; files nobody refers to get a vault-level
//! pin (page id `''`) so GC never deletes them behind the user's back.
//! [`Store::export_v1`] writes them back under their v1 names.

use crate::roles::Action;
use crate::fs::{self, File};
use std::io::{Read, Seek, Write};

/// A reader that can also seek, and be sent to another thread (an audio player's).
pub trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use sha2::{Digest, Sha256};

use crate::store::{Store, log_op, now_ms};

const BUF_LEN: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentInfo {
    /// Lowercase hex SHA-256 of the content (64 chars).
    pub hash: String,
    pub size: u64,
    pub mime: String,
    /// `".png"`-style extension (lowercase, sanitised) or empty.
    pub ext: String,
    /// File name given at the first add.
    pub original_name: Option<String>,
    pub created_at_ms: i64,
    /// Last time the same content was added again (GC grace period counts from here).
    pub touched_at_ms: i64,
}

impl AttachmentInfo {
    /// The canonical v1-style path a block can hold in its text.
    pub fn v1_relative_path(&self) -> String {
        format!("attachments/{}{}", self.hash, self.ext)
    }
}

/// Hash of a canonical `attachments/<64 hex>[.ext]` path, if `text` is one.
pub fn attachment_hash_from_path(text: &str) -> Option<String> {
    let name = text.strip_prefix("attachments/")?;
    let stem = name.split('.').next()?;
    (stem.len() == 64 && stem.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))).then(|| stem.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentRef {
    pub hash: String,
    /// `""` = vault-level pin.
    pub page_id: String,
    /// `""` = the page as a whole.
    pub block_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GcReport {
    /// Blobs (rows + files) deleted because nothing referenced them.
    pub removed: usize,
    pub freed_bytes: u64,
    /// Unreferenced attachments still inside the grace period.
    pub kept_in_grace: usize,
    /// Files with no row (and staging leftovers) older than the grace period, deleted.
    pub stray_files_removed: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VerifyReport {
    pub checked: usize,
    pub bytes_hashed: u64,
    /// Hashes whose file is missing.
    pub missing: Vec<String>,
    /// Hashes whose file content no longer matches the hash or size.
    pub corrupt: Vec<String>,
    /// Files under the attachments directory that no row knows.
    pub stray_files: Vec<PathBuf>,
}

impl VerifyReport {
    pub fn is_ok(&self) -> bool {
        self.missing.is_empty() && self.corrupt.is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct V1AttachmentReport {
    /// v1 files found.
    pub files: usize,
    /// Blobs that were not in the store yet (the rest were duplicates).
    pub new_blobs: usize,
    pub bytes: u64,
    /// Block references added (blocks whose text is a v1 attachment path).
    pub refs_added: usize,
    /// Files no block referenced (pinned at vault level).
    pub unreferenced_files: usize,
    /// Blocks whose text points to `attachments/<name>` that does not exist on disk.
    pub missing_files: usize,
    /// Files that could not be read.
    pub failed: usize,
}

// ---------------------------------------------------------------- helpers

pub(crate) fn hex(bytes: &[u8]) -> String {
    const D: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(D[(b >> 4) as usize] as char);
        s.push(D[(b & 15) as usize] as char);
    }
    s
}

/// `<db>.attachments` (the file name with `.attachments` appended).
pub fn attachments_dir_for(db: &Path) -> PathBuf {
    let mut p = db.as_os_str().to_owned();
    p.push(".attachments");
    PathBuf::from(p)
}

pub(crate) fn blob_path(dir: &Path, hash: &str) -> PathBuf {
    dir.join(&hash[0..2]).join(&hash[2..4]).join(hash)
}

fn clean_ext(name: &str) -> String {
    let Some(e) = Path::new(name).extension().and_then(|e| e.to_str()) else { return String::new() };
    let e = e.to_ascii_lowercase();
    if e.is_empty() || e.len() > 11 || !e.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return String::new();
    }
    format!(".{e}")
}

fn mime_for_ext(ext: &str) -> &'static str {
    match ext {
        ".png" => "image/png",
        ".jpg" | ".jpeg" => "image/jpeg",
        ".gif" => "image/gif",
        ".webp" => "image/webp",
        ".bmp" => "image/bmp",
        ".svg" => "image/svg+xml",
        ".avif" => "image/avif",
        ".pdf" => "application/pdf",
        ".mp4" => "video/mp4",
        ".webm" => "video/webm",
        ".mov" => "video/quicktime",
        ".mkv" => "video/x-matroska",
        ".mp3" => "audio/mpeg",
        ".wav" => "audio/wav",
        ".ogg" | ".oga" => "audio/ogg",
        ".m4a" => "audio/mp4",
        ".flac" => "audio/flac",
        ".txt" => "text/plain",
        ".md" => "text/markdown",
        ".csv" => "text/csv",
        ".json" => "application/json",
        ".zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

fn row_to_info(r: &rusqlite::Row) -> rusqlite::Result<AttachmentInfo> {
    Ok(AttachmentInfo {
        hash: r.get(0)?,
        size: r.get::<_, i64>(1)?.max(0) as u64,
        mime: r.get(2)?,
        ext: r.get(3)?,
        original_name: r.get(4)?,
        created_at_ms: r.get(5)?,
        touched_at_ms: r.get(6)?,
    })
}

const INFO_COLS: &str = "hash, size, mime, ext, original_name, created_at, touched_at";

/// A file written, fsynced and hashed, not yet in its final place.
struct Staged {
    tmp: PathBuf,
    hash: String,
    /// Size of the content (what the `attachments` row records).
    size: u64,
    /// Size of the staged file on disk (differs from `size` when encrypted).
    disk_size: u64,
}

/// Feeds a reader through a SHA-256 hasher and a byte counter.
struct HashingReader<R> {
    inner: R,
    hasher: Sha256,
    n: u64,
}

impl<R: Read> Read for HashingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let k = self.inner.read(buf)?;
        self.hasher.update(&buf[..k]);
        self.n += k as u64;
        Ok(k)
    }
}

/// What a part is encrypted under: its own name, as an attachment is under its hash.
fn part_key(hash: &str, n: u64) -> [u8; 32] {
    Sha256::digest(format!("part {hash} {n}")).into()
}

type OpenPart<'a> = &'a dyn Fn(usize) -> std::io::Result<Box<dyn Read>>;

/// The parts of an attachment one after another.
struct Parts<'a> {
    open: OpenPart<'a>,
    next: usize,
    count: usize,
    cur: Option<Box<dyn Read>>,
}

impl Read for Parts<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if self.cur.is_none() {
                if self.next == self.count {
                    return Ok(0);
                }
                self.cur = Some((self.open)(self.next)?);
                self.next += 1;
            }
            match self.cur.as_mut().expect("a part is open").read(buf)? {
                0 if !buf.is_empty() => self.cur = None,
                n => return Ok(n),
            }
        }
    }
}

type OpenSrc<'a> = &'a mut dyn FnMut() -> std::io::Result<Box<dyn Read + 'a>>;

/// Encrypted staging: the file key depends on the content hash, so the source is
/// read twice (hash pass, then encrypt pass; the second pass re-checks the hash).
fn stage_encrypted(dir: &Path, dek: &crate::crypto::Dek, open: OpenSrc) -> Result<Staged> {
    let mut hr = HashingReader { inner: open()?, hasher: Sha256::new(), n: 0 };
    std::io::copy(&mut hr, &mut std::io::sink())?;
    let hash_bytes: [u8; 32] = hr.hasher.finalize().into();
    let size = hr.n;
    let tmp_dir = dir.join(".tmp");
    fs::create_dir_all(&tmp_dir).with_context(|| format!("creating {}", tmp_dir.display()))?;
    let tmp = tmp_dir.join(uuid::Uuid::new_v4().simple().to_string());
    let res = (|| -> Result<u64> {
        let mut out = std::io::BufWriter::new(File::create(&tmp)?);
        let mut hr = HashingReader { inner: open()?, hasher: Sha256::new(), n: 0 };
        crate::crypto::encrypt_stream(dek, &hash_bytes, &mut hr, &mut out)?;
        let h2: [u8; 32] = hr.hasher.finalize().into();
        if h2 != hash_bytes || hr.n != size {
            bail!("the file changed while it was being added");
        }
        out.flush()?;
        out.get_ref().sync_all()?;
        Ok(fs::metadata(&tmp)?.len())
    })();
    match res {
        Ok(disk_size) => Ok(Staged { tmp, hash: hex(&hash_bytes), size, disk_size }),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn stage(dir: &Path, mut src: impl Read) -> Result<Staged> {
    let tmp_dir = dir.join(".tmp");
    fs::create_dir_all(&tmp_dir).with_context(|| format!("creating {}", tmp_dir.display()))?;
    let tmp = tmp_dir.join(uuid::Uuid::new_v4().simple().to_string());
    let res = (|| -> Result<(String, u64)> {
        let mut out = File::create(&tmp)?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; BUF_LEN];
        let mut size = 0u64;
        loop {
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n])?;
            size += n as u64;
        }
        out.sync_all()?;
        Ok((hex(&hasher.finalize()), size))
    })();
    match res {
        Ok((hash, size)) => Ok(Staged { tmp, hash, size, disk_size: size }),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Move a staged file to its blob path unless the blob is already there.
/// Returns true if the blob was new. An existing blob counts as intact when its
/// size matches (cheap: no second read of the content); a missing or truncated
/// one is replaced, which heals it. Same-size bit rot is `verify_attachments`' job.
fn commit_staged(dir: &Path, st: &Staged) -> Result<bool> {
    let dest = blob_path(dir, &st.hash);
    let intact = fs::metadata(&dest).map(|m| m.len() == st.disk_size).unwrap_or(false);
    if intact {
        let _ = fs::remove_file(&st.tmp);
        return Ok(false);
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    // a truncated blob of the right name (damaged earlier) is replaced
    let _ = fs::remove_file(&dest);
    if let Err(e) = fs::rename(&st.tmp, &dest) {
        let _ = fs::remove_file(&st.tmp);
        if !fs::exists(&dest) {
            return Err(e).with_context(|| format!("moving attachment into {}", dest.display()));
        }
    }
    Ok(true)
}

/// Insert or touch the row; returns (info, row was new).
#[allow(clippy::too_many_arguments)]
fn register(
    conn: &Connection,
    actor: &crate::store::OpActor,
    hash: &str,
    size: u64,
    name: Option<&str>,
    mime: Option<&str>,
    now: i64,
) -> Result<(AttachmentInfo, bool)> {
    let known = conn
        .prepare_cached("SELECT 1 FROM attachments WHERE hash = ?1")?
        .exists([hash])?;
    if known {
        conn.prepare_cached("UPDATE attachments SET touched_at = ?2 WHERE hash = ?1")?.execute(params![hash, now])?;
    } else {
        let ext = name.map(clean_ext).unwrap_or_default();
        let mime = mime.map(str::to_string).unwrap_or_else(|| mime_for_ext(&ext).to_string());
        conn.prepare_cached(
            "INSERT INTO attachments(hash, size, mime, ext, original_name, created_at, touched_at)
             VALUES (?1,?2,?3,?4,?5,?6,?6)",
        )?
        .execute(params![hash, size as i64, mime, ext, name, now])?;
        log_op(
            conn,
            actor,
            None,
            None,
            "attachment.add",
            Some(&serde_json::json!({"hash": hash, "size": size, "name": name}).to_string()),
        )?;
    }
    let info = conn
        .prepare_cached(&format!("SELECT {INFO_COLS} FROM attachments WHERE hash = ?1"))?
        .query_row([hash], row_to_info)?;
    Ok((info, !known))
}

/// One line per attachment stored or refused: size, MIME type, hash, never the name.
fn log_attachment(origin: &'static str, bytes: u64, r: &Result<AttachmentInfo>) {
    match r {
        Ok(i) => folio_log::info("store: attachment saved", &[("source", origin.into()), ("bytes", bytes.into()), ("mime", folio_log::text(&i.mime)), ("hash", folio_log::text(&i.hash))]),
        Err(e) => folio_log::warn("store: could not save attachment", &[("source", origin.into()), ("bytes", bytes.into()), ("error", folio_log::err(e))]),
    }
}

pub(crate) fn valid_hash(h: &str) -> bool {
    h.len() == 64 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn hash_file(path: &Path) -> Result<(String, u64)> {
    hash_reader(File::open(path)?)
}

pub(crate) fn hash_reader(mut f: impl Read) -> Result<(String, u64)> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; BUF_LEN];
    let mut size = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    Ok((hex(&hasher.finalize()), size))
}

pub(crate) fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            walk_files(&p, out);
        } else {
            out.push(p);
        }
    }
}

fn mtime_ms(p: &Path) -> Option<i64> {
    let m = fs::metadata(p).ok()?.modified().ok()?;
    let d = m.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(d.as_millis() as i64)
}

/// v1 attachment directories for the `repo/` directory given to `import_v1`.
fn v1_source_dirs(repo: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if repo.file_name().is_some_and(|n| n == "repo") {
        if let Some(parent) = repo.parent() {
            let d = parent.join("attachments");
            if fs::is_dir(&d) {
                v.push(d);
            }
        }
    }
    let d = repo.join("attachments");
    if fs::is_dir(&d) {
        v.push(d);
    }
    v
}

/// Where `export_v1` puts attachments: `<vault>/attachments` if `dest_repo` is
/// called `repo` (the v1 layout), else `<dest_repo>/attachments`.
fn v1_dest_dir(dest_repo: &Path) -> PathBuf {
    match (dest_repo.file_name(), dest_repo.parent()) {
        (Some(n), Some(parent)) if n == "repo" && !parent.as_os_str().is_empty() => parent.join("attachments"),
        _ => dest_repo.join("attachments"),
    }
}

fn plain_file_name(n: &str) -> bool {
    !n.is_empty() && n != "." && n != ".." && !n.contains(['/', '\\', '\0', ':'])
}

// -------------------------------------------------------------------- API

impl Store {
    /// Directory holding the attachment blobs (see the module docs).
    pub fn attachments_dir(&self) -> PathBuf {
        attachments_dir_for(&self.path)
    }

    /// Store `bytes`; identical content is stored once. `original_name` gives
    /// the extension (and is kept for display); `mime` overrides the guess from
    /// the extension. Does not add a reference.
    pub fn add_attachment_bytes(
        &mut self,
        bytes: &[u8],
        original_name: Option<&str>,
        mime: Option<&str>,
    ) -> Result<AttachmentInfo> {
        self.require(Action::Edit)?;
        self.add_attachment_bytes_unchecked(bytes, original_name, mime)
    }

    /// [`Store::add_attachment_bytes`] without the permission check, for callers that checked their own
    /// action (a Quill chat picture).
    pub(crate) fn add_attachment_bytes_unchecked(&mut self, bytes: &[u8], original_name: Option<&str>, mime: Option<&str>) -> Result<AttachmentInfo> {
        let dir = self.attachments_dir();
        let r = (|| {
            let st = self.stage_src(&dir, &mut || Ok(Box::new(bytes)))?;
            self.finish_add(&dir, st, original_name, mime)
        })();
        log_attachment("bytes", bytes.len() as u64, &r);
        r
    }

    /// Stage a source: plain notebooks stream it once; encrypted ones read it
    /// twice (see [`stage_encrypted`]) and never write plaintext to disk.
    fn stage_src(&self, dir: &Path, open: OpenSrc) -> Result<Staged> {
        match &self.dek {
            None => stage(dir, open()?),
            Some(dek) => stage_encrypted(dir, dek, open),
        }
    }

    /// Store the file at `path`, streaming (the file is never read whole into
    /// memory). The original name is the file's name.
    pub fn add_attachment_file(&mut self, path: &Path) -> Result<AttachmentInfo> {
        self.require(Action::Edit)?;
        let dir = self.attachments_dir();
        let r = (|| {
            File::open(path).with_context(|| format!("opening {}", path.display()))?;
            let st = self.stage_src(&dir, &mut || Ok(Box::new(File::open(path)?)))?;
            let name = path.file_name().and_then(|n| n.to_str()).map(str::to_string);
            self.finish_add(&dir, st, name.as_deref(), None)
        })();
        log_attachment("fichero", fs::metadata(path).map(|m| m.len()).unwrap_or(0), &r);
        r
    }

    /// Where a part of an attachment that is arriving waits (`crdt/sync.rs`). The cleanup of staging leftovers
    /// takes those of one that never became whole.
    pub(crate) fn part_path(&self, hash: &str, n: u64) -> Result<PathBuf> {
        if !valid_hash(hash) {
            bail!("bad hash");
        }
        Ok(self.attachments_dir().join(".tmp").join(format!("{hash}.{n}.part")))
    }

    pub(crate) fn put_part(&mut self, hash: &str, n: u64, bytes: &[u8]) -> Result<()> {
        let path = self.part_path(hash, n)?;
        fs::create_dir_all(path.parent().expect("a part has a folder"))?;
        let tmp = path.with_extension("tmp");
        let r = (|| -> Result<()> {
            let mut out = std::io::BufWriter::new(File::create(&tmp)?);
            match &self.dek {
                None => out.write_all(bytes)?,
                Some(dek) => drop(crate::crypto::encrypt_stream(dek, &part_key(hash, n), bytes, &mut out)?),
            }
            out.flush()?;
            out.get_ref().sync_all()?;
            Ok(fs::rename(&tmp, &path)?)
        })();
        if r.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        r
    }

    pub(crate) fn join_parts(&mut self, hash: &str, count: u64, name: Option<&str>, mime: Option<&str>) -> Result<bool> {
        let dir = self.attachments_dir();
        let paths = (0..count).map(|n| self.part_path(hash, n)).collect::<Result<Vec<_>>>()?;
        let clean = || paths.iter().for_each(|p| drop(fs::remove_file(p)));
        let open = |n: usize| -> std::io::Result<Box<dyn Read>> {
            let f = File::open(&paths[n])?;
            Ok(match &self.dek {
                None => Box::new(f),
                Some(dek) => Box::new(crate::crypto::DecryptReader::new(f, dek, &part_key(hash, n as u64))?),
            })
        };
        let st = match self.stage_src(&dir, &mut || Ok(Box::new(Parts { open: &open, next: 0, count: paths.len(), cur: None }))) {
            Ok(st) => st,
            // A part that does not read (the notebook got its password meanwhile): all of them again.
            Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|e| matches!(e.kind(), std::io::ErrorKind::InvalidData | std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::NotFound)) => {
                clean();
                return Err(e);
            }
            Err(e) => return Err(e),
        };
        if st.hash != hash {
            let _ = fs::remove_file(&st.tmp);
            clean();
            return Ok(false);
        }
        let r = self.finish_add(&dir, st, name, mime);
        log_attachment("parts", r.as_ref().map(|i| i.size).unwrap_or(0), &r);
        r?;
        clean();
        Ok(true)
    }

    fn finish_add(&mut self, dir: &Path, st: Staged, name: Option<&str>, mime: Option<&str>) -> Result<AttachmentInfo> {
        commit_staged(dir, &st)?;
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (info, _) = register(&tx, &actor, &st.hash, st.size, name, mime, now_ms())?;
        tx.commit()?;
        Ok(info)
    }

    pub fn attachment_info(&self, hash: &str) -> Result<Option<AttachmentInfo>> {
        Ok(self
            .conn
            .prepare_cached(&format!("SELECT {INFO_COLS} FROM attachments WHERE hash = ?1"))?
            .query_row([hash], row_to_info)
            .optional()?)
    }

    /// All attachments, oldest first.
    pub fn list_attachments(&self) -> Result<Vec<AttachmentInfo>> {
        let mut st = self
            .conn
            .prepare_cached(&format!("SELECT {INFO_COLS} FROM attachments ORDER BY created_at, hash"))?;
        let v = st.query_map([], row_to_info)?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Path of the blob, if the attachment is known and its file exists.
    /// Encrypted notebooks have no usable path (the file is ciphertext): this
    /// fails there; use [`Store::open_attachment_reader`].
    pub fn attachment_path(&self, hash: &str) -> Result<Option<PathBuf>> {
        if self.dek.is_some() {
            bail!("the notebook is encrypted: attachment files are ciphertext, use open_attachment_reader");
        }
        if !valid_hash(hash) || self.attachment_info(hash)?.is_none() {
            return Ok(None);
        }
        let p = blob_path(&self.attachments_dir(), hash);
        Ok(fs::is_file(&p).then_some(p))
    }

    /// Open the blob for reading.
    pub fn open_attachment(&self, hash: &str) -> Result<File> {
        let p = self.attachment_path(hash)?.ok_or_else(|| anyhow!("attachment {hash} not found"))?;
        Ok(File::open(p)?)
    }

    /// Open the blob's content for streaming reads. Works for plain and
    /// encrypted notebooks (the latter decrypt on the fly).
    pub fn open_attachment_reader(&self, hash: &str) -> Result<Box<dyn Read>> {
        let Some(dek) = &self.dek else { return Ok(Box::new(self.open_attachment(hash)?)) };
        if !valid_hash(hash) || self.attachment_info(hash)?.is_none() {
            bail!("attachment {hash} not found");
        }
        let f = File::open(blob_path(&self.attachments_dir(), hash))?;
        let hb = crate::crypto::hash_bytes(hash).ok_or_else(|| anyhow!("bad hash"))?;
        Ok(Box::new(crate::crypto::DecryptReader::new(f, dek, &hb)?))
    }

    /// Open the blob's content for reads at any position (an audio player): a plain file, or the
    /// encrypted one decrypted a chunk at a time.
    pub fn open_attachment_seekable(&self, hash: &str) -> Result<Box<dyn ReadSeek>> {
        let Some(dek) = &self.dek else { return Ok(Box::new(self.open_attachment(hash)?)) };
        if !valid_hash(hash) || self.attachment_info(hash)?.is_none() {
            bail!("attachment {hash} not found");
        }
        let f = File::open(blob_path(&self.attachments_dir(), hash))?;
        let hb = crate::crypto::hash_bytes(hash).ok_or_else(|| anyhow!("bad hash"))?;
        Ok(Box::new(crate::crypto::SeekDecryptReader::new(std::io::BufReader::new(f), dek, &hb)?))
    }

    /// The whole blob in memory (use [`Store::open_attachment`] for big files).
    pub fn read_attachment(&self, hash: &str) -> Result<Vec<u8>> {
        let mut v = Vec::new();
        self.open_attachment_reader(hash)?.read_to_end(&mut v)?;
        Ok(v)
    }

    /// Record that `block_id` on `page_id` uses the attachment (no-op if it
    /// already does). Errors if the attachment is unknown.
    pub fn add_attachment_ref(&mut self, hash: &str, page_id: &str, block_id: &str) -> Result<()> {
        self.require(Action::Edit)?;
        self.add_attachment_ref_unchecked(hash, page_id, block_id)
    }

    /// [`Store::add_attachment_ref`] without the permission check (see `add_attachment_bytes_unchecked`).
    pub(crate) fn add_attachment_ref_unchecked(&mut self, hash: &str, page_id: &str, block_id: &str) -> Result<()> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !tx.prepare_cached("SELECT 1 FROM attachments WHERE hash = ?1")?.exists([hash])? {
            bail!("attachment {hash} is not in the store");
        }
        tx.prepare_cached(
            "INSERT OR IGNORE INTO attachment_refs(hash, page_id, block_id, created_at) VALUES (?1,?2,?3,?4)",
        )?
        .execute(params![hash, page_id, block_id, now_ms()])?;
        tx.commit()?;
        Ok(())
    }

    /// Remove one reference. Returns false if it did not exist. The blob stays
    /// until [`Store::gc_attachments`] finds it unreferenced and old enough.
    pub fn remove_attachment_ref(&mut self, hash: &str, page_id: &str, block_id: &str) -> Result<bool> {
        self.require(Action::Edit)?;
        let n = self.conn.execute(
            "DELETE FROM attachment_refs WHERE hash = ?1 AND page_id = ?2 AND block_id = ?3",
            params![hash, page_id, block_id],
        )?;
        Ok(n > 0)
    }

    /// Remove every reference a block holds (e.g. when the block is deleted).
    pub fn remove_block_attachment_refs(&mut self, page_id: &str, block_id: &str) -> Result<usize> {
        self.require(Action::Edit)?;
        Ok(self.conn.execute(
            "DELETE FROM attachment_refs WHERE page_id = ?1 AND block_id = ?2",
            params![page_id, block_id],
        )?)
    }

    /// Everything that uses an attachment.
    pub fn attachment_refs(&self, hash: &str) -> Result<Vec<AttachmentRef>> {
        let mut st = self.conn.prepare_cached(
            "SELECT hash, page_id, block_id FROM attachment_refs WHERE hash = ?1 ORDER BY page_id, block_id",
        )?;
        let v = st
            .query_map([hash], |r| Ok(AttachmentRef { hash: r.get(0)?, page_id: r.get(1)?, block_id: r.get(2)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// The attachments used by a page (any of its blocks, or the page itself).
    pub fn page_attachment_refs(&self, page_id: &str) -> Result<Vec<AttachmentRef>> {
        let mut st = self.conn.prepare_cached(
            "SELECT hash, page_id, block_id FROM attachment_refs WHERE page_id = ?1 ORDER BY block_id, hash",
        )?;
        let v = st
            .query_map([page_id], |r| Ok(AttachmentRef { hash: r.get(0)?, page_id: r.get(1)?, block_id: r.get(2)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// [`Store::gc_attachments_at`] with the current time.
    pub fn gc_attachments(&mut self, grace: Duration) -> Result<GcReport> {
        self.require(Action::DeleteForever)?;
        self.gc_attachments_at(now_ms(), grace)
    }

    /// Delete attachments nothing references whose last add is older than
    /// `grace` (rows in one transaction, then the files), and stray files / staging
    /// leftovers older than `grace`. `now_ms` is the caller's clock.
    pub fn gc_attachments_at(&mut self, now_ms: i64, grace: Duration) -> Result<GcReport> {
        self.require(Action::DeleteForever)?;
        let cutoff = now_ms.saturating_sub(grace.as_millis().min(i64::MAX as u128) as i64);
        // What came from another device has no reference row either: a block that shows it is enough. Looked at
        // only when something would go.
        let any: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM attachments a WHERE touched_at <= ?1 AND NOT EXISTS (SELECT 1 FROM attachment_refs r WHERE r.hash = a.hash))",
            [cutoff],
            |r| r.get(0),
        )?;
        let shown = if any { self.attachments_mentioned(true)? } else { Vec::new() };
        let actor = self.actor.clone();
        let dir = self.attachments_dir();
        let mut rep = GcReport::default();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).inspect_err(|e| {
            folio_log::warn("store: attachment cleanup could not start", &[("error", folio_log::err(e))]);
        })?;
        // The pictures of conversations that came from another device have no reference row.
        let pictures = crate::crdt::own::pictures(&tx)?;
        let doomed: Vec<(String, i64)> = {
            let mut st = tx.prepare(
                "SELECT a.hash, a.size, a.touched_at FROM attachments a
                 WHERE NOT EXISTS (SELECT 1 FROM attachment_refs r WHERE r.hash = a.hash)",
            )?;
            let mut v = Vec::new();
            let mut q = st.query([])?;
            while let Some(r) = q.next()? {
                let hash: String = r.get(0)?;
                if pictures.binary_search(&hash).is_ok() || shown.binary_search(&hash).is_ok() {
                    continue;
                }
                if r.get::<_, i64>(2)? <= cutoff {
                    v.push((r.get::<_, String>(0)?, r.get::<_, i64>(1)?));
                } else {
                    rep.kept_in_grace += 1;
                }
            }
            v
        };
        for (hash, size) in &doomed {
            tx.prepare_cached("DELETE FROM attachment_v1_names WHERE hash = ?1")?.execute([hash])?;
            tx.prepare_cached("DELETE FROM attachments WHERE hash = ?1")?.execute([hash])?;
            rep.freed_bytes += (*size).max(0) as u64;
        }
        rep.removed = doomed.len();
        if !doomed.is_empty() {
            log_op(&tx, &actor, None, None, "attachment.gc", Some(&serde_json::json!({"removed": doomed.len()}).to_string()))?;
        }
        tx.commit()?;
        for (hash, _) in &doomed {
            let p = blob_path(&dir, hash);
            let _ = fs::remove_file(&p);
            for up in [p.parent(), p.parent().and_then(Path::parent)].into_iter().flatten() {
                let _ = fs::remove_dir(up); // only succeeds when empty
            }
        }
        // stray files: no row (crash between the rename and the commit) or staging leftovers
        let mut files = Vec::new();
        walk_files(&dir, &mut files);
        for f in files {
            let in_tmp = f.parent().is_some_and(|p| p.file_name().is_some_and(|n| n == ".tmp"));
            let name = f.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let stray = in_tmp || (valid_hash(name) && self.attachment_info(name)?.is_none());
            if stray && mtime_ms(&f).is_some_and(|t| t <= cutoff) && fs::remove_file(&f).is_ok() {
                rep.stray_files_removed += 1;
            }
        }
        if rep.removed + rep.stray_files_removed > 0 {
            folio_log::info("store: attachment cleanup", &[("deleted", rep.removed.into()), ("freed_bytes", rep.freed_bytes.into()), ("stray_files", rep.stray_files_removed.into()), ("in_grace", rep.kept_in_grace.into())]);
        }
        Ok(rep)
    }

    /// Re-hash every blob and compare with its row; also lists stray files.
    pub fn verify_attachments(&self) -> Result<VerifyReport> {
        let dir = self.attachments_dir();
        let mut rep = VerifyReport::default();
        for a in self.list_attachments()? {
            rep.checked += 1;
            let p = blob_path(&dir, &a.hash);
            if !fs::is_file(&p) {
                rep.missing.push(a.hash);
                continue;
            }
            let hashed = match &self.dek {
                None => hash_file(&p),
                Some(dek) => crate::crypto::hash_bytes(&a.hash)
                    .ok_or_else(|| anyhow!("bad hash"))
                    .and_then(|hb| Ok(File::open(&p)?).and_then(|f| Ok(crate::crypto::DecryptReader::new(f, dek, &hb)?)))
                    .and_then(|r| hash_reader(r)),
            };
            match hashed {
                Ok((h, size)) => {
                    rep.bytes_hashed += size;
                    if h != a.hash || size != a.size {
                        rep.corrupt.push(a.hash);
                    }
                }
                Err(_) => rep.corrupt.push(a.hash),
            }
        }
        let mut files = Vec::new();
        walk_files(&dir, &mut files);
        for f in files {
            let in_tmp = f.parent().is_some_and(|p| p.file_name().is_some_and(|n| n == ".tmp"));
            let name = f.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if in_tmp || !valid_hash(name) || self.attachment_info(name)?.is_none() {
                rep.stray_files.push(f);
            }
        }
        if rep.missing.is_empty() && rep.corrupt.is_empty() {
            folio_log::debug("store: attachments verified", &[("checked", rep.checked.into()), ("bytes", rep.bytes_hashed.into()), ("stray_files", rep.stray_files.len().into())]);
        } else {
            folio_log::error("store: damaged or missing attachments", &[("checked", rep.checked.into()), ("missing", rep.missing.len().into()), ("corrupt", rep.corrupt.len().into()), ("stray_files", rep.stray_files.len().into())]);
        }
        Ok(rep)
    }

    // ------------------------------------------------------------- v1 vaults

    /// Import the attachments of a v1 vault (see the module docs): every file
    /// is stored by content, its v1 name remembered, and a reference added for
    /// each block whose text is `attachments/<name>`. Safe to run again.
    /// `import_v1` calls this after its own commit; failures there do not
    /// undo the page import (the summary is kept in kv `v1_attachment_import`).
    pub fn import_v1_attachments(&mut self, repo: &Path) -> Result<V1AttachmentReport> {
        self.require(Action::Edit)?;
        let dir = self.attachments_dir();
        let actor = self.actor.clone();
        let mut rep = V1AttachmentReport::default();
        // 1. stage every file (hash + copy happen outside the transaction)
        let mut staged: Vec<(String, Staged, String)> = Vec::new(); // (v1 name, staged, file name)
        for src_dir in v1_source_dirs(repo) {
            let Ok(rd) = fs::read_dir(&src_dir) else { continue };
            let mut entries: Vec<_> = rd.flatten().collect();
            entries.sort_by_key(|e| e.file_name());
            for e in entries {
                if !e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    continue;
                }
                let fname = e.file_name().to_string_lossy().into_owned();
                if !plain_file_name(&fname) {
                    continue;
                }
                rep.files += 1;
                let src_path = e.path();
                match self.stage_src(&dir, &mut || Ok(Box::new(File::open(&src_path)?))) {
                    Ok(st) => staged.push((format!("attachments/{fname}"), st, fname)),
                    Err(_) => rep.failed += 1,
                }
            }
        }
        // 2. move blobs into place, then rows + names + refs in one transaction
        let mut fresh: Vec<bool> = Vec::new();
        for (_, st, _) in &staged {
            fresh.push(commit_staged(&dir, st)?);
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = now_ms();
        let mut by_path: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        for ((v1path, st, fname), new_blob) in staged.iter().zip(&fresh) {
            let (_, row_new) = register(&tx, &actor, &st.hash, st.size, Some(fname), None, now)?;
            if *new_blob || row_new {
                rep.new_blobs += 1;
            }
            rep.bytes += st.size;
            tx.prepare_cached("INSERT OR REPLACE INTO attachment_v1_names(path, hash) VALUES (?1, ?2)")?
                .execute(params![v1path, st.hash])?;
            by_path.insert(v1path.clone(), st.hash.clone());
        }
        let mut referenced: std::collections::HashSet<String> = std::collections::HashSet::new();
        {
            let mut st = tx.prepare("SELECT page_id, id, text FROM blocks WHERE text LIKE 'attachments/%'")?;
            let mut ins = tx.prepare_cached(
                "INSERT OR IGNORE INTO attachment_refs(hash, page_id, block_id, created_at) VALUES (?1,?2,?3,?4)",
            )?;
            let mut q = st.query([])?;
            while let Some(r) = q.next()? {
                let (page, id, text): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
                match by_path.get(text.trim()) {
                    Some(h) => {
                        rep.refs_added += ins.execute(params![h, page, id, now])?;
                        referenced.insert(h.clone());
                    }
                    None => rep.missing_files += 1,
                }
            }
        }
        for (_, st, _) in &staged {
            if !referenced.contains(&st.hash) {
                tx.execute(
                    "INSERT OR IGNORE INTO attachment_refs(hash, page_id, block_id, created_at) VALUES (?1,'','',?2)",
                    params![st.hash, now],
                )?;
                rep.unreferenced_files += 1;
            }
        }
        if rep.files > 0 {
            log_op(
                &tx,
                &actor,
                None,
                None,
                "vault.import_attachments",
                Some(&serde_json::json!({"files": rep.files, "new_blobs": rep.new_blobs, "refs": rep.refs_added}).to_string()),
            )?;
        }
        tx.commit()?;
        Ok(rep)
    }

    /// Write the attachments back as v1 files (see [`v1_dest_dir`]): every
    /// remembered v1 name, plus `attachments/<hash><ext>` for every other
    /// attachment that has a block/page reference. Returns the number of files
    /// written. Fails if a referenced blob is missing.
    pub(crate) fn export_v1_attachments(&self, dest_repo: &Path) -> Result<usize> {
        let mut names: Vec<(String, String)> = Vec::new(); // (file name, hash)
        {
            let mut st = self.conn.prepare("SELECT path, hash FROM attachment_v1_names ORDER BY path")?;
            let mut q = st.query([])?;
            while let Some(r) = q.next()? {
                let p: String = r.get(0)?;
                if let Some(n) = p.strip_prefix("attachments/") {
                    if plain_file_name(n) {
                        names.push((n.to_string(), r.get(1)?));
                    }
                }
            }
            let mut st = self.conn.prepare(
                "SELECT hash, ext FROM attachments a
                 WHERE NOT EXISTS (SELECT 1 FROM attachment_v1_names n WHERE n.hash = a.hash)
                   AND EXISTS (SELECT 1 FROM attachment_refs r WHERE r.hash = a.hash AND r.page_id <> '')",
            )?;
            let mut q = st.query([])?;
            while let Some(r) = q.next()? {
                let (h, ext): (String, String) = (r.get(0)?, r.get(1)?);
                names.push((format!("{h}{ext}"), h));
            }
        }
        if names.is_empty() {
            return Ok(0);
        }
        let dest = v1_dest_dir(dest_repo);
        fs::create_dir_all(&dest)?;
        let dir = self.attachments_dir();
        let (mut written, mut missing) = (0usize, 0usize);
        for (name, hash) in names {
            let src = blob_path(&dir, &hash);
            if !fs::is_file(&src) {
                missing += 1;
                continue;
            }
            match &self.dek {
                None => {
                    fs::copy(&src, dest.join(&name)).with_context(|| format!("writing attachment {name}"))?;
                }
                Some(dek) => {
                    // v1 export of an encrypted notebook is PLAIN v1 (the old format has no encrypted form)
                    let hb = crate::crypto::hash_bytes(&hash).ok_or_else(|| anyhow!("bad hash"))?;
                    let mut r = crate::crypto::DecryptReader::new(File::open(&src)?, dek, &hb)?;
                    let mut out = File::create(dest.join(&name)).with_context(|| format!("writing attachment {name}"))?;
                    std::io::copy(&mut r, &mut out).with_context(|| format!("decrypting attachment {name}"))?;
                }
            }
            written += 1;
        }
        if missing > 0 {
            bail!("{missing} attachment file(s) are missing from {} (run verify_attachments)", dir.display());
        }
        Ok(written)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StoreOptions;

    fn store(dir: &tempfile::TempDir) -> Store {
        Store::create(dir.path().join("nb.folio"), StoreOptions::default()).unwrap()
    }

    #[test]
    fn hash_path_helpers() {
        let h = "a".repeat(64);
        assert_eq!(attachment_hash_from_path(&format!("attachments/{h}.png")), Some(h.clone()));
        assert_eq!(attachment_hash_from_path(&format!("attachments/{h}")), Some(h));
        assert_eq!(attachment_hash_from_path("attachments/uuid.png"), None);
        assert_eq!(attachment_hash_from_path("other/x"), None);
        assert_eq!(clean_ext("Photo.PNG"), ".png");
        assert_eq!(clean_ext("noext"), "");
        assert_eq!(clean_ext("x.we ird"), "");
    }

    #[test]
    fn known_sha256() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store(&dir);
        let a = s.add_attachment_bytes(b"abc", Some("a.TXT"), None).unwrap();
        assert_eq!(a.hash, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!((a.size, a.ext.as_str(), a.mime.as_str()), (3, ".txt", "text/plain"));
        let e = s.add_attachment_bytes(b"", None, None).unwrap();
        assert_eq!(e.hash, "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(s.read_attachment(&e.hash).unwrap(), b"");
    }
}
