//! Encrypted notebooks: opening, creating, slot management and in-place
//! conversion. The design and primitives are documented in [`crate::crypto`].
//!
//! # On-disk layout of an encrypted notebook
//!
//! ```text
//! <nb>.folio                 SQLCipher database (random-looking from byte 0)
//! <nb>.folio-wal / -shm      SQLCipher-encrypted WAL frames (shm holds no content)
//! <nb>.folio.keys            header: slots wrapping the data key (plaintext, authenticated)
//! <nb>.folio.keys.bak        previous header
//! <nb>.folio.attachments/ab/cd/<sha256 of plaintext>    encrypted blob ("FAT1" + chunks)
//! <nb>.folio.attempts        optional: failed-unlock counter (crypto::LockoutStore)
//! ```
//!
//! # Converting in place (encrypt / decrypt) and crash safety
//!
//! ```text
//! 1  marker <nb>.folio.convert = {"op", "state":"prepare"}      (fsynced)
//! 2  build the new copies NEXT to the old ones:
//!      <nb>.folio.enc.tmp / .dec.tmp, <nb>.folio.attachments.enc.tmp / .dec.tmp,
//!      <nb>.folio.keys.pending                                  (old notebook untouched)
//! 3  verify the copies: integrity_check, row count of every table, every attachment
//!    decrypted/re-hashed against its source
//! 4  marker state -> "commit"                                  (atomic rename: THE commit point)
//! 5  swap, each step idempotent: db -> .old, copy -> db, attachments likewise, keys.pending -> keys
//! 6  remove .old (plaintext is overwritten first), remove marker
//! ```
//!
//! Every `open`/`create` first calls [`recover_conversion`]: a marker in state
//! `prepare` is rolled back (temporary copies removed), one in state `commit` is
//! rolled forward (the remaining swap steps are repeated). So a crash at any
//! point leaves a notebook that opens, either as it was or fully converted.
//! Only files that are blobs (64 hex characters) are carried over from the
//! attachments directory; staging leftovers (`.tmp`) are dropped.

use crate::roles::Action;
use std::ffi::{c_int, c_void};
use crate::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::attachments::{attachments_dir_for, blob_path, valid_hash, walk_files};
use crate::crypto::{
    self, CryptoError, DecryptReader, Dek, Header, KdfParams, NotebookKind, RecoveryKey, SlotInfo, SlotKind, header_path_for,
    read_header, write_header,
};
use crate::store::{Store, StoreOptions, now_ms};

fn sfx(p: &Path, s: &str) -> PathBuf {
    let mut o = p.as_os_str().to_owned();
    o.push(s);
    PathBuf::from(o)
}

// ------------------------------------------------------------ engine key

#[cfg(not(target_arch = "wasm32"))]
use rusqlite::ffi::sqlite3_key;
// SQLCipher's build for the web has it, its Rust declarations do not.
#[cfg(target_arch = "wasm32")]
unsafe extern "C" {
    fn sqlite3_key(db: *mut rusqlite::ffi::sqlite3, key: *const c_void, n: c_int) -> c_int;
}

/// Give SQLCipher the raw key and check that it opens the file.
pub(crate) fn apply_key(conn: &Connection, dek: &Dek) -> Result<()> {
    // SQLCipher prints "hmac check failed" lines to stderr for a wrong key; the typed error is enough.
    let _ = conn.query_row("PRAGMA cipher_log_level = NONE", [], |_| Ok(()));
    let lit = crypto::sqlcipher_key_literal(dek);
    // SAFETY: `conn.handle()` is the live connection; the buffer outlives the call
    // and SQLCipher copies what it needs.
    let rc = unsafe { sqlite3_key(conn.handle(), lit.as_ptr() as *const c_void, lit.len() as c_int) };
    if rc != rusqlite::ffi::SQLITE_OK {
        bail!("SQLCipher rejected the key (code {rc})");
    }
    let v: String = conn.query_row("PRAGMA cipher_version", [], |r| r.get(0)).unwrap_or_default();
    if v.is_empty() {
        bail!("this build of SQLite has no encryption support (cipher_version is empty)");
    }
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))
        .map_err(|e| CryptoError::DatabaseCorrupt(format!("the database does not decrypt with the unlocked key ({e})")))?;
    Ok(())
}

fn open_raw(path: &Path, dek: Option<&Dek>, create: bool) -> Result<Connection> {
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    if create {
        flags |= OpenFlags::SQLITE_OPEN_CREATE;
    }
    let conn = Connection::open_with_flags(path, flags).with_context(|| format!("opening {}", path.display()))?;
    if let Some(d) = dek {
        apply_key(&conn, d)?;
    }
    Ok(conn)
}

// ----------------------------------------------------------- detection

/// Used by the plain `open`/`create`: finish an interrupted conversion, then refuse encrypted notebooks.
pub(crate) fn guard_plain(path: &Path) -> Result<()> {
    recover_conversion(path)?;
    match crypto::detect(path) {
        NotebookKind::Encrypted => Err(CryptoError::PasswordRequired.into()),
        NotebookKind::EncryptedHeaderLost => Err(CryptoError::HeaderMissing.into()),
        _ => Ok(()),
    }
}

// ---------------------------------------------------------- conversion

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
enum Op {
    Encrypt,
    Decrypt,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
enum State {
    Prepare,
    Commit,
}

#[derive(Serialize, Deserialize)]
struct Marker {
    op: Op,
    state: State,
}

/// Error used by tests to stop a conversion dead (as a crash would) at a chosen step.
#[derive(Debug)]
pub struct InjectedFailure(pub u32);

impl std::fmt::Display for InjectedFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "injected failure at step {}", self.0)
    }
}
impl std::error::Error for InjectedFailure {}

#[derive(Default)]
struct Fault {
    at: Option<u32>,
    n: u32,
}

impl Fault {
    fn step(f: &mut Option<&mut Fault>) -> Result<()> {
        if let Some(f) = f {
            let k = f.n;
            f.n += 1;
            if f.at == Some(k) {
                return Err(InjectedFailure(k).into());
            }
        }
        Ok(())
    }
}

struct Paths {
    db: PathBuf,
    keys: PathBuf,
    keys_pending: PathBuf,
    enc_tmp: PathBuf,
    dec_tmp: PathBuf,
    db_old: PathBuf,
    att: PathBuf,
    att_enc_tmp: PathBuf,
    att_dec_tmp: PathBuf,
    att_old: PathBuf,
    marker: PathBuf,
}

impl Paths {
    fn new(db: &Path) -> Self {
        let att = attachments_dir_for(db);
        Self {
            db: db.to_path_buf(),
            keys: header_path_for(db),
            keys_pending: sfx(&header_path_for(db), ".pending"),
            enc_tmp: sfx(db, ".enc.tmp"),
            dec_tmp: sfx(db, ".dec.tmp"),
            db_old: sfx(db, ".old"),
            att_enc_tmp: sfx(&att, ".enc.tmp"),
            att_dec_tmp: sfx(&att, ".dec.tmp"),
            att_old: sfx(&att, ".old"),
            att,
            marker: sfx(db, ".convert"),
        }
    }
    fn side_files(db: &Path) -> [PathBuf; 3] {
        [sfx(db, "-wal"), sfx(db, "-shm"), sfx(db, "-journal")]
    }
}

fn write_marker(p: &Paths, m: &Marker) -> Result<()> {
    let tmp = sfx(&p.marker, ".tmp");
    let mut f = File::create(&tmp)?;
    f.write_all(&serde_json::to_vec(m)?)?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, &p.marker)?;
    Ok(())
}

fn read_marker(p: &Paths) -> Option<Marker> {
    fs::read(&p.marker).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

fn rm(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).with_context(|| format!("removing {}", path.display())),
        _ => Ok(()),
    }
}

fn mv(from: &Path, to: &Path) -> Result<()> {
    fs::rename(from, to).with_context(|| format!("renaming {} to {}", from.display(), to.display()))
}

fn remove_db_files(db: &Path, secure: bool) -> Result<()> {
    for f in std::iter::once(db.to_path_buf()).chain(Paths::side_files(db)) {
        if secure { crypto::secure_remove_file(&f)? } else { rm(&f)? }
    }
    Ok(())
}

fn rollback(p: &Paths) -> Result<()> {
    remove_db_files(&p.enc_tmp, true)?;
    remove_db_files(&p.dec_tmp, true)?;
    crypto::secure_remove_dir(&p.att_enc_tmp)?;
    crypto::secure_remove_dir(&p.att_dec_tmp)?;
    rm(&p.keys_pending)?;
    rm(&p.marker)?;
    let _ = rm(&sfx(&p.marker, ".tmp"));
    Ok(())
}

fn roll_forward(p: &Paths, op: Op, mut fault: Option<&mut Fault>) -> Result<()> {
    let (db_tmp, att_tmp) = match op {
        Op::Encrypt => (&p.enc_tmp, &p.att_enc_tmp),
        Op::Decrypt => (&p.dec_tmp, &p.att_dec_tmp),
    };
    let secure_old = op == Op::Encrypt; // the old copy is the plaintext one
    // database
    if fs::exists(db_tmp) && fs::exists(&p.db) {
        mv(&p.db, &p.db_old)?;
    }
    Fault::step(&mut fault)?;
    for f in Paths::side_files(&p.db) {
        if secure_old { crypto::secure_remove_file(&f)? } else { rm(&f)? }
    }
    Fault::step(&mut fault)?;
    if fs::exists(db_tmp) {
        mv(db_tmp, &p.db)?;
    }
    Fault::step(&mut fault)?;
    // attachments
    if fs::exists(att_tmp) {
        if fs::exists(&p.att) {
            if fs::exists(&p.att_old) {
                crypto::secure_remove_dir(&p.att_old)?;
            }
            mv(&p.att, &p.att_old)?;
        }
        Fault::step(&mut fault)?;
        mv(att_tmp, &p.att)?;
    }
    Fault::step(&mut fault)?;
    // keys
    match op {
        Op::Encrypt => {
            if fs::exists(&p.keys_pending) {
                mv(&p.keys_pending, &p.keys)?;
            }
        }
        Op::Decrypt => {
            rm(&p.keys)?;
            rm(&sfx(&p.keys, ".bak"))?;
            rm(&p.keys_pending)?;
        }
    }
    Fault::step(&mut fault)?;
    // cleanup
    if secure_old {
        crypto::secure_remove_file(&p.db_old)?;
        crypto::secure_remove_dir(&p.att_old)?;
    } else {
        rm(&p.db_old)?;
        crypto::secure_remove_dir(&p.att_old)?;
    }
    Fault::step(&mut fault)?;
    rm(&p.marker)?;
    Ok(())
}

/// Finish or undo a conversion that was interrupted (see the module docs).
/// Called by every open/create; harmless when there is nothing to do.
pub fn recover_conversion(db: &Path) -> Result<()> {
    let p = Paths::new(db);
    let m = read_marker(&p);
    if m.is_some() || fs::exists(&p.marker) {
        folio_log::warn(
            "store: interrupted conversion, finishing or rolling back",
            &[("path", db.into()), ("phase", folio_log::Value::Word(match &m { Some(Marker { state: State::Commit, .. }) => "committed", Some(_) => "preparing", None => "unreadable marker" }))],
        );
    }
    match m {
        None => {
            if fs::exists(&p.marker) {
                // unreadable marker: it is written atomically, so this means the very first write never completed
                rollback(&p)?;
            }
            Ok(())
        }
        Some(Marker { state: State::Prepare, .. }) => rollback(&p),
        Some(Marker { op, state: State::Commit }) => roll_forward(&p, op, None),
    }
    .inspect_err(|e| folio_log::error("store: could not recover the interrupted conversion", &[("path", db.into()), ("error", folio_log::err(e))]))
}

fn table_names(conn: &Connection) -> Result<Vec<String>> {
    let mut st = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")?;
    Ok(st.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<_>>()?)
}

fn row_counts(conn: &Connection) -> Result<Vec<(String, i64)>> {
    let mut v = Vec::new();
    for t in table_names(conn)? {
        let n: i64 = conn.query_row(&format!("SELECT count(*) FROM \"{}\"", t.replace('"', "\"\"")), [], |r| r.get(0))?;
        v.push((t, n));
    }
    Ok(v)
}

/// Copy the whole database `src` into a NEW file `dst_path` with SQLCipher's
/// `sqlcipher_export` (the engine encrypts when `dst_key` is given, decrypts when it is
/// not). SQLCipher refuses the backup API between encrypted and plain databases, hence
/// this route; the result is left in rollback-journal mode so no `-wal` is left behind.
fn copy_database(src: &Connection, dst_path: &Path, dst_key: Option<&Dek>) -> Result<()> {
    let path = dst_path.to_str().ok_or_else(|| anyhow!("non-UTF-8 path"))?;
    match dst_key {
        Some(dek) => {
            let lit = crypto::sqlcipher_key_literal(dek);
            let sql = zeroize::Zeroizing::new(format!(
                "ATTACH DATABASE ?1 AS copy KEY \"{}\"",
                std::str::from_utf8(&lit).expect("ascii")
            ));
            src.execute(&sql, [path])?;
        }
        None => {
            src.execute("ATTACH DATABASE ?1 AS copy KEY ''", [path])?;
        }
    }
    let r = src
        .query_row("SELECT sqlcipher_export('copy')", [], |_| Ok(()))
        .map_err(|e| anyhow!("copying the database failed: {e}"));
    let _ = src.query_row("PRAGMA copy.journal_mode = DELETE", [], |_| Ok(()));
    let _ = src.execute("DETACH DATABASE copy", []);
    r
}

fn verify_copy(src: &Connection, dst: &Connection) -> Result<()> {
    let ic: String = dst.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if ic != "ok" {
        bail!("verification failed: integrity_check of the copy says {ic}");
    }
    if row_counts(src)? != row_counts(dst)? {
        bail!("verification failed: row counts of the copy differ from the original");
    }
    let names = table_names(dst)?;
    for t in crate::search::INDEXES.into_iter().filter(|t| names.iter().any(|n| n == t)) {
        dst.execute(&format!("INSERT INTO {t}({t}, rank) VALUES('integrity-check', 1)"), [])
            .map_err(|e| anyhow!("verification failed: {t} index check: {e}"))?;
    }
    Ok(())
}

fn blob_files(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut files = Vec::new();
    walk_files(dir, &mut files);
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

struct HashCopy<R> {
    inner: R,
    h: Sha256,
    n: u64,
}
impl<R: Read> Read for HashCopy<R> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let k = self.inner.read(b)?;
        self.h.update(&b[..k]);
        self.n += k as u64;
        Ok(k)
    }
}

fn hash_stream(r: impl Read) -> Result<([u8; 32], u64)> {
    let mut r = HashCopy { inner: r, h: Sha256::new(), n: 0 };
    std::io::copy(&mut r, &mut std::io::sink())?;
    Ok((r.h.finalize().into(), r.n))
}

/// Plain blobs -> encrypted blobs in `out`, verified by decrypting each one again.
/// Returns (files, bytes).
fn encrypt_attachments(from: &Path, out: &Path, dek: &Dek) -> Result<(usize, u64)> {
    fs::create_dir_all(out)?;
    let (mut n, mut bytes) = (0, 0);
    for (name, src) in blob_files(from) {
        // the file key is named by the blob's name (its claimed content hash), as for normal adds
        let hb = crypto::hash_bytes(&name).ok_or_else(|| anyhow!("bad blob name"))?;
        let dest = blob_path(out, &name);
        fs::create_dir_all(dest.parent().expect("blob has a parent"))?;
        let mut w = std::io::BufWriter::new(File::create(&dest)?);
        let mut r = HashCopy { inner: File::open(&src)?, h: Sha256::new(), n: 0 };
        crypto::encrypt_stream(dek, &hb, &mut r, &mut w)?;
        w.flush()?;
        w.get_ref().sync_all()?;
        let (src_hash, src_len) = (r.h.finalize(), r.n);
        // verify
        let (h2, n2) = hash_stream(DecryptReader::new(File::open(&dest)?, dek, &hb)?)
            .with_context(|| format!("verifying encrypted attachment {name}"))?;
        if h2.as_slice() != src_hash.as_slice() || n2 != src_len || fs::metadata(&dest)?.len() != crypto::encrypted_len(src_len) {
            bail!("verification failed: attachment {name} does not decrypt to its original content");
        }
        n += 1;
        bytes += src_len;
    }
    Ok((n, bytes))
}

fn decrypt_attachments(from: &Path, out: &Path, dek: &Dek) -> Result<(usize, u64)> {
    fs::create_dir_all(out)?;
    let (mut n, mut bytes) = (0, 0);
    for (name, src) in blob_files(from) {
        let hb = crypto::hash_bytes(&name).ok_or_else(|| anyhow!("bad blob name"))?;
        let dest = blob_path(out, &name);
        fs::create_dir_all(dest.parent().expect("blob has a parent"))?;
        let mut r = HashCopy { inner: DecryptReader::new(File::open(&src)?, dek, &hb)?, h: Sha256::new(), n: 0 };
        let mut w = std::io::BufWriter::new(File::create(&dest)?);
        std::io::copy(&mut r, &mut w).with_context(|| format!("decrypting attachment {name}"))?;
        w.flush()?;
        w.get_ref().sync_all()?;
        let (h1, n1) = (r.h.finalize(), r.n);
        let (h2, n2) = hash_stream(File::open(&dest)?)?;
        if h1.as_slice() != h2.as_slice() || n1 != n2 {
            bail!("verification failed: decrypted attachment {name} was not written correctly");
        }
        n += 1;
        bytes += n1;
    }
    Ok((n, bytes))
}

/// Run `body` (the steps before the commit point); on a real error undo everything,
/// on an injected failure leave the disk as a crash would.
fn guarded<T>(p: &Paths, body: impl FnOnce() -> Result<T>) -> Result<T> {
    match body() {
        Ok(v) => Ok(v),
        Err(e) => {
            if e.downcast_ref::<InjectedFailure>().is_none() && read_marker(p).is_none_or(|m| m.state == State::Prepare) {
                match rollback(p) {
                    Ok(()) => folio_log::warn("store: conversion rolled back after an error", &[("error", folio_log::err(&e))]),
                    Err(r) => folio_log::error("store: could not roll back the conversion", &[("error", folio_log::err(&e)), ("rollback_error", folio_log::err(&r))]),
                }
            }
            Err(e)
        }
    }
}

fn encrypt_at(db: &Path, password: &str, kdf: KdfParams, fault: Option<&mut Fault>) -> Result<Dek> {
    let t0 = web_time::Instant::now();
    folio_log::info("store: encrypting notebook", &[("path", db.into())]);
    let r = encrypt_at_inner(db, password, kdf, fault);
    match &r {
        Ok(_) => folio_log::info("store: notebook encrypted", &[("path", db.into()), ("ms", folio_log::since(t0))]),
        Err(e) => folio_log::error("store: notebook encryption failed", &[("path", db.into()), ("sqlite", crate::store::sqlite_code(e)), ("error", folio_log::err(e)), ("ms", folio_log::since(t0))]),
    }
    r
}

fn encrypt_at_inner(db: &Path, password: &str, kdf: KdfParams, mut fault: Option<&mut Fault>) -> Result<Dek> {
    recover_conversion(db)?;
    match crypto::detect(db) {
        NotebookKind::Plain if fs::is_file(db) => {}
        NotebookKind::Missing | NotebookKind::Plain => bail!("{} does not exist", db.display()),
        _ => return Err(CryptoError::AlreadyEncrypted.into()),
    }
    let p = Paths::new(db);
    let dek = crypto::random_dek();
    guarded(&p, || {
        // fold the WAL into the main file so that the copy sees everything and no plain -wal is left
        let src = open_raw(db, None, true)?; // CREATE flag: ATTACH of the new copy needs it
        src.busy_timeout(Duration::from_secs(5))?;
        src.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Fault::step(&mut fault)?;
        write_marker(&p, &Marker { op: Op::Encrypt, state: State::Prepare })?;
        Fault::step(&mut fault)?;
        let header = Header::new(&dek, password, kdf, now_ms());
        {
            let mut f = File::create(&p.keys_pending)?;
            f.write_all(&header.encode(&dek))?;
            f.sync_all()?;
        }
        Fault::step(&mut fault)?;
        {
            copy_database(&src, &p.enc_tmp, Some(&dek))?;
            Fault::step(&mut fault)?;
            let dst = open_raw(&p.enc_tmp, Some(&dek), false)?;
            verify_copy(&src, &dst)?;
        }
        Fault::step(&mut fault)?;
        encrypt_attachments(&attachments_dir_for(db), &p.att_enc_tmp, &dek)?;
        Fault::step(&mut fault)?;
        drop(src);
        write_marker(&p, &Marker { op: Op::Encrypt, state: State::Commit })?; // commit point
        Ok(())
    })?;
    Fault::step(&mut fault)?;
    roll_forward(&p, Op::Encrypt, fault)?;
    Ok(dek)
}

fn decrypt_at(db: &Path, dek: &Dek, fault: Option<&mut Fault>) -> Result<()> {
    let t0 = web_time::Instant::now();
    folio_log::info("store: decrypting notebook", &[("path", db.into())]);
    let r = decrypt_at_inner(db, dek, fault);
    match &r {
        Ok(_) => folio_log::info("store: notebook decrypted", &[("path", db.into()), ("ms", folio_log::since(t0))]),
        Err(e) => folio_log::error("store: notebook decryption failed", &[("path", db.into()), ("sqlite", crate::store::sqlite_code(e)), ("error", folio_log::err(e)), ("ms", folio_log::since(t0))]),
    }
    r
}

fn decrypt_at_inner(db: &Path, dek: &Dek, mut fault: Option<&mut Fault>) -> Result<()> {
    recover_conversion(db)?;
    if crypto::detect(db) != NotebookKind::Encrypted {
        return Err(CryptoError::NotEncrypted.into());
    }
    let p = Paths::new(db);
    guarded(&p, || {
        let src = open_raw(db, Some(dek), true)?;
        src.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Fault::step(&mut fault)?;
        write_marker(&p, &Marker { op: Op::Decrypt, state: State::Prepare })?;
        Fault::step(&mut fault)?;
        {
            copy_database(&src, &p.dec_tmp, None)?;
            Fault::step(&mut fault)?;
            let dst = open_raw(&p.dec_tmp, None, false)?;
            verify_copy(&src, &dst)?;
        }
        Fault::step(&mut fault)?;
        decrypt_attachments(&attachments_dir_for(db), &p.att_dec_tmp, dek)?;
        Fault::step(&mut fault)?;
        drop(src);
        write_marker(&p, &Marker { op: Op::Decrypt, state: State::Commit })?; // commit point
        Ok(())
    })?;
    Fault::step(&mut fault)?;
    roll_forward(&p, Op::Decrypt, fault)
}

// ---------------------------------------------------------------- API

impl Store {
    /// Whether the notebook at `path` is plain or encrypted, decided without a password.
    /// Finishes an interrupted conversion first, so the answer is stable.
    pub fn notebook_kind(path: impl AsRef<Path>) -> Result<NotebookKind> {
        let path = path.as_ref();
        recover_conversion(path)?;
        Ok(crypto::detect(path))
    }

    /// Create an encrypted notebook with Argon2id parameters calibrated on this
    /// machine (about 250-500 ms per unlock; see [`KdfParams::calibrate`]).
    pub fn create_encrypted(path: impl AsRef<Path>, opts: StoreOptions, password: &str) -> Result<Self> {
        Self::create_encrypted_with(path, opts, password, KdfParams::calibrate(Duration::from_millis(350)))
    }

    /// [`Store::create_encrypted`] with explicit KDF parameters
    /// ([`KdfParams::balanced`] / [`KdfParams::hardened`] are the old app's profiles).
    pub fn create_encrypted_with(path: impl AsRef<Path>, opts: StoreOptions, password: &str, kdf: KdfParams) -> Result<Self> {
        let path = path.as_ref();
        recover_conversion(path)?;
        if fs::exists(path) || crypto::detect(path) != NotebookKind::Missing {
            bail!("{} already exists", path.display());
        }
        let dek = crypto::random_dek();
        let header = Header::new(&dek, password, kdf, now_ms());
        write_header(path, &header.encode(&dek))?;
        match Store::open_inner(path, opts, true, Some(&dek)) {
            Ok(s) => Ok(s),
            Err(e) => {
                let _ = remove_db_files(path, false);
                let hp = header_path_for(path);
                let _ = rm(&hp);
                let _ = rm(&sfx(&hp, ".bak"));
                Err(e)
            }
        }
    }

    fn unlock(path: &Path, f: impl FnOnce(&Header, &crypto::RawHeader) -> Result<Dek, CryptoError>) -> Result<Dek> {
        recover_conversion(path)?;
        match crypto::detect(path) {
            NotebookKind::Encrypted => {}
            NotebookKind::Plain => return Err(CryptoError::NotEncrypted.into()),
            NotebookKind::Missing => bail!("{} does not exist", path.display()),
            NotebookKind::EncryptedHeaderLost => return Err(CryptoError::HeaderMissing.into()),
        }
        let (h, raw) = read_header(path)?;
        f(&h, &raw).map_err(|e| {
            // Only the kind: never anything about the password.
            let kind = match &e {
                CryptoError::WrongPassword => "wrong password",
                _ => "other",
            };
            folio_log::warn("store: could not unlock notebook", &[("path", path.into()), ("reason", kind.into()), ("error", if kind == "other" { folio_log::err(&e) } else { "-".into() })]);
            e.into()
        })
    }

    /// Open an encrypted notebook with its password (about one KDF run, 250-500 ms).
    /// Errors (downcast to [`CryptoError`]): `WrongPassword`, `HeaderCorrupt`, `HeaderMissing`, `NotEncrypted`, ...
    pub fn open_with_password(path: impl AsRef<Path>, opts: StoreOptions, password: &str) -> Result<Self> {
        let path = path.as_ref();
        let dek = Self::unlock(path, |h, raw| h.unlock_password(password, raw))?;
        Self::open_unlocked(path, opts, &dek)
    }

    /// Open with the printable recovery key (see [`Store::add_recovery_key`]).
    pub fn open_with_recovery_key(path: impl AsRef<Path>, opts: StoreOptions, recovery_key: &str) -> Result<Self> {
        let path = path.as_ref();
        let dek = Self::unlock(path, |h, raw| h.unlock_recovery(recovery_key, raw))?;
        Self::open_unlocked(path, opts, &dek)
    }

    /// The data key, from the password, without opening the database (it may be too damaged for that).
    pub fn key_with_password(path: impl AsRef<Path>, password: &str) -> Result<Dek> {
        Self::unlock(path.as_ref(), |h, raw| h.unlock_password(password, raw))
    }

    /// [`Store::key_with_password`], from the recovery key.
    pub fn key_with_recovery_key(path: impl AsRef<Path>, recovery_key: &str) -> Result<Dek> {
        Self::unlock(path.as_ref(), |h, raw| h.unlock_recovery(recovery_key, raw))
    }

    /// Open with the raw data key: the quick-unlock path (the app keeps the key in
    /// the OS secure store, or recovers it from an `external` slot). Fast: no KDF.
    pub fn open_with_dek(path: impl AsRef<Path>, opts: StoreOptions, dek: &[u8; 32]) -> Result<Self> {
        let path = path.as_ref();
        let dek = zeroize::Zeroizing::new(*dek);
        let d2 = dek.clone();
        Self::unlock(path, |h, raw| h.check_dek(&d2, raw).map(|_| d2.clone()))?;
        Self::open_unlocked(path, opts, &dek)
    }

    fn open_unlocked(path: &Path, opts: StoreOptions, dek: &Dek) -> Result<Self> {
        if !fs::is_file(path) {
            bail!("{} does not exist", path.display());
        }
        Store::open_inner(path, opts, false, Some(dek))
    }

    pub fn is_encrypted(&self) -> bool {
        self.dek.is_some()
    }

    /// The data key (for the app's quick-unlock storage: wrap it with the OS, never write it to disk).
    /// The copy zeroizes itself when dropped.
    pub fn data_key(&self) -> Result<Dek> {
        self.dek.clone().ok_or_else(|| CryptoError::NotEncrypted.into())
    }

    fn edit_header<T>(&self, f: impl FnOnce(&mut Header, &Dek) -> Result<T>) -> Result<T> {
        let dek = self.dek.as_ref().ok_or(CryptoError::NotEncrypted)?;
        let (mut h, raw) = read_header(&self.path)?;
        h.check_dek(dek, &raw)?;
        let out = f(&mut h, dek)?;
        write_header(&self.path, &h.encode(dek)).context("writing the key file")?;
        Ok(out)
    }

    /// The slots of the header (no secrets).
    pub fn slots(&self) -> Result<Vec<SlotInfo>> {
        if self.dek.is_none() {
            return Err(CryptoError::NotEncrypted.into());
        }
        let (h, _) = read_header(&self.path)?;
        Ok(h.slot_infos())
    }

    /// Re-check the password (for "confirm your identity" dialogs and before sensitive changes).
    pub fn verify_password(&self, password: &str) -> Result<()> {
        let dek = self.dek.as_ref().ok_or(CryptoError::NotEncrypted)?;
        let (h, raw) = read_header(&self.path)?;
        let got = h.unlock_password(password, &raw)?;
        if got[..] != dek[..] {
            return Err(CryptoError::WrongKey.into());
        }
        Ok(())
    }

    /// KDF parameters of the password slot (compare with [`KdfParams::hardened`] to offer an upgrade).
    pub fn password_kdf(&self) -> Result<KdfParams> {
        let (h, _) = read_header(&self.path)?;
        h.slots.iter().find_map(|s| s.kdf).ok_or_else(|| CryptoError::NoSuchSlot.into())
    }

    /// Change the password: re-wraps the data key (instant, whatever the notebook
    /// size; nothing is re-encrypted). Requires the current password; keeps the KDF parameters.
    pub fn change_password(&mut self, current: &str, new: &str) -> Result<()> {
        self.require(Action::LocalDevice)?;
        let kdf = self.password_kdf()?;
        self.change_password_with(current, new, kdf)
    }

    /// [`Store::change_password`] with new KDF parameters (e.g. calibrated, or "hardened").
    pub fn change_password_with(&mut self, current: &str, new: &str, kdf: KdfParams) -> Result<()> {
        self.require(Action::LocalDevice)?;
        self.verify_password(current)?;
        self.edit_header(|h, dek| {
            h.set_password_slot(dek, new, kdf, now_ms());
            Ok(())
        })
    }

    /// Set a new password WITHOUT the old one: for a notebook the user just unlocked with the
    /// recovery key after forgetting the password. The app must only offer this right after a
    /// successful [`Store::open_with_recovery_key`]. Keeps the KDF parameters.
    pub fn reset_password(&mut self, new: &str) -> Result<()> {
        self.require(Action::LocalDevice)?;
        let kdf = self.password_kdf()?;
        self.edit_header(|h, dek| {
            h.set_password_slot(dek, new, kdf, now_ms());
            Ok(())
        })
    }

    /// Re-wrap under stronger KDF parameters with the same password (the old app's "upgrade to hardened").
    pub fn upgrade_password_kdf(&mut self, password: &str, kdf: KdfParams) -> Result<()> {
        self.require(Action::LocalDevice)?;
        self.change_password_with(password, password, kdf)
    }

    /// Create (or replace) the recovery key. Returns it: show it to the user ONCE;
    /// it cannot be shown again.
    pub fn add_recovery_key(&mut self) -> Result<RecoveryKey> {
        self.require(Action::LocalDevice)?;
        self.edit_header(|h, dek| Ok(h.set_recovery_slot(dek, now_ms())))
    }

    /// Remove the recovery key; returns whether there was one.
    pub fn remove_recovery_key(&mut self) -> Result<bool> {
        self.require(Action::LocalDevice)?;
        self.edit_header(|h, _| Ok(h.remove_kind(SlotKind::Recovery)))
    }

    pub fn has_recovery_key(&self) -> Result<bool> {
        Ok(self.slots()?.iter().any(|s| s.kind == SlotKind::Recovery))
    }

    /// Store a data key wrapped by an OS facility (Windows Hello PRF, Secure Enclave, ...).
    /// Wrap with [`crypto::wrap_with_key`] using the OS-derived key and [`Store::data_key`];
    /// the store keeps the blob verbatim (authenticated by the header HMAC) and returns the slot id.
    pub fn add_external_slot(&mut self, label: &str, wrapped_blob: Vec<u8>) -> Result<u32> {
        self.require(Action::LocalDevice)?;
        self.edit_header(|h, _| Ok(h.add_external_slot(label, wrapped_blob, now_ms())))
    }

    /// Remove a slot by id (e.g. when a passkey is revoked). The password slot cannot be removed.
    pub fn remove_slot(&mut self, id: u32) -> Result<()> {
        self.require(Action::LocalDevice)?;
        self.edit_header(|h, _| {
            match h.slots.iter().find(|s| s.id == id) {
                None => return Err(CryptoError::NoSuchSlot.into()),
                Some(s) if s.kind == SlotKind::Password => bail!("the password slot cannot be removed"),
                _ => {}
            }
            h.remove_slot(id);
            Ok(())
        })
    }

    /// The external blobs (label, id, blob) of a notebook, readable WITHOUT unlocking, so the
    /// app can ask the OS to unwrap one: `Store::external_slot_blobs(path)`.
    pub fn external_slot_blobs(path: impl AsRef<Path>) -> Result<Vec<(u32, String, Vec<u8>)>> {
        let path = path.as_ref();
        recover_conversion(path)?;
        let (h, _) = read_header(path)?;
        Ok(h.external_slots().into_iter().map(|s| (s.id, s.label.clone().unwrap_or_default(), s.wrapped.clone())).collect())
    }

    /// Slots of a notebook without unlocking it (to decide which unlock screen to show).
    pub fn slots_of(path: impl AsRef<Path>) -> Result<Vec<SlotInfo>> {
        let path = path.as_ref();
        recover_conversion(path)?;
        Ok(read_header(path)?.0.slot_infos())
    }

    /// Put a password on a plain notebook, in place and crash-safely (see the module docs).
    /// Consumes this handle and returns the notebook reopened as encrypted.
    pub fn encrypt_notebook(self, password: &str) -> Result<Store> {
        self.encrypt_notebook_with(password, KdfParams::calibrate(Duration::from_millis(350)))
    }

    pub fn encrypt_notebook_with(self, password: &str, kdf: KdfParams) -> Result<Store> {
        if self.dek.is_some() {
            return Err(CryptoError::AlreadyEncrypted.into());
        }
        let (path, opts) = (self.path.clone(), self.opts.clone());
        self.checkpoint()?;
        drop(self);
        let dek = encrypt_at(&path, password, kdf, None)?;
        Store::open_inner(&path, opts, false, Some(&dek))
    }

    /// Remove the password: decrypt the database and the attachments in place, delete the
    /// key file. Requires the password. Consumes this handle and returns the plain notebook.
    pub fn decrypt_notebook(self, password: &str) -> Result<Store> {
        self.verify_password(password)?;
        let dek = self.dek.clone().ok_or(CryptoError::NotEncrypted)?;
        let (path, opts) = (self.path.clone(), self.opts.clone());
        self.checkpoint()?;
        drop(self);
        decrypt_at(&path, &dek, None)?;
        Store::open_inner(&path, opts, false, None)
    }

    /// Path-level encryption of a closed plain notebook with a failure-injection point
    /// (`fail_at` = number of the step that "crashes"; `None` = run to the end).
    /// Returns the number of steps run when it completed. Tests only.
    #[doc(hidden)]
    pub fn __encrypt_with_fault(path: &Path, password: &str, kdf: KdfParams, fail_at: Option<u32>) -> Result<u32> {
        let mut f = Fault { at: fail_at, n: 0 };
        encrypt_at(path, password, kdf, Some(&mut f))?;
        Ok(f.n)
    }

    #[doc(hidden)]
    pub fn __decrypt_with_fault(path: &Path, password: &str, fail_at: Option<u32>) -> Result<u32> {
        let dek = Self::unlock(path, |h, raw| h.unlock_password(password, raw))?;
        let mut f = Fault { at: fail_at, n: 0 };
        decrypt_at(path, &dek, Some(&mut f))?;
        Ok(f.n)
    }
}
