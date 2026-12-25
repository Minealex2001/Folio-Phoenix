//! Backups of the server's data folder: the database and the sealed files.
//!
//! **`server-setup.key` is NOT in a backup**, on purpose (`setup_key.rs`): a copy of the database and
//! that key together let someone test passwords offline. Keep the key elsewhere and put it back by hand
//! (or pass `--setup-key`) after [`restore`]; a server started without it makes a new one, and every
//! password registration is then lost.
//!
//! Layout of the backup folder:
//!
//! - `files/<snap|blob|hist|copy>/<first 2 hex>/<sha256>`: the sealed files, shared by all backups.
//! - `<id>/folio-cloud.db` and `<id>/manifest.json`: one backup. `id` is the UTC time,
//!   `YYYYMMDD-HHMMSS`, with `-2`, `-3`… if taken.
//! - `.partial-<uuid>/`: a backup being made or removed; never listed.
//!
//! Shared files are **named by content, not by key**. A `blob/<notebook>/<id>` key can get other bytes:
//! `put_blob` writes the file before the row, so after a cut between the two the next upload (sealed
//! again, other bytes) overwrites it; and after restoring an older backup, a device uploads again what
//! that backup lacked. A file named by key would then keep the old bytes for the new backup, or break
//! the older ones.
//!
//! Everything that writes holds a lock file, so two processes (the server and a command) do not prune
//! what the other is copying.

use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

const DB_FILE: &str = "folio-cloud.db";
const MANIFEST: &str = "manifest.json";
const MANIFEST_TMP: &str = "manifest.json.tmp";
const FILES: &str = "files";
const PARTIAL: &str = ".partial-";
const LOCK: &str = ".lock";
const FORMAT: u32 = 1;
/// How many times the database is photographed again because a file it names was gone when copying.
const TRIES: usize = 5;

pub struct Backups {
    dir: PathBuf,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BackupInfo {
    pub id: String,
    pub at_ms: i64,
    pub bytes: u64,
    pub checked: bool,
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: u32,
    at_ms: i64,
    schema: i64,
    db_size: u64,
    db_sha256: String,
    checked: bool,
    files: Vec<Entry>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Entry {
    key: String,
    size: u64,
    sha256: String,
}

impl Manifest {
    fn info(&self, id: &str) -> BackupInfo {
        let bytes = self.files.iter().fold(self.db_size, |n, f| n.saturating_add(f.size));
        BackupInfo { id: id.to_owned(), at_ms: self.at_ms, bytes, checked: self.checked }
    }
}

impl Backups {
    pub fn new(dir: PathBuf) -> Result<Backups> {
        fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        Ok(Backups { dir })
    }

    /// A new backup, already checked. `db_file`: the `folio-cloud.db` the server is using; `blobs_root`:
    /// `<data>/blobs`. `progress`: 0..=1. The server keeps running.
    pub fn make(&self, db_file: &Path, blobs_root: &Path, progress: &dyn Fn(f32)) -> Result<BackupInfo> {
        let started = Instant::now();
        let _lock = lock(&self.dir)?;
        self.clean_partials()?;
        let partial = self.dir.join(format!("{PARTIAL}{}", Uuid::new_v4().simple()));
        fs::create_dir(&partial)?;
        let reported = Cell::new(0.0f32);
        // A second try must not move the bar back.
        let report = |p: f32| {
            reported.set(reported.get().max(p.min(1.0)));
            progress(reported.get());
        };
        let made = self.fill(&partial, db_file, blobs_root, &report).and_then(|m| self.publish(&partial, m));
        match &made {
            Ok(info) => {
                report(1.0);
                folio_log::info("backups: made", &[("id", folio_log::text(&info.id)), ("bytes", (info.bytes as i64).into()), ("ms", folio_log::since(started))]);
            }
            Err(e) => {
                folio_log::warn("backups: failed", &[("error", folio_log::err(e)), ("ms", folio_log::since(started))]);
                if let Err(e) = remove_backup_dir(&partial) {
                    folio_log::warn("backups: leftover not removed", &[("error", folio_log::err(&e))]);
                }
            }
        }
        made
    }

    fn fill(&self, partial: &Path, db_file: &Path, blobs_root: &Path, progress: &dyn Fn(f32)) -> Result<Manifest> {
        let copy = partial.join(DB_FILE);
        for attempt in 1..=TRIES {
            remove_if_there(&copy)?;
            snapshot_db(db_file, &copy)?;
            progress(0.1);
            let (schema, wanted) = read_db(&copy)?;
            let total: u64 = wanted.iter().map(|w| w.1).sum();
            let (mut done, mut files, mut gone) = (0u64, Vec::with_capacity(wanted.len()), 0usize);
            for (key, size) in wanted {
                match self.keep_file(partial, blobs_root, &key, size)? {
                    Some(entry) => files.push(entry),
                    None => gone += 1,
                }
                done += size;
                progress(0.1 + 0.7 * (done as f32 / total.max(1) as f32));
                // The photo is stale: take another one now.
                if gone > 0 {
                    break;
                }
            }
            if gone == 0 {
                let (db_size, db_sha256) = hash_file(&copy)?;
                let m = Manifest { format: FORMAT, at_ms: folio_log::now_ms(), schema, db_size, db_sha256, checked: true, files };
                self.verify(partial, &m, &|p| progress(0.8 + 0.2 * p)).context("checking the new backup")?;
                return Ok(m);
            }
            folio_log::info("backups: a file was gone, copying again", &[("attempt", (attempt as i64).into())]);
            std::thread::sleep(Duration::from_millis(50 * attempt as u64));
        }
        bail!("a file the database names is missing or has another size")
    }

    /// Put the file of `key` among the shared ones. `None`: it is not there as the database says.
    fn keep_file(&self, partial: &Path, blobs_root: &Path, key: &str, size: u64) -> Result<Option<Entry>> {
        let source = key_path(blobs_root, key)?;
        let Some((len, sha256)) = hash_if_there(&source)? else { return Ok(None) };
        if len != size {
            return Ok(None);
        }
        let entry = Entry { key: key.to_owned(), size, sha256 };
        let target = self.shared(&entry)?;
        // There already, and whole: nothing to write. A damaged one is written again.
        if hash_if_there(&target)?.is_some_and(|(n, h)| n == size && h == entry.sha256) {
            return Ok(Some(entry));
        }
        let tmp = partial.join(format!("tmp-{}", Uuid::new_v4().simple()));
        let Some((len, sha256)) = copy_new(&source, &tmp)? else { return Ok(None) };
        if len != size {
            fs::remove_file(&tmp)?;
            return Ok(None);
        }
        let entry = Entry { sha256, ..entry };
        let target = self.shared(&entry)?;
        let parent = target.parent().context("no parent")?;
        fs::create_dir_all(parent)?;
        fs::rename(&tmp, &target).with_context(|| format!("writing {}", target.display()))?;
        for dir in parent.ancestors().take_while(|d| d.starts_with(&self.dir)) {
            sync_dir(dir)?;
        }
        Ok(Some(entry))
    }

    /// Give the finished folder its id.
    fn publish(&self, partial: &Path, m: Manifest) -> Result<BackupInfo> {
        write_manifest(partial, &m)?;
        let base = stamp(m.at_ms);
        let mut id = base.clone();
        let mut n = 1;
        // The lock is held: nothing else takes the name between the look and the rename.
        while self.dir.join(&id).exists() {
            n += 1;
            id = format!("{base}-{n}");
        }
        fs::rename(partial, self.dir.join(&id))?;
        sync_dir(&self.dir)?;
        Ok(m.info(&id))
    }

    /// Newest first.
    pub fn list(&self) -> Result<Vec<BackupInfo>> {
        Ok(self.scan()?.0.into_iter().map(|(id, m)| m.info(&id)).collect())
    }

    /// The readable backups, newest first, and whether there is one that cannot be read.
    fn scan(&self) -> Result<(Vec<(String, Manifest)>, bool)> {
        let mut found = Vec::new();
        let mut unreadable = false;
        for e in fs::read_dir(&self.dir).with_context(|| format!("reading {}", self.dir.display()))? {
            let e = e?;
            let Some(id) = e.file_name().to_str().filter(|n| valid_id(n)).map(str::to_owned) else { continue };
            if !e.file_type()?.is_dir() {
                continue;
            }
            match read_manifest(&e.path()) {
                Ok(m) => found.push((id, m)),
                Err(err) => {
                    folio_log::warn("backups: unreadable backup", &[("id", folio_log::text(&id)), ("error", folio_log::err(&err))]);
                    unreadable = true;
                }
            }
        }
        found.sort_by(|a, b| (b.1.at_ms, b.0.len(), &b.0).cmp(&(a.1.at_ms, a.0.len(), &a.0)));
        Ok((found, unreadable))
    }

    /// Read the whole backup again; the result is remembered. `Err`: there is no such backup.
    pub fn check(&self, id: &str) -> Result<bool> {
        if !valid_id(id) {
            bail!("invalid backup id");
        }
        let _lock = lock(&self.dir)?;
        self.check_locked(id)
    }

    fn check_locked(&self, id: &str) -> Result<bool> {
        let dir = self.dir.join(id);
        if !dir.is_dir() {
            bail!("no such backup");
        }
        let started = Instant::now();
        let mut m = match read_manifest(&dir) {
            Ok(m) => m,
            Err(e) => {
                folio_log::warn("backups: check failed", &[("id", folio_log::text(id)), ("error", folio_log::err(&e))]);
                return Ok(false);
            }
        };
        let ok = match self.verify(&dir, &m, &|_| {}) {
            Ok(()) => true,
            Err(e) => {
                folio_log::warn("backups: check failed", &[("id", folio_log::text(id)), ("error", folio_log::err(&e))]);
                false
            }
        };
        if ok != m.checked {
            m.checked = ok;
            // A read-only medium can still be checked and restored from.
            if let Err(e) = write_manifest(&dir, &m) {
                folio_log::warn("backups: check result not saved", &[("error", folio_log::err(&e))]);
            }
        }
        if ok {
            folio_log::info("backups: checked", &[("id", folio_log::text(id)), ("ms", folio_log::since(started))]);
        }
        Ok(ok)
    }

    /// The database is the one written, it is sound, and every file it names is there, whole.
    fn verify(&self, dir: &Path, m: &Manifest, progress: &dyn Fn(f32)) -> Result<()> {
        let db = dir.join(DB_FILE);
        let (size, sha256) = hash_file(&db)?;
        if size != m.db_size || sha256 != m.db_sha256 {
            bail!("the database copy changed");
        }
        let (_, wanted) = read_db(&db)?;
        let listed: BTreeMap<&str, u64> = m.files.iter().map(|f| (f.key.as_str(), f.size)).collect();
        if wanted.iter().any(|(key, size)| listed.get(key.as_str()) != Some(size)) {
            bail!("the database names a file the backup does not have");
        }
        for (i, f) in m.files.iter().enumerate() {
            if !hash_if_there(&self.shared(f)?)?.is_some_and(|(n, h)| n == f.size && h == f.sha256) {
                bail!("a file is missing or damaged");
            }
            progress((i + 1) as f32 / m.files.len() as f32);
        }
        Ok(())
    }

    /// Keep the `keep` newest (and the newest that checked well, however old), delete the rest and the
    /// shared files nobody uses any more. Returns how many backups were deleted.
    pub fn prune(&self, keep: usize) -> Result<usize> {
        let _lock = lock(&self.dir)?;
        self.clean_partials()?;
        let (all, _) = self.scan()?;
        let good = all.iter().position(|(_, m)| m.checked);
        let mut deleted = 0;
        for (i, (id, _)) in all.iter().enumerate() {
            if i < keep || Some(i) == good {
                continue;
            }
            let partial = self.dir.join(format!("{PARTIAL}{}", Uuid::new_v4().simple()));
            fs::rename(self.dir.join(id), &partial).with_context(|| format!("removing backup {id}"))?;
            deleted += 1;
            if let Err(e) = remove_backup_dir(&partial) {
                folio_log::warn("backups: leftover not removed", &[("error", folio_log::err(&e))]);
            }
        }
        let (left, unreadable) = self.scan()?;
        // What an unreadable backup uses is unknown: keep every shared file.
        if !unreadable {
            let used: HashSet<&str> = left.iter().flat_map(|(_, m)| m.files.iter().map(|f| f.sha256.as_str())).collect();
            for kind in ["snap", "blob"] {
                remove_unused(&self.dir.join(FILES).join(kind), &used)?;
            }
        }
        folio_log::info("backups: pruned", &[("deleted", (deleted as i64).into()), ("kept", (left.len() as i64).into())]);
        Ok(deleted)
    }

    fn shared(&self, e: &Entry) -> Result<PathBuf> {
        let kind = key_kind(&e.key)?;
        if !is_sha256(&e.sha256) {
            bail!("invalid hash in the manifest");
        }
        Ok(self.dir.join(FILES).join(kind).join(&e.sha256[..2]).join(&e.sha256))
    }

    /// Folders left by a backup or a removal that was cut short (only with the lock held).
    fn clean_partials(&self) -> Result<()> {
        for e in fs::read_dir(&self.dir)? {
            let e = e?;
            if e.file_name().to_str().is_some_and(|n| n.starts_with(PARTIAL))
                && e.file_type()?.is_dir()
                && let Err(err) = remove_backup_dir(&e.path())
            {
                folio_log::warn("backups: leftover not removed", &[("error", folio_log::err(&err))]);
            }
        }
        Ok(())
    }
}

/// Restore into a new or empty data folder (a `logs` folder does not count), never over data.
/// `None`: the newest backup that checked well. The backup is checked again before anything is written.
/// `server-setup.key` is not in it: see the module comment.
pub fn restore(backup_dir: &Path, id: Option<&str>, data_dir: &Path) -> Result<BackupInfo> {
    if id.is_some_and(|id| !valid_id(id)) {
        bail!("invalid backup id");
    }
    if !backup_dir.is_dir() {
        bail!("no backup folder at {}", backup_dir.display());
    }
    match fs::read_dir(data_dir) {
        Ok(entries) => {
            for e in entries {
                if e?.file_name() != "logs" {
                    bail!("{} is not empty: restore only into a new or empty folder", data_dir.display());
                }
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("reading {}", data_dir.display())),
    }
    let backups = Backups { dir: backup_dir.to_path_buf() };
    // Read-only media have no lock to take, and nothing prunes them.
    let _lock = lock(backup_dir).ok();
    let id = match id {
        Some(id) => id.to_owned(),
        None => backups.list()?.into_iter().find(|b| b.checked).context("there is no checked backup")?.id,
    };
    if !backups.check_locked(&id)? {
        bail!("backup {id} is damaged");
    }
    let dir = backup_dir.join(&id);
    let m = read_manifest(&dir)?;
    fs::create_dir_all(data_dir).with_context(|| format!("creating {}", data_dir.display()))?;
    if let Err(e) = write_data(&backups, &dir, &m, data_dir) {
        // The folder had no data: leave it that way, so that it can be tried again.
        let _ = fs::remove_dir_all(data_dir.join("blobs"));
        let _ = fs::remove_file(data_dir.join(format!("{DB_FILE}.tmp")));
        let _ = fs::remove_file(data_dir.join(DB_FILE));
        return Err(e);
    }
    folio_log::warn("backups: restored; server-setup.key is not in the backup, put back the server's own before starting it", &[("id", folio_log::text(&id))]);
    Ok(BackupInfo { checked: true, ..m.info(&id) })
}

fn write_data(backups: &Backups, backup: &Path, m: &Manifest, data_dir: &Path) -> Result<()> {
    let blobs = data_dir.join("blobs");
    fs::create_dir_all(&blobs)?;
    let mut dirs = HashSet::new();
    for f in &m.files {
        let target = key_path(&blobs, &f.key)?;
        let parent = target.parent().context("no parent")?;
        fs::create_dir_all(parent)?;
        if copy_new(&backups.shared(f)?, &target)? != Some((f.size, f.sha256.clone())) {
            bail!("a file changed while restoring");
        }
        dirs.extend(parent.ancestors().take_while(|d| d.starts_with(data_dir)).map(Path::to_path_buf));
    }
    for d in &dirs {
        sync_dir(d)?;
    }
    // The database last: without it the folder is not a server's yet.
    let tmp = data_dir.join(format!("{DB_FILE}.tmp"));
    if copy_new(&backup.join(DB_FILE), &tmp)? != Some((m.db_size, m.db_sha256.clone())) {
        bail!("the database changed while restoring");
    }
    fs::rename(&tmp, data_dir.join(DB_FILE))?;
    sync_dir(data_dir)
}

/// A consistent copy of a database in use, through a read-only connection of its own (WAL: the server's
/// writes go on).
fn snapshot_db(from: &Path, to: &Path) -> Result<()> {
    let conn = Connection::open_with_flags(from, OpenFlags::SQLITE_OPEN_READ_ONLY).with_context(|| format!("opening {}", from.display()))?;
    conn.busy_timeout(Duration::from_secs(30))?;
    conn.execute("VACUUM INTO ?1", [to.to_str().context("the backup folder's path is not UTF-8")?]).context("copying the database")?;
    File::options().write(true).open(to)?.sync_all()?;
    Ok(())
}

/// The schema version of a database copy and the files it names (snapshots first: they are the ones
/// that get replaced). Fails if the database is not sound.
fn read_db(db: &Path) -> Result<(i64, Vec<(String, u64)>)> {
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let sound: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if sound != "ok" {
        bail!("integrity check failed: {sound}");
    }
    let schema: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let mut files = Vec::new();
    let mut from = vec!["SELECT blob_id, bytes FROM snapshots ORDER BY blob_id", "SELECT 'blob/' || notebook_id || '/' || blob_id, bytes FROM blobs ORDER BY 1"];
    if schema >= 10 {
        from.push("SELECT 'hist/' || notebook_id || '/' || id, bytes FROM versions WHERE about IS NOT NULL ORDER BY 1");
        // One still coming is not worth keeping: its device sends it again.
        from.push("SELECT 'copy/' || b.account_id || '/' || b.id || '/' || p.n, p.bytes FROM backup_pieces p JOIN backups b ON b.id = p.backup_id WHERE b.at IS NOT NULL ORDER BY 1");
    }
    if schema >= 14 {
        from.push("SELECT 'page/' || p.account_id || '/' || p.id || '/' || p.rev || '/' || j.key, json_extract(j.value, '$[0]') FROM pages p, json_each(p.files) j ORDER BY p.id, j.key");
    }
    for sql in from {
        let mut st = conn.prepare(sql)?;
        for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64)))? {
            files.push(row?);
        }
    }
    Ok((schema, files))
}

/// The first part (`snap`, `blob`, `hist`, `copy` or `page`), for a key that is safe as a path (the rule of `DiskBlobStore`).
fn key_kind(key: &str) -> Result<&'static str> {
    let safe = key.split('/').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
    match key.split_once('/') {
        Some(("snap", _)) if safe => Ok("snap"),
        Some(("blob", _)) if safe => Ok("blob"),
        Some(("hist", _)) if safe => Ok("hist"),
        Some(("copy", _)) if safe => Ok("copy"),
        Some(("page", _)) if safe => Ok("page"),
        _ => Err(anyhow!("invalid blob key")),
    }
}

fn key_path(root: &Path, key: &str) -> Result<PathBuf> {
    key_kind(key)?;
    Ok(key.split('/').fold(root.to_path_buf(), |p, part| p.join(part)))
}

/// `YYYYMMDD-HHMMSS`, maybe with `-<n>`: nothing that could be a path.
fn valid_id(id: &str) -> bool {
    let digits = |s: &str, n: std::ops::RangeInclusive<usize>| n.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    let mut parts = id.split('-');
    let (date, time, n) = (parts.next(), parts.next(), parts.next());
    date.is_some_and(|d| digits(d, 8..=8)) && time.is_some_and(|t| digits(t, 6..=6)) && n.is_none_or(|n| digits(n, 1..=6)) && parts.next().is_none()
}

fn stamp(at_ms: i64) -> String {
    let s = folio_log::utc_stamp(at_ms);
    format!("{}{}{}-{}{}{}", &s[0..4], &s[5..7], &s[8..10], &s[11..13], &s[14..16], &s[17..19])
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Copy `from` through `to`, returning length and SHA-256 of what went through.
fn pump(mut from: impl Read, mut to: impl Write) -> io::Result<(u64, String)> {
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut len = 0u64;
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        hash.update(&buf[..n]);
        to.write_all(&buf[..n])?;
        len += n as u64;
    }
    Ok((len, hash.finalize().iter().map(|b| format!("{b:02x}")).collect()))
}

fn hash_file(path: &Path) -> Result<(u64, String)> {
    hash_if_there(path)?.with_context(|| format!("{} is missing", path.display()))
}

fn hash_if_there(path: &Path) -> Result<Option<(u64, String)>> {
    match File::open(path) {
        Ok(f) => Ok(Some(pump(f, io::sink()).with_context(|| format!("reading {}", path.display()))?)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

/// Copy into a file that does not exist yet, synced. `None`: there is no source.
fn copy_new(from: &Path, to: &Path) -> Result<Option<(u64, String)>> {
    let source = match File::open(from) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("reading {}", from.display())),
    };
    let mut dest = File::options().write(true).create_new(true).open(to).with_context(|| format!("creating {}", to.display()))?;
    let got = pump(source, &mut dest).with_context(|| format!("writing {}", to.display()))?;
    dest.sync_all()?;
    Ok(Some(got))
}

/// Make a rename last through a power cut. Only Unix lets a folder be opened for it.
fn sync_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

fn lock(dir: &Path) -> Result<File> {
    let f = File::options().create(true).truncate(false).write(true).open(dir.join(LOCK)).context("opening the backup lock")?;
    f.lock().context("locking the backup folder")?;
    Ok(f)
}

fn read_manifest(dir: &Path) -> Result<Manifest> {
    let m: Manifest = serde_json::from_slice(&fs::read(dir.join(MANIFEST)).context("reading the manifest")?).context("parsing the manifest")?;
    if m.format != FORMAT {
        bail!("unknown backup format {}", m.format);
    }
    Ok(m)
}

fn write_manifest(dir: &Path, m: &Manifest) -> Result<()> {
    let tmp = dir.join(MANIFEST_TMP);
    let mut f = File::create(&tmp)?;
    f.write_all(&serde_json::to_vec(m)?)?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, dir.join(MANIFEST))?;
    sync_dir(dir)
}

fn remove_if_there(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Remove what a backup folder of ours holds, then the folder: with something else in it, it stays.
fn remove_backup_dir(dir: &Path) -> io::Result<()> {
    for e in fs::read_dir(dir)? {
        let e = e?;
        let name = e.file_name();
        let Some(name) = name.to_str() else { continue };
        if name == MANIFEST || name == MANIFEST_TMP || name == DB_FILE || name == format!("{DB_FILE}-journal") || name.starts_with("tmp-") {
            remove_if_there(&e.path())?;
        }
    }
    fs::remove_dir(dir)
}

/// Delete the shared files under `kind` that no backup uses. Only names we give are touched.
fn remove_unused(kind: &Path, used: &HashSet<&str>) -> Result<()> {
    let folders = match fs::read_dir(kind) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    for folder in folders {
        let folder = folder?;
        if !folder.file_type()?.is_dir() {
            continue;
        }
        for file in fs::read_dir(folder.path())? {
            let file = file?;
            let name = file.file_name();
            let Some(name) = name.to_str() else { continue };
            if is_sha256(name) && folder.file_name().to_str() == Some(&name[..2]) && !used.contains(name) && file.file_type()?.is_file() {
                remove_if_there(&file.path())?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Db;
    use crate::blob::{BlobStore, DiskBlobStore};
    use rusqlite::params;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct Server {
        dir: tempfile::TempDir,
        db: Db,
        blobs: DiskBlobStore,
        nb: Uuid,
    }

    impl Server {
        fn new() -> Server {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir(dir.path().join("data")).unwrap();
            let db = Db::open(&dir.path().join("data").join(DB_FILE)).unwrap();
            let blobs = DiskBlobStore::new(dir.path().join("data/blobs")).unwrap();
            let nb = Uuid::new_v4();
            db.conn().execute("INSERT INTO notebooks(id, owner_id, epoch, created_at, roster, roster_version) VALUES (?1, 'someone', 1, 0, x'00', 1)", [nb.to_string()]).unwrap();
            Server { dir, db, blobs, nb }
        }

        fn data(&self) -> PathBuf {
            self.dir.path().join("data")
        }

        fn backups(&self) -> Backups {
            Backups::new(self.dir.path().join("backups")).unwrap()
        }

        fn make(&self, b: &Backups) -> BackupInfo {
            b.make(&self.data().join(DB_FILE), &self.data().join("blobs"), &|_| {}).unwrap()
        }

        fn blob(&mut self, id: &str, bytes: &[u8]) -> String {
            let key = format!("blob/{}/{id}", self.nb);
            self.blobs.put(&key, bytes).unwrap();
            self.db.put_blob(self.nb, id, bytes.len() as u64).unwrap();
            key
        }

        fn snap(&mut self, name: &str, bytes: &[u8]) {
            let key = format!("snap/{}/{name}", self.nb);
            self.blobs.put(&key, bytes).unwrap();
            if let Some(old) = self.db.put_snapshot(self.nb, "whole", 1, &key, bytes.len() as u64).unwrap() {
                self.blobs.delete(&old).unwrap();
            }
        }
    }

    /// Every file under `root`, by relative path.
    fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut out = BTreeMap::new();
        let mut todo = vec![root.to_path_buf()];
        while let Some(d) = todo.pop() {
            for e in fs::read_dir(d).into_iter().flatten().flatten() {
                if e.path().is_dir() {
                    todo.push(e.path());
                } else {
                    out.insert(e.path().strip_prefix(root).unwrap().to_path_buf(), fs::read(e.path()).unwrap());
                }
            }
        }
        out
    }

    fn rows(db: &Path) -> Vec<(String, u64)> {
        read_db(db).unwrap().1
    }

    #[test]
    fn make_then_restore_gives_the_same_data() {
        let mut s = Server::new();
        s.blob("aa", b"one");
        s.snap("s1", b"snapshot");
        let b = s.backups();
        let seen = std::cell::RefCell::new(Vec::new());
        let info = b.make(&s.data().join(DB_FILE), &s.data().join("blobs"), &|p| seen.borrow_mut().push(p)).unwrap();
        assert!(info.checked);
        assert!(valid_id(&info.id), "{}", info.id);
        assert_eq!(b.list().unwrap(), vec![info.clone()]);
        let seen = seen.into_inner();
        assert!(seen.windows(2).all(|w| w[0] <= w[1]) && seen.last() == Some(&1.0), "{seen:?}");

        let to = s.dir.path().join("restored");
        fs::create_dir_all(to.join("logs")).unwrap();
        let got = restore(&s.dir.path().join("backups"), None, &to).unwrap();
        assert_eq!(got, info);
        assert_eq!(rows(&to.join(DB_FILE)), rows(&s.data().join(DB_FILE)));
        let mut want = tree(&s.data().join("blobs"));
        want.retain(|p, _| !p.starts_with(".tmp"));
        assert_eq!(tree(&to.join("blobs")), want);
        assert!(!to.join("server-setup.key").exists());
        // A server that is not running (no WAL files beside its database) is copied too.
        assert!(!to.join(format!("{DB_FILE}-wal")).exists());
        let again = Backups::new(s.dir.path().join("again")).unwrap().make(&to.join(DB_FILE), &to.join("blobs"), &|_| {}).unwrap();
        assert!(again.checked);
        assert!(Db::open(&to.join(DB_FILE)).unwrap().has_blob(s.nb, "aa").unwrap());
    }

    #[test]
    fn second_backup_does_not_repeat_files_and_keeps_a_rewritten_key_apart() {
        let mut s = Server::new();
        let key = s.blob("aa", b"one");
        let b = s.backups();
        let first = s.make(&b);
        let shared = s.dir.path().join("backups").join(FILES);
        let before = tree(&shared);
        let second = s.make(&b);
        assert_ne!(first.id, second.id);
        assert_eq!(tree(&shared), before);
        assert_eq!(b.list().unwrap()[0].id, second.id);
        // The same key with other bytes (module comment): the older backups keep theirs.
        s.blobs.put(&key, b"two").unwrap();
        let third = s.make(&b);
        assert_eq!(tree(&shared).len(), 2);
        for id in [&first.id, &second.id, &third.id] {
            assert!(b.check(id).unwrap());
        }
    }

    #[test]
    fn prune_keeps_what_is_used_the_last_good_one_and_strangers() {
        let mut s = Server::new();
        s.blob("aa", b"kept");
        s.snap("s1", b"old snapshot");
        let b = s.backups();
        let first = s.make(&b);
        s.snap("s2", b"new snapshot");
        let second = s.make(&b);
        s.snap("s3", b"newest snapshot");
        let third = s.make(&b);
        let root = s.dir.path().join("backups");
        let stranger = root.join(FILES).join("blob/notes.txt");
        fs::write(&stranger, b"mine").unwrap();
        fs::create_dir(root.join("something")).unwrap();

        assert_eq!(b.prune(2).unwrap(), 1);
        assert!(!root.join(&first.id).exists());
        assert!(b.check(&second.id).unwrap() && b.check(&third.id).unwrap());
        // "kept", "new snapshot", "newest snapshot" and the stranger.
        assert_eq!(tree(&root.join(FILES)).len(), 4);

        // The newest is damaged: the older good one stays, even with keep = 1.
        fs::write(root.join(&third.id).join(DB_FILE), b"rubbish").unwrap();
        assert!(!b.check(&third.id).unwrap());
        assert_eq!(b.prune(1).unwrap(), 0);
        assert_eq!(b.prune(0).unwrap(), 1);
        assert_eq!(b.list().unwrap().iter().map(|i| i.id.clone()).collect::<Vec<_>>(), vec![second.id]);
        assert!(stranger.exists() && root.join("something").exists());
    }

    #[test]
    fn a_damaged_or_missing_shared_file_fails_the_check_and_a_new_backup_repairs_it() {
        let mut s = Server::new();
        s.blob("aa", b"one");
        let b = s.backups();
        let first = s.make(&b);
        let shared = s.dir.path().join("backups").join(FILES);
        let file = shared.join(tree(&shared).keys().next().unwrap());

        fs::write(&file, b"onE").unwrap();
        assert!(!b.check(&first.id).unwrap());
        assert!(!b.list().unwrap()[0].checked);
        let to = s.dir.path().join("restored");
        assert!(restore(&s.dir.path().join("backups"), Some(&first.id), &to).is_err());
        assert!(restore(&s.dir.path().join("backups"), None, &to).is_err());
        assert!(!to.exists());

        s.make(&b);
        assert!(b.check(&first.id).unwrap());
        fs::remove_file(&file).unwrap();
        assert!(!b.check(&first.id).unwrap());
    }

    #[test]
    fn a_file_replaced_midway_makes_another_photo() {
        let mut s = Server::new();
        s.snap("s1", b"first");
        let b = s.backups();
        let done = Cell::new(false);
        let other = std::cell::RefCell::new(&mut s);
        let (db, blobs) = (other.borrow().data().join(DB_FILE), other.borrow().data().join("blobs"));
        let info = b
            .make(&db, &blobs, &|_| {
                // Right after the first photo, before any file is copied.
                if !done.replace(true) {
                    other.borrow_mut().snap("s2", b"second!");
                }
            })
            .unwrap();
        assert!(info.checked);
        let copied = rows(&s.dir.path().join("backups").join(&info.id).join(DB_FILE));
        assert!(copied.len() == 1 && copied[0].0.ends_with("/s2"), "{copied:?}");
    }

    #[test]
    fn a_file_missing_for_good_is_an_error_and_leaves_nothing() {
        let mut s = Server::new();
        let key = s.blob("aa", b"one");
        s.blobs.delete(&key).unwrap();
        let b = s.backups();
        assert!(b.make(&s.data().join(DB_FILE), &s.data().join("blobs"), &|_| {}).is_err());
        assert!(b.list().unwrap().is_empty());
        let left: Vec<_> = fs::read_dir(&b.dir).unwrap().map(|e| e.unwrap().file_name()).filter(|n| n != LOCK && n != FILES).collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn a_half_made_backup_is_not_listed_and_is_cleaned() {
        let s = Server::new();
        let b = s.backups();
        let partial = b.dir.join(format!("{PARTIAL}cut"));
        fs::create_dir(&partial).unwrap();
        fs::write(partial.join(DB_FILE), b"half").unwrap();
        fs::write(partial.join("tmp-1"), b"half").unwrap();
        assert!(b.list().unwrap().is_empty());
        s.make(&b);
        assert!(!partial.exists());
        assert_eq!(b.list().unwrap().len(), 1);
    }

    #[test]
    fn ids_from_outside_are_not_paths() {
        let s = Server::new();
        let b = s.backups();
        for bad in ["..", "../x", "20260101-000000/..", "a\\b", "", "20260101-000000-", "20260101-000000-1-1"] {
            assert!(b.check(bad).is_err(), "{bad}");
            assert!(restore(&b.dir, Some(bad), &s.dir.path().join("to")).is_err(), "{bad}");
        }
        assert!(valid_id("20261222-101112") && valid_id("20261222-101112-2"));
        assert_eq!(stamp(0), "19700101-000000");
        for bad in ["../x", "blob/../x", "other/x", "blob", "blob//x"] {
            assert!(key_path(&b.dir, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn restore_refuses_a_folder_with_data() {
        let s = Server::new();
        let b = s.backups();
        s.make(&b);
        assert!(restore(&b.dir, None, &s.data()).is_err());
        let to = s.dir.path().join("to");
        fs::create_dir(&to).unwrap();
        fs::write(to.join("anything"), b"x").unwrap();
        assert!(restore(&b.dir, None, &to).is_err());
        assert_eq!(tree(&to).len(), 1);
    }

    #[test]
    fn copies_while_another_thread_writes() {
        let mut s = Server::new();
        s.blob("first", b"x");
        let b = s.backups();
        let (db, blobs) = (s.data().join(DB_FILE), s.data().join("blobs"));
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let writer = scope.spawn(|| {
                let mut i = 0;
                while !stop.load(Ordering::Relaxed) {
                    s.blob(&format!("b{i}"), format!("content {i}").as_bytes());
                    s.db.conn().execute("INSERT INTO batches VALUES (?1, ?2, 'd', 1, ?2, 0, x'00')", params![s.nb.to_string(), i]).unwrap();
                    i += 1;
                    std::thread::sleep(Duration::from_millis(2));
                }
            });
            for _ in 0..4 {
                let info = b.make(&db, &blobs, &|_| {}).unwrap();
                assert!(b.check(&info.id).unwrap());
            }
            stop.store(true, Ordering::Relaxed);
            writer.join().unwrap();
        });
    }
}
