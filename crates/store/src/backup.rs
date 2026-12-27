//! Backups of a notebook: one `.foliobackup` file (a ZIP, entries stored uncompressed) per backup.
//!
//! ```text
//! notebook.db                       consistent snapshot of the database (SQLCipher-encrypted if the notebook is)
//! notebook.keys                     the key header (encrypted notebooks only; it holds no secret in clear)
//! attachments/ab/cd/<sha256>        every attachment blob, byte for byte (already encrypted if the notebook is)
//! manifest.json                     format, app version, notebook id and name, date, encrypted, files + SHA-256
//! ```
//!
//! The snapshot is taken with `sqlcipher_export` inside one read transaction, so a notebook that is
//! open and being written gives a consistent copy (never a raw file copy). An encrypted notebook stays
//! encrypted: the copy is exported with the same key and the blobs are copied as they are on disk, so a
//! backup never holds plaintext of it, and restoring asks for the notebook's password as usual.
//!
//! Writing goes to `<final>.partial`, is checked (every entry read back and hashed against the
//! manifest; the snapshot passed `integrity_check` before it was stored and its hash ties the stored
//! bytes to it) and only then renamed. Everything streams in 1 MiB steps, reports progress and can be
//! cancelled. Restoring never overwrites: it extracts into a new, empty notebook path and validates
//! the manifest and every hash first; on any error nothing it wrote is left behind.
//!
//! Plain Rust and `std::path`: nothing here depends on the operating system.

use folio_i18n::tr;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::attachments::{attachments_dir_for, blob_path, valid_hash, walk_files};
use crate::crypto::{self, Dek, header_path_for};

/// File extension (without the dot).
pub const BACKUP_EXT: &str = "foliobackup";
pub(crate) const FORMAT: &str = "folio-backup";
/// Version of the layout above; a newer file is refused with a clear message.
pub const FORMAT_VERSION: u32 = 1;
pub(crate) const DB_ENTRY: &str = "notebook.db";
pub(crate) const KEYS_ENTRY: &str = "notebook.keys";
pub(crate) const MANIFEST_ENTRY: &str = "manifest.json";
pub(crate) const CHUNK: usize = 1 << 20;

/// Why a backup could not be made, read or restored, in words for the person (the app shows them).
#[derive(Debug)]
pub enum BackupError {
    /// Not a Folio backup at all (another ZIP, another file).
    NotABackup,
    /// A Folio backup whose content does not match its manifest (truncated, bit rot, edited).
    Damaged(String),
    /// Made by a newer Folio.
    TooNew(u32),
    Cancelled,
}

impl std::fmt::Display for BackupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotABackup => f.write_str(&tr!("store-backup-not-a-backup")),
            Self::Damaged(d) => f.write_str(&tr!("store-backup-damaged", detail = d.as_str())),
            Self::TooNew(v) => f.write_str(&tr!("store-backup-too-new", format = *v)),
            Self::Cancelled => f.write_str(&tr!("store-backup-cancelled")),
        }
    }
}

impl std::error::Error for BackupError {}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ManifestFile {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub format: String,
    pub format_version: u32,
    pub app_version: String,
    pub notebook_id: String,
    pub notebook_name: String,
    pub created_ms: i64,
    pub encrypted: bool,
    /// [`change_marker`] of the snapshot: lets the app tell whether anything changed since.
    #[serde(default)]
    pub change_marker: i64,
    pub files: Vec<ManifestFile>,
}

impl Manifest {
    /// Bytes of everything the backup holds.
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// What to back up.
pub struct BackupSource<'a> {
    pub db: &'a Path,
    /// The data key (required for an encrypted notebook: the snapshot is checked with it).
    pub dek: Option<&'a Dek>,
    pub notebook_id: &'a str,
    pub notebook_name: &'a str,
    pub app_version: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Snapshot and copy into the backup file.
    Copying,
    /// Reading the file back / checking a file before restoring it.
    Verifying,
    /// Extracting into the new notebook.
    Restoring,
}

/// Progress callback: (phase, bytes done, bytes in this phase).
pub type Progress<'a> = &'a (dyn Fn(Phase, u64, u64) + Sync);

/// A finished, verified backup.
#[derive(Clone, Debug)]
pub struct BackupDone {
    pub path: PathBuf,
    /// Size of the `.foliobackup` file.
    pub size: u64,
    pub manifest: Manifest,
}

/// A backup found in a folder.
#[derive(Clone, Debug)]
pub struct BackupEntry {
    pub path: PathBuf,
    pub size: u64,
    pub manifest: Manifest,
}

// ------------------------------------------------------------------ helpers

pub(crate) fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub(crate) fn cancelled(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) { Err(BackupError::Cancelled.into()) } else { Ok(()) }
}

/// Copy `r` into `w` in 1 MiB steps, hashing, counting into `done`, checking `cancel`.
pub(crate) fn pump(r: &mut dyn Read, w: &mut dyn Write, done: &mut u64, total: u64, phase: Phase, progress: Progress, cancel: &AtomicBool) -> Result<(String, u64)> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut n_total = 0u64;
    loop {
        cancelled(cancel)?;
        let n = match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        h.update(&buf[..n]);
        w.write_all(&buf[..n])?;
        n_total += n as u64;
        *done += n as u64;
        progress(phase, *done, total);
    }
    Ok((hex(&h.finalize()), n_total))
}

/// A name that is a valid file name on Windows, macOS and Linux.
pub fn safe_file_stem(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { c })
        .take(80)
        .collect();
    while s.ends_with(['.', ' ']) {
        s.pop();
    }
    let s = s.trim_start().to_string();
    if s.is_empty() { "Libreta".into() } else { s }
}

/// `<name> <stamp>.foliobackup` (the stamp has no `:`; the app passes local `YYYY-MM-DD HH-MM-SS`).
pub fn backup_file_name(notebook_name: &str, stamp: &str) -> String {
    format!("{} {}.{BACKUP_EXT}", safe_file_stem(notebook_name), safe_file_stem(stamp))
}

fn open_db(path: &Path, dek: Option<&Dek>, create: bool) -> Result<Connection> {
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    if create {
        flags |= OpenFlags::SQLITE_OPEN_CREATE;
    }
    let conn = Connection::open_with_flags(path, flags).with_context(|| format!("opening {}", path.display()))?;
    if let Some(d) = dek {
        crate::encrypted::apply_key(&conn, d)?;
    }
    conn.busy_timeout(Duration::from_secs(10))?;
    Ok(conn)
}

/// A number that grows with every change logged in the notebook (the newest op's rowid).
pub fn change_marker(db: &Path, dek: Option<&Dek>) -> Result<i64> {
    let conn = open_db(db, dek, false)?;
    Ok(conn.query_row("SELECT IFNULL(MAX(rowid), 0) FROM ops", [], |r| r.get(0))?)
}

/// Consistent copy of the live database into the new file `dst` (same key; plain stays plain), checked.
/// Returns the change marker of the copy.
pub(crate) fn snapshot_db(db: &Path, dek: Option<&Dek>, dst: &Path) -> Result<i64> {
    if !db.is_file() {
        bail!("{} does not exist", db.display());
    }
    let src = open_db(db, dek, true)?; // CREATE: ATTACH of the new copy needs it
    let path = dst.to_str().ok_or_else(|| anyhow!("non-UTF-8 path"))?;
    match dek {
        Some(d) => {
            let lit = crypto::sqlcipher_key_literal(d);
            let sql = zeroize::Zeroizing::new(format!("ATTACH DATABASE ?1 AS copy KEY \"{}\"", std::str::from_utf8(&lit).expect("ascii")));
            src.execute(&sql, [path])?;
        }
        None => {
            src.execute("ATTACH DATABASE ?1 AS copy KEY ''", [path])?;
        }
    }
    // One read transaction: every table is read from the same snapshot while the writer goes on.
    let r = (|| -> Result<()> {
        src.execute_batch("BEGIN")?;
        // It starts with the first read. An ordinary one, which SQLite repeats if another connection changed
        // the schema since this one read it: the export would fail instead ("database schema has changed").
        src.query_row("SELECT COUNT(*) FROM main.sqlite_schema", [], |r| r.get::<_, i64>(0))?;
        let r = src.query_row("SELECT sqlcipher_export('copy')", [], |_| Ok(())).map_err(|e| anyhow!("copying the database failed: {e}"));
        let c = src.execute_batch(if r.is_ok() { "COMMIT" } else { "ROLLBACK" });
        r?;
        c?;
        Ok(())
    })();
    let _ = src.query_row("PRAGMA copy.journal_mode = DELETE", [], |_| Ok(()));
    let _ = src.execute("DETACH DATABASE copy", []);
    drop(src);
    r?;
    let copy = open_db(dst, dek, false)?;
    let ic: String = copy.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if ic != "ok" {
        bail!("the snapshot does not pass integrity_check: {ic}");
    }
    Ok(copy.query_row("SELECT IFNULL(MAX(rowid), 0) FROM ops", [], |r| r.get(0)).unwrap_or(0))
}

/// Byte-for-byte copy of a closed encrypted notebook whose key is not in memory (the backup before an
/// update covers every notebook, locked ones too). It stays encrypted. Without the key it cannot run
/// `integrity_check`, so it refuses a database that is open or was not closed cleanly (a non-empty
/// `-wal` or a `-journal` beside it): the copy would not be consistent. Returns change marker 0.
pub(crate) fn snapshot_sealed(db: &Path, dst: &Path, cancel: &AtomicBool) -> Result<i64> {
    if !db.is_file() {
        bail!("{} does not exist", db.display());
    }
    let wal = sfx(db, "-wal");
    if fs::metadata(&wal).is_ok_and(|m| m.len() > 0) || sfx(db, "-journal").exists() {
        bail!("the encrypted notebook is open or was not closed cleanly; unlock it once and try again");
    }
    let mut from = File::open(db)?;
    let mut to = File::create(dst)?;
    let mut buf = vec![0u8; CHUNK];
    loop {
        cancelled(cancel)?;
        let n = from.read(&mut buf)?;
        if n == 0 {
            break;
        }
        to.write_all(&buf[..n])?;
    }
    to.sync_all()?;
    Ok(0)
}

pub(crate) fn sfx(p: &Path, s: &str) -> PathBuf {
    let mut o = p.as_os_str().to_owned();
    o.push(s);
    PathBuf::from(o)
}

fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() && !sfx(&first, ".partial").exists() {
        return first;
    }
    let stem = name.trim_end_matches(&format!(".{BACKUP_EXT}"));
    (2..).map(|i| dir.join(format!("{stem} ({i}).{BACKUP_EXT}"))).find(|p| !p.exists() && !sfx(p, ".partial").exists()).expect("a free name")
}

pub(crate) fn attachment_blobs(db: &Path) -> Vec<(String, PathBuf)> {
    let dir = attachments_dir_for(db);
    let mut files = Vec::new();
    walk_files(&dir, &mut files);
    let mut v: Vec<(String, PathBuf)> = files
        .into_iter()
        .filter_map(|f| {
            let name = f.file_name()?.to_str()?.to_string();
            let in_tmp = f.parent().is_some_and(|p| p.file_name().is_some_and(|n| n == ".tmp"));
            (!in_tmp && valid_hash(&name)).then_some((name, f))
        })
        .collect();
    v.sort();
    v
}

pub(crate) fn entry_for_blob(hash: &str) -> String {
    format!("attachments/{}/{}/{hash}", &hash[0..2], &hash[2..4])
}

/// The blob hash of an allowed attachment entry name.
fn blob_of_entry(name: &str) -> Option<&str> {
    let rest = name.strip_prefix("attachments/")?;
    let mut it = rest.split('/');
    let (a, b, h) = (it.next()?, it.next()?, it.next()?);
    (it.next().is_none() && valid_hash(h) && a == &h[0..2] && b == &h[2..4]).then_some(h)
}

pub(crate) fn options(size: u64) -> zip::write::SimpleFileOptions {
    zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).large_file(size >= u32::MAX as u64 / 2)
}

// ------------------------------------------------------------------ create

/// Make a backup of `src` in `out_dir` (which must exist). `stamp` goes into the file name.
pub fn create_backup(src: &BackupSource, out_dir: &Path, created_ms: i64, stamp: &str, progress: Progress, cancel: &AtomicBool) -> Result<BackupDone> {
    let t0 = web_time::Instant::now();
    let encrypted = crypto::detect(src.db) != crypto::NotebookKind::Plain;
    folio_log::info("backups: backup started", &[("notebook", src.db.into()), ("dest", out_dir.into()), ("encrypted", encrypted.into()), ("sealed", (encrypted && src.dek.is_none()).into())]);
    // An encrypted notebook without its key (closed and locked) is copied sealed: see `snapshot_sealed`.
    let sealed = encrypted && src.dek.is_none();
    if !out_dir.is_dir() {
        bail!("the folder {} is not available", out_dir.display());
    }
    let final_path = unique_path(out_dir, &backup_file_name(src.notebook_name, stamp));
    let partial = sfx(&final_path, ".partial");
    let snap = sfx(&final_path, ".db.partial");
    let r = (|| -> Result<BackupDone> {
        let marker = if sealed { snapshot_sealed(src.db, &snap, cancel)? } else { snapshot_db(src.db, src.dek, &snap)? };
        cancelled(cancel)?;
        let keys = if encrypted { Some(header_for_backup(src.db, src.dek)?) } else { None };
        let blobs = attachment_blobs(src.db);
        let sizes: Vec<u64> = blobs.iter().map(|(_, p)| fs::metadata(p).map(|m| m.len()).unwrap_or(0)).collect();
        let snap_len = fs::metadata(&snap)?.len();
        let total = snap_len + sizes.iter().sum::<u64>();
        let mut done = 0u64;
        let mut files = Vec::new();
        let mut zw = zip::ZipWriter::new(BufWriter::with_capacity(CHUNK, File::create(&partial)?));
        zw.start_file(DB_ENTRY, options(snap_len))?;
        let (h, n) = pump(&mut File::open(&snap)?, &mut zw, &mut done, total, Phase::Copying, progress, cancel)?;
        files.push(ManifestFile { path: DB_ENTRY.into(), size: n, sha256: h });
        if let Some(k) = &keys {
            zw.start_file(KEYS_ENTRY, options(k.len() as u64))?;
            zw.write_all(k)?;
            files.push(ManifestFile { path: KEYS_ENTRY.into(), size: k.len() as u64, sha256: hex(&Sha256::digest(k)) });
        }
        for ((hash, path), size) in blobs.iter().zip(sizes) {
            // A blob swept by GC since the listing is simply not part of the backup.
            let mut f = match File::open(path) {
                Ok(f) => f,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            let name = entry_for_blob(hash);
            zw.start_file(name.as_str(), options(size))?;
            let (h, n) = pump(&mut f, &mut zw, &mut done, total, Phase::Copying, progress, cancel)?;
            files.push(ManifestFile { path: name, size: n, sha256: h });
        }
        let manifest = Manifest {
            format: FORMAT.into(),
            format_version: FORMAT_VERSION,
            app_version: src.app_version.into(),
            notebook_id: src.notebook_id.into(),
            notebook_name: src.notebook_name.into(),
            created_ms,
            encrypted,
            change_marker: marker,
            files,
        };
        zw.start_file(MANIFEST_ENTRY, options(0))?;
        zw.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
        let w = zw.finish()?;
        let f = w.into_inner().map_err(|e| e.into_error())?;
        f.sync_all()?;
        drop(f);
        let _ = fs::remove_file(&snap);
        // Read everything back before it counts.
        let checked = verify_file(&partial, progress, cancel)?;
        if checked != manifest {
            return Err(BackupError::Damaged(tr!("store-backup-d-index-mismatch")).into());
        }
        fs::rename(&partial, &final_path)?;
        let size = fs::metadata(&final_path)?.len();
        Ok(BackupDone { path: final_path.clone(), size, manifest })
    })();
    if r.is_err() {
        let _ = fs::remove_file(&partial);
        let _ = fs::remove_file(&final_path);
    }
    let _ = fs::remove_file(&snap);
    let _ = fs::remove_file(sfx(&snap, "-journal"));
    match &r {
        Ok(d) => folio_log::info(
            "backups: backup finished and verified",
            &[("path", d.path.as_path().into()), ("bytes", d.size.into()), ("files", d.manifest.files.len().into()), ("attachments", d.manifest.files.len().saturating_sub(if d.manifest.encrypted { 2 } else { 1 }).into()), ("ms", folio_log::since(t0))],
        ),
        Err(e) => {
            let cancelled = e.downcast_ref::<BackupError>().is_some_and(|b| matches!(b, BackupError::Cancelled));
            if cancelled {
                folio_log::info("backups: backup cancelled", &[("dest", out_dir.into()), ("ms", folio_log::since(t0))]);
            } else {
                folio_log::error("backups: backup failed", &[("notebook", src.db.into()), ("dest", out_dir.into()), ("error", folio_log::err(e)), ("ms", folio_log::since(t0))]);
            }
        }
    }
    r
}

// ------------------------------------------------------------------ read and verify

fn open_archive(path: &Path) -> Result<zip::ZipArchive<File>> {
    let f = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    zip::ZipArchive::new(f).map_err(|_| {
        // A truncated backup loses its central directory: tell it apart from a foreign file by its name.
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(BACKUP_EXT)) {
            BackupError::Damaged(tr!("store-backup-d-not-zip")).into()
        } else {
            BackupError::NotABackup.into()
        }
    })
}

fn manifest_of(z: &mut zip::ZipArchive<File>) -> Result<Manifest> {
    let mut e = z.by_name(MANIFEST_ENTRY).map_err(|_| BackupError::NotABackup)?;
    if e.size() > 64 << 20 {
        return Err(BackupError::NotABackup.into());
    }
    let mut b = Vec::new();
    e.read_to_end(&mut b).map_err(|e| BackupError::Damaged(tr!("store-backup-d-index", error = e.to_string())))?;
    let m: Manifest = serde_json::from_slice(&b).map_err(|_| BackupError::NotABackup)?;
    if m.format != FORMAT {
        return Err(BackupError::NotABackup.into());
    }
    if m.format_version > FORMAT_VERSION {
        return Err(BackupError::TooNew(m.format_version).into());
    }
    Ok(m)
}

/// The manifest only (cheap: listing a folder of backups).
pub fn read_manifest(path: &Path) -> Result<Manifest> {
    manifest_of(&mut open_archive(path)?)
}

/// Check that every entry is one the format allows, listed once, and that the manifest lists nothing else.
fn check_layout(z: &mut zip::ZipArchive<File>, m: &Manifest) -> Result<()> {
    let damaged = |s: String| -> anyhow::Error { BackupError::Damaged(s).into() };
    let mut listed: BTreeMap<&str, &ManifestFile> = BTreeMap::new();
    for f in &m.files {
        let ok = f.path == DB_ENTRY || f.path == KEYS_ENTRY || blob_of_entry(&f.path).is_some();
        if !ok || f.sha256.len() != 64 || listed.insert(f.path.as_str(), f).is_some() {
            return Err(damaged(tr!("store-backup-d-unexpected-entry", name = f.path.to_string())));
        }
    }
    if !listed.contains_key(DB_ENTRY) {
        return Err(damaged(tr!("store-backup-d-no-database")));
    }
    if m.encrypted != listed.contains_key(KEYS_ENTRY) {
        return Err(damaged(tr!("store-backup-d-keys-mismatch")));
    }
    let mut seen = 0;
    for i in 0..z.len() {
        let e = z.by_index(i).map_err(|e| damaged(tr!("store-backup-d-entry", n = i, error = e.to_string())))?;
        let name = e.name().map_err(|e| damaged(tr!("store-backup-d-entry", n = i, error = e.to_string())))?.to_string();
        if name == MANIFEST_ENTRY || name.ends_with('/') {
            continue;
        }
        if !listed.contains_key(name.as_str()) {
            return Err(damaged(tr!("store-backup-d-not-in-index", name = name.to_string())));
        }
        seen += 1;
    }
    if seen != listed.len() {
        return Err(damaged(tr!("store-backup-d-missing-files")));
    }
    Ok(())
}

/// Read the whole file back: layout, sizes and SHA-256 of every entry, the key header decodes.
pub fn verify_file(path: &Path, progress: Progress, cancel: &AtomicBool) -> Result<Manifest> {
    let t0 = web_time::Instant::now();
    let r = verify_file_inner(path, progress, cancel);
    match &r {
        Ok(m) => folio_log::debug("backups: backup verified", &[("path", path.into()), ("files", m.files.len().into()), ("bytes", m.total_bytes().into()), ("ms", folio_log::since(t0))]),
        Err(e) => folio_log::warn("backups: backup failed verification", &[("path", path.into()), ("error", folio_log::err(e)), ("ms", folio_log::since(t0))]),
    }
    r
}

fn verify_file_inner(path: &Path, progress: Progress, cancel: &AtomicBool) -> Result<Manifest> {
    let mut z = open_archive(path)?;
    let m = manifest_of(&mut z)?;
    check_layout(&mut z, &m)?;
    let total = m.total_bytes();
    let mut done = 0u64;
    for f in &m.files {
        let mut e = z.by_name(&f.path).map_err(|e| BackupError::Damaged(format!("{}: {e}", f.path)))?;
        let mut keys = Vec::new();
        let (h, n) = if f.path == KEYS_ENTRY {
            let r = pump(&mut e, &mut keys, &mut done, total, Phase::Verifying, progress, cancel);
            r
        } else {
            pump(&mut e, &mut io::sink(), &mut done, total, Phase::Verifying, progress, cancel)
        }
        .map_err(|err| match err.downcast::<BackupError>() {
            Ok(b) => b.into(),
            Err(other) => anyhow::Error::from(BackupError::Damaged(format!("{}: {other}", f.path))),
        })?;
        if h != f.sha256 || n != f.size {
            return Err(BackupError::Damaged(tr!("store-backup-d-checksum", name = f.path.to_string())).into());
        }
        if f.path == KEYS_ENTRY {
            crypto::Header::decode(&keys).map_err(|e| BackupError::Damaged(tr!("store-backup-d-keys-header", error = e.to_string())))?;
        }
    }
    Ok(m)
}

/// The backups of `notebook_id` (all Folio backups when `None`) in `dir`, newest first. Files that are
/// not backups, or are damaged beyond reading their manifest, are skipped.
pub fn list_backups(dir: &Path, notebook_id: Option<&str>) -> Vec<BackupEntry> {
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<BackupEntry> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(BACKUP_EXT)) && p.is_file())
        .filter_map(|p| {
            let manifest = read_manifest(&p).ok()?;
            let size = fs::metadata(&p).ok()?.len();
            Some(BackupEntry { path: p, size, manifest })
        })
        .filter(|b| notebook_id.is_none_or(|id| b.manifest.notebook_id == id))
        .collect();
    v.sort_by(|a, b| b.manifest.created_ms.cmp(&a.manifest.created_ms).then_with(|| b.path.cmp(&a.path)));
    v
}

/// Keep the newest `keep` backups of `notebook_id` in `dir` and delete the rest. Call only after a new
/// backup verified. Only files whose manifest names this notebook are ever touched.
pub fn prune_backups(dir: &Path, notebook_id: &str, keep: usize) -> Result<Vec<PathBuf>> {
    let keep = keep.max(1);
    let mut removed = Vec::new();
    for b in list_backups(dir, Some(notebook_id)).into_iter().skip(keep) {
        fs::remove_file(&b.path).with_context(|| format!("removing {}", b.path.display())).inspect_err(|e| {
            folio_log::warn("backups: could not delete an old backup", &[("path", b.path.as_path().into()), ("error", folio_log::err(e))]);
        })?;
        folio_log::debug("backups: old backup deleted", &[("path", b.path.as_path().into()), ("bytes", b.size.into())]);
        removed.push(b.path);
    }
    if !removed.is_empty() {
        folio_log::info("backups: pruned", &[("deleted", removed.len().into()), ("keep", keep.into())]);
    }
    Ok(removed)
}

// ------------------------------------------------------------------ restore

/// Restore the backup at `path` as the notebook `dest_db` (its folder exists; nothing of the notebook
/// may exist yet). Validates first; on error everything written here is removed.
pub fn restore_backup(path: &Path, dest_db: &Path, progress: Progress, cancel: &AtomicBool) -> Result<Manifest> {
    let t0 = web_time::Instant::now();
    folio_log::info("backups: restoring", &[("backup", path.into()), ("dest", dest_db.into())]);
    let r = restore_backup_inner(path, dest_db, progress, cancel);
    match &r {
        Ok(m) => folio_log::info("backups: restore finished", &[("dest", dest_db.into()), ("encrypted", m.encrypted.into()), ("files", m.files.len().into()), ("bytes", m.total_bytes().into()), ("ms", folio_log::since(t0))]),
        Err(e) => folio_log::error("backups: restore failed (written files removed)", &[("backup", path.into()), ("dest", dest_db.into()), ("error", folio_log::err(e)), ("ms", folio_log::since(t0))]),
    }
    r
}

fn restore_backup_inner(path: &Path, dest_db: &Path, progress: Progress, cancel: &AtomicBool) -> Result<Manifest> {
    let keys_path = header_path_for(dest_db);
    let att_dir = attachments_dir_for(dest_db);
    if dest_db.exists() || keys_path.exists() || att_dir.exists() {
        bail!("{} already exists", dest_db.display());
    }
    let m = verify_file(path, progress, cancel)?;
    let tmp_db = sfx(dest_db, ".restoring");
    let r = (|| -> Result<()> {
        let mut z = open_archive(path)?;
        let total = m.total_bytes();
        let mut done = 0u64;
        for f in &m.files {
            let target = match f.path.as_str() {
                DB_ENTRY => tmp_db.clone(),
                KEYS_ENTRY => keys_path.clone(),
                other => blob_path(&att_dir, blob_of_entry(other).ok_or_else(|| BackupError::Damaged(other.into()))?),
            };
            if let Some(p) = target.parent() {
                fs::create_dir_all(p)?;
            }
            let mut e = z.by_name(&f.path).map_err(|e| BackupError::Damaged(format!("{}: {e}", f.path)))?;
            let mut out = BufWriter::with_capacity(CHUNK, File::create(&target)?);
            let (h, n) = pump(&mut e, &mut out, &mut done, total, Phase::Restoring, progress, cancel)?;
            let file = out.into_inner().map_err(|e| e.into_error())?;
            file.sync_all()?;
            // The file may have changed since it was verified.
            if h != f.sha256 || n != f.size {
                return Err(BackupError::Damaged(tr!("store-backup-d-checksum", name = f.path.to_string())).into());
            }
        }
        if !m.encrypted {
            let conn = open_db(&tmp_db, None, false)?;
            let ic: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
            if ic != "ok" {
                return Err(BackupError::Damaged(tr!("store-backup-d-integrity", error = ic.to_string())).into());
            }
        }
        // A restored notebook is a new replica: it must not write as the original's device (the device
        // id is in the file, encrypted in an encrypted one). The store makes a new one at the first open.
        File::create(crate::store::new_device_marker(dest_db))?.sync_all()?;
        fs::rename(&tmp_db, dest_db)?;
        Ok(())
    })();
    if r.is_err() {
        for p in [&tmp_db, &dest_db.to_path_buf(), &keys_path, &sfx(&tmp_db, "-journal"), &crate::store::new_device_marker(dest_db)] {
            let _ = fs::remove_file(p);
        }
        let _ = fs::remove_dir_all(&att_dir);
    }
    r.map(|_| m)
}

/// The key header as it goes into a backup: without its `external` slots (Desbloqueo rápido: a Windows
/// Hello key, a keychain item), which belong to this computer. A restored or copied notebook asks for the
/// password. Re-signing the header needs the data key; a sealed backup (notebook locked) keeps the bytes as
/// they are, and the app ignores those slots anyway because they name the original notebook folder.
pub(crate) fn header_for_backup(db: &Path, dek: Option<&Dek>) -> Result<Vec<u8>> {
    let bytes = fs::read(header_path_for(db)).context("reading the key header")?;
    let Some(dek) = dek else { return Ok(bytes) };
    let (mut h, raw) = crypto::Header::decode(&bytes).map_err(|e| anyhow::anyhow!("reading the key header: {e}"))?;
    h.check_dek(dek, &raw).map_err(|e| anyhow::anyhow!("reading the key header: {e}"))?;
    if !h.remove_kind(crypto::SlotKind::External) {
        return Ok(bytes);
    }
    Ok(h.encode(dek))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{KdfParams, Store, StoreOptions};
    use std::sync::Arc;
    use tempfile::TempDir;

    fn opts() -> StoreOptions {
        StoreOptions::default()
    }

    fn none(_: Phase, _: u64, _: u64) {}

    const MARKER: &str = "PLAINTEXT-MARKER-7f3a9c";

    /// A notebook with pages, blocks, history and two attachments; returns its key (encrypted ones).
    fn make(dir: &Path, encrypted: bool) -> (PathBuf, Option<Dek>) {
        let db = dir.join("nb.db");
        let mut s = if encrypted {
            Store::create_encrypted_with(&db, opts(), "correct horse battery", KdfParams::insecure_fast_for_tests()).unwrap()
        } else {
            Store::create(&db, opts()).unwrap()
        };
        let p = s.create_page(None, "Primera").unwrap().id;
        let block = folio_core::Block { id: String::new(), kind: "paragraph".into(), text: MARKER.into(), depth: 0, checked: None, extra: Default::default() };
        s.insert_block(&p, None, None, &block).unwrap();
        s.create_snapshot(&p, crate::SnapshotReason::Manual, None).unwrap();
        s.add_attachment_bytes(format!("{MARKER} adjunto").as_bytes(), Some("a.txt"), None).unwrap();
        s.add_attachment_bytes(&vec![7u8; 3 << 20], Some("big.bin"), None).unwrap();
        s.checkpoint().unwrap();
        let dek = s.data_key().ok();
        (db, dek)
    }

    fn src<'a>(db: &'a Path, dek: Option<&'a Dek>) -> BackupSource<'a> {
        BackupSource { db, dek, notebook_id: "nb-1", notebook_name: "Mi: libreta?", app_version: "0.1.0" }
    }

    fn open(db: &Path, dek: Option<&Dek>) -> Store {
        match dek {
            Some(k) => Store::open_with_dek(db, opts(), k).unwrap(),
            None => Store::open(db, opts()).unwrap(),
        }
    }

    /// Another connection may add tables (a migration, an index) while the copy starts.
    #[test]
    fn a_schema_that_changes_meanwhile_does_not_spoil_the_copy() {
        let d = TempDir::new().unwrap();
        let (db, _) = make(d.path(), false);
        let stop = Arc::new(AtomicBool::new(false));
        let writer = std::thread::spawn({
            let (db, stop) = (db.clone(), stop.clone());
            move || {
                let c = open_db(&db, None, false).unwrap();
                let mut n = 0;
                while !stop.load(Ordering::Relaxed) {
                    c.execute_batch(&format!("CREATE TABLE extra{n}(x)")).unwrap();
                    n = (n + 1) % 1000;
                    if n == 0 {
                        c.execute_batch(&(0..1000).map(|i| format!("DROP TABLE extra{i};")).collect::<String>()).unwrap();
                    }
                }
            }
        });
        let bad: Vec<String> = (0..60).filter_map(|i| snapshot_db(&db, None, &d.path().join(format!("copy{i}.db"))).err()).map(|e| format!("{e:#}")).collect();
        stop.store(true, Ordering::Relaxed);
        writer.join().unwrap();
        assert!(bad.is_empty(), "{bad:?}");
    }

    /// Size check, run by hand: `--ignored measure_one_gigabyte --nocapture`. About 1 GiB of attachments
    /// (64 × 16 MiB, made one at a time) in a plain notebook under the system temp folder; prints the
    /// time of the backup and of the restore. Peak memory is read from outside the process.
    #[test]
    #[ignore]
    fn measure_one_gigabyte() {
        let d = TempDir::new().unwrap();
        let db = d.path().join("nb.db");
        let mut s = Store::create(&db, opts()).unwrap();
        let mut buf = vec![0u8; 16 << 20];
        for i in 0..64u64 {
            let mut x = 0x9E37_79B9_7F4A_7C15u64 ^ (i + 1);
            for c in buf.chunks_mut(8) {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                c.copy_from_slice(&x.to_le_bytes()[..c.len()]);
            }
            s.add_attachment_bytes(&buf, Some("big.bin"), None).unwrap();
        }
        drop(buf);
        s.checkpoint().unwrap();
        drop(s);
        let out = d.path().join("out");
        fs::create_dir_all(&out).unwrap();
        let t0 = web_time::Instant::now();
        let done = create_backup(&src(&db, None), &out, 1, "x", &none, &AtomicBool::new(false)).unwrap();
        let t_backup = t0.elapsed();
        let dest = d.path().join("restored").join("nb.db");
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        let t1 = web_time::Instant::now();
        restore_backup(&done.path, &dest, &none, &AtomicBool::new(false)).unwrap();
        println!("MEASURE size={} backup={:.1}s restore={:.1}s", done.size, t_backup.as_secs_f64(), t1.elapsed().as_secs_f64());
    }

    fn roundtrip(encrypted: bool) {
        let d = TempDir::new().unwrap();
        let (db, dek) = make(d.path(), encrypted);
        let out = d.path().join("out");
        fs::create_dir_all(&out).unwrap();
        // a writer keeps adding page+block pairs, one transaction each, during the backup
        let stop = Arc::new(AtomicBool::new(false));
        let started = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let writer = {
            let (db, dek, stop, started) = (db.clone(), dek.clone(), stop.clone(), started.clone());
            std::thread::spawn(move || {
                let mut s = open(&db, dek.as_ref());
                let mut n = 0;
                while !stop.load(Ordering::Relaxed) {
                    s.create_page(None, &format!("w{n}")).unwrap();
                    n += 1;
                    started.store(n, Ordering::Relaxed);
                }
                n
            })
        };
        // the backup has to start while the writer is really writing (opening an encrypted notebook can take
        // longer than a fixed sleep, and then the backup finished before the first write)
        let t = web_time::Instant::now();
        while started.load(Ordering::Relaxed) == 0 && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let done = create_backup(&src(&db, dek.as_ref()), &out, 1_700_000_000_000, "2026-12-10 14-30-00", &none, &AtomicBool::new(false)).unwrap();
        stop.store(true, Ordering::Relaxed);
        let written = writer.join().unwrap();
        assert!(written > 0);
        assert_eq!(done.path.file_name().unwrap().to_str().unwrap(), "Mi_ libreta_ 2026-12-10 14-30-00.foliobackup");
        assert_eq!(done.manifest.encrypted, encrypted);
        let raw = fs::read(&done.path).unwrap();
        let has = |needle: &[u8]| raw.windows(needle.len()).any(|w| w == needle);
        assert_eq!(has(MARKER.as_bytes()), !encrypted, "plaintext of an encrypted notebook must never be in its backup");

        // restore into a new notebook: same pages, blocks, history and attachment bytes as the snapshot
        let dest = d.path().join("restored").join("nb.db");
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        let m = restore_backup(&done.path, &dest, &none, &AtomicBool::new(false)).unwrap();
        assert_eq!(m, done.manifest);
        if encrypted {
            assert!(Store::open(&dest, opts()).is_err(), "needs the password");
            Store::open_with_password(&dest, opts(), "correct horse battery").unwrap();
        }
        let r = open(&dest, dek.as_ref());
        let snap = open(&db, dek.as_ref());
        assert!(r.check_consistency().unwrap().is_empty());
        let pages = r.page_tree().unwrap();
        assert!(pages.iter().any(|p| p.meta.title == "Primera"));
        // consistency: every page of the restored copy exists in the original, and only whole pages
        let titles: Vec<_> = pages.iter().map(|p| p.meta.title.clone()).collect();
        let w = titles.iter().filter(|t| t.starts_with('w')).count();
        assert!((0..=written).contains(&w));
        let first = pages.iter().find(|p| p.meta.title == "Primera").unwrap().meta.id.clone();
        assert_eq!(r.load_blocks(&first).unwrap(), snap.load_blocks(&first).unwrap());
        assert_eq!(r.list_snapshots(&first).unwrap().len(), snap.list_snapshots(&first).unwrap().len());
        assert!(!r.list_snapshots(&first).unwrap().is_empty());
        let (a, b) = (r.list_attachments().unwrap(), snap.list_attachments().unwrap());
        assert_eq!(a.len(), 2);
        assert_eq!(a, b);
        for at in &a {
            assert_eq!(r.read_attachment(&at.hash).unwrap(), snap.read_attachment(&at.hash).unwrap());
        }
        // restoring onto something that exists is refused
        assert!(restore_backup(&done.path, &dest, &none, &AtomicBool::new(false)).is_err());
    }

    #[test]
    fn a_locked_encrypted_notebook_is_backed_up_sealed_and_restores() {
        let d = TempDir::new().unwrap();
        let (db, dek) = make(d.path(), true);
        assert!(dek.is_some());
        let out = d.path().join("out");
        fs::create_dir_all(&out).unwrap();
        // No key in memory: the notebook is closed and locked.
        let done = create_backup(&src(&db, None), &out, 1, "sellada", &none, &AtomicBool::new(false)).unwrap();
        assert!(done.manifest.encrypted);
        let raw = fs::read(&done.path).unwrap();
        assert!(!raw.windows(MARKER.len()).any(|w| w == MARKER.as_bytes()), "still encrypted");
        let dest = d.path().join("restored").join("nb.db");
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        restore_backup(&done.path, &dest, &none, &AtomicBool::new(false)).unwrap();
        let r = Store::open_with_password(&dest, opts(), "correct horse battery").unwrap();
        assert!(r.page_tree().unwrap().iter().any(|p| p.meta.title == "Primera"));
        assert_eq!(r.list_attachments().unwrap().len(), 2);
        // A notebook left open (non-empty WAL) is refused rather than copied inconsistently.
        let s = open(&db, dek.as_ref());
        let mut s = s;
        s.create_page(None, "abierta").unwrap();
        if fs::metadata(sfx(&db, "-wal")).is_ok_and(|m| m.len() > 0) {
            assert!(create_backup(&src(&db, None), &out, 2, "abierta", &none, &AtomicBool::new(false)).is_err());
        }
        drop(s);
    }

    /// A restored notebook is a new replica: a new device id (also in an encrypted one, where the restore
    /// cannot read the file), kept from then on; the original keeps its own.
    #[test]
    fn restore_gives_a_new_device_id() {
        for encrypted in [false, true] {
            let d = TempDir::new().unwrap();
            let (db, dek) = make(d.path(), encrypted);
            let original = open(&db, dek.as_ref()).actor().device;
            let out = d.path().join("out");
            fs::create_dir_all(&out).unwrap();
            let done = create_backup(&src(&db, dek.as_ref()), &out, 1, "d", &none, &AtomicBool::new(false)).unwrap();
            let dest = d.path().join("restored").join("nb.db");
            fs::create_dir_all(dest.parent().unwrap()).unwrap();
            restore_backup(&done.path, &dest, &none, &AtomicBool::new(false)).unwrap();
            assert!(crate::store::new_device_marker(&dest).exists());
            let restored = open(&dest, dek.as_ref()).actor().device;
            assert_ne!(restored, original, "encrypted: {encrypted}");
            assert!(!crate::store::new_device_marker(&dest).exists(), "the marker is used once");
            assert_eq!(open(&dest, dek.as_ref()).actor().device, restored, "kept after reopening");
            assert_eq!(open(&db, dek.as_ref()).actor().device, original);
        }
    }

    #[test]
    fn quick_unlock_slots_never_go_into_a_backup() {
        let d = TempDir::new().unwrap();
        let (db, dek) = make(d.path(), true);
        let mut s = open(&db, dek.as_ref());
        s.add_external_slot("folio-quick/1/app.folio/nb/ref", vec![9u8; 72]).unwrap();
        drop(s);
        assert!(Store::slots_of(&db).unwrap().iter().any(|s| s.kind == crypto::SlotKind::External));
        let out = d.path().join("out");
        fs::create_dir_all(&out).unwrap();
        let done = create_backup(&src(&db, dek.as_ref()), &out, 1, "q", &none, &AtomicBool::new(false)).unwrap();
        let dest = d.path().join("restored").join("nb.db");
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        restore_backup(&done.path, &dest, &none, &AtomicBool::new(false)).unwrap();
        assert!(!Store::slots_of(&dest).unwrap().iter().any(|s| s.kind == crypto::SlotKind::External));
        // The restored copy still opens with the password and the original keeps its slot.
        Store::open_with_password(&dest, opts(), "correct horse battery").unwrap();
        assert!(Store::slots_of(&db).unwrap().iter().any(|s| s.kind == crypto::SlotKind::External));
    }

    #[test]
    fn plain_backup_while_writing_restores_the_same_notebook() {
        roundtrip(false);
    }

    #[test]
    fn encrypted_backup_stays_encrypted_and_restores() {
        roundtrip(true);
    }

    fn assert_refused(file: &Path, d: &Path) -> String {
        let dest_dir = d.join(format!("r-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dest_dir).unwrap();
        let dest = dest_dir.join("nb.db");
        let e = restore_backup(file, &dest, &none, &AtomicBool::new(false)).unwrap_err();
        let left: Vec<_> = fs::read_dir(&dest_dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert!(left.is_empty(), "nothing is left behind: {left:?}");
        assert!(e.downcast_ref::<BackupError>().is_some(), "a typed, explainable error: {e:#}");
        e.to_string()
    }

    #[test]
    fn damaged_and_foreign_files_are_refused_leaving_nothing() {
        let d = TempDir::new().unwrap();
        let (db, dek) = make(d.path(), false);
        let out = d.path().join("out");
        fs::create_dir_all(&out).unwrap();
        let good = create_backup(&src(&db, dek.as_ref()), &out, 1, "a", &none, &AtomicBool::new(false)).unwrap().path;
        let bytes = fs::read(&good).unwrap();
        // truncated
        let t = out.join("t.foliobackup");
        fs::write(&t, &bytes[..bytes.len() / 2]).unwrap();
        assert!(assert_refused(&t, d.path()).contains("dañada"));
        // one flipped byte in the middle of the attachment data
        let f = out.join("f.foliobackup");
        let mut b = bytes.clone();
        let mid = b.len() / 2;
        b[mid] ^= 0x40;
        fs::write(&f, &b).unwrap();
        assert!(assert_refused(&f, d.path()).contains("dañada"));
        // wrong manifest: rewrite it with another checksum for the database
        let w = out.join("w.foliobackup");
        {
            let mut z = zip::ZipArchive::new(File::open(&good).unwrap()).unwrap();
            let mut m = manifest_of(&mut z).unwrap();
            m.files[0].sha256 = "0".repeat(64);
            let mut zw = zip::ZipWriter::new(File::create(&w).unwrap());
            for i in 0..z.len() {
                let mut e = z.by_index(i).unwrap();
                let name = e.name().unwrap().to_string();
                zw.start_file(name.as_str(), options(0)).unwrap();
                if name == MANIFEST_ENTRY {
                    zw.write_all(&serde_json::to_vec(&m).unwrap()).unwrap();
                } else {
                    io::copy(&mut e, &mut zw).unwrap();
                }
            }
            zw.finish().unwrap();
        }
        assert!(assert_refused(&w, d.path()).contains("dañada"));
        // a foreign ZIP and a foreign file
        let z = out.join("otra.zip");
        {
            let mut zw = zip::ZipWriter::new(File::create(&z).unwrap());
            zw.start_file("hola.txt", options(0)).unwrap();
            zw.write_all(b"hola").unwrap();
            zw.finish().unwrap();
        }
        assert!(assert_refused(&z, d.path()).contains("no es una copia"));
        let txt = out.join("nota.txt");
        fs::write(&txt, b"nada").unwrap();
        assert!(assert_refused(&txt, d.path()).contains("no es una copia"));
        // only the good one is listed as a backup of this notebook (damaged ones whose manifest still reads are listed too)
        assert!(list_backups(&out, Some("nb-1")).iter().any(|b| b.path == good));
    }

    #[test]
    fn a_cancelled_backup_leaves_nothing() {
        let d = TempDir::new().unwrap();
        let (db, _) = make(d.path(), false);
        let out = d.path().join("out");
        fs::create_dir_all(&out).unwrap();
        let cancel = AtomicBool::new(false);
        let progress = |_: Phase, done: u64, _: u64| {
            if done > 1 << 20 {
                cancel.store(true, Ordering::Relaxed);
            }
        };
        let e = create_backup(&src(&db, None), &out, 1, "x", &progress, &cancel).unwrap_err();
        assert!(matches!(e.downcast_ref::<BackupError>(), Some(BackupError::Cancelled)));
        assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
    }

    #[test]
    fn retention_prunes_oldest_after_a_verified_new_one() {
        let d = TempDir::new().unwrap();
        let (db, _) = make(d.path(), false);
        let out = d.path().join("out");
        fs::create_dir_all(&out).unwrap();
        // a file of another notebook and a stray file are never touched
        let other = BackupSource { notebook_id: "other", ..src(&db, None) };
        let other_path = create_backup(&other, &out, 5, "o", &none, &AtomicBool::new(false)).unwrap().path;
        fs::write(out.join("notas.txt"), b"x").unwrap();
        let mut made = Vec::new();
        for i in 0..4 {
            made.push(create_backup(&src(&db, None), &out, 100 + i, &format!("s{i}"), &none, &AtomicBool::new(false)).unwrap().path);
            prune_backups(&out, "nb-1", 3).unwrap();
        }
        let left: Vec<PathBuf> = list_backups(&out, Some("nb-1")).into_iter().map(|b| b.path).collect();
        assert_eq!(left, vec![made[3].clone(), made[2].clone(), made[1].clone()]);
        assert!(other_path.exists() && out.join("notas.txt").exists());
        // a backup that fails (folder gone) never prunes: the caller only prunes after success
        assert!(create_backup(&src(&db, None), &out.join("gone"), 1, "z", &none, &AtomicBool::new(false)).is_err());
        assert_eq!(list_backups(&out, Some("nb-1")).len(), 3);
    }

    #[test]
    fn file_names_are_valid_everywhere() {
        assert_eq!(backup_file_name("a/b\\c:d*e?\"f<g>h|", "2026-12-10 14-30-00"), "a_b_c_d_e__f_g_h_ 2026-12-10 14-30-00.foliobackup");
        assert_eq!(safe_file_stem(" ..."), "Libreta");
        assert_eq!(safe_file_stem("Notas. "), "Notas");
        assert!(blob_of_entry(&entry_for_blob(&"ab".repeat(32))).is_some());
        assert!(blob_of_entry("attachments/../../x").is_none());
    }
}
