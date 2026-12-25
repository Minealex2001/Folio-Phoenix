//! Backups on a server or a NAS, incremental: every file of a backup is kept there once, under its SHA-256, and a
//! backup is only its list of files (the same [`Manifest`] a `.foliobackup` carries).
//!
//! ```text
//! Folio/<notebook>/<device>/files/<sha256>       the snapshot of the database, the key header, the attachments
//! Folio/<notebook>/<device>/copies/<ms>.json     one backup: its manifest, written last
//! ```
//!
//! So an attachment travels once, and only the database goes again each time. What is written there is what a
//! `.foliobackup` holds: an encrypted notebook stays encrypted, the other one is as readable as on this computer.
//!
//! Each device has a folder of its own: only it adds and deletes files there, so two computers that back up the same
//! notebook never delete what the other has just counted on. A backup whose list is not there does not exist: an
//! interrupted one leaves only files, which the next one uses or sweeps.
//!
//! Bringing one back makes an ordinary `.foliobackup`, checked and restored as always.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result};
use folio_i18n::tr;
use sha2::{Digest, Sha256};

use crate::attachments::valid_hash;
use crate::backup::{
    BackupError, BackupSource, CHUNK, DB_ENTRY, FORMAT, FORMAT_VERSION, KEYS_ENTRY, MANIFEST_ENTRY, Manifest, ManifestFile, Phase, Progress, attachment_blobs, cancelled, entry_for_blob, header_for_backup, hex, options, pump,
    snapshot_db, snapshot_sealed,
};
use crate::crypto;

const ROOT: &str = "Folio";
/// A list of files larger than this is not one of ours.
const MANIFEST_MAX: u64 = 64 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub size: u64,
    pub dir: bool,
}

/// Where backups are left. Paths are relative, with `/`, and made of ids and hashes only.
pub trait Place: Send + Sync {
    /// What a folder has; nothing if it does not exist.
    fn list(&self, dir: &str) -> Result<Vec<Item>>;
    /// Make a folder (its parent exists). It may be there already.
    fn make_dir(&self, dir: &str) -> Result<()>;
    fn put(&self, path: &str, from: &mut (dyn Read + Send), size: u64) -> Result<()>;
    fn get(&self, path: &str) -> Result<Box<dyn Read + Send>>;
    /// Deleting what is not there is fine.
    fn delete(&self, path: &str) -> Result<()>;
}

/// A folder of this computer, a mounted disk or a network share.
pub struct Folder(pub PathBuf);

impl Folder {
    fn at(&self, rel: &str) -> PathBuf {
        rel.split('/').fold(self.0.clone(), |p, s| p.join(s))
    }
}

impl Place for Folder {
    fn list(&self, dir: &str) -> Result<Vec<Item>> {
        // (the folder itself has to be there: a disconnected disk is not an empty one)
        if !self.0.is_dir() {
            return Err(std::io::Error::from(std::io::ErrorKind::NotFound).into());
        }
        let rd = match fs::read_dir(self.at(dir)) {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        rd.map(|e| {
            let e = e?;
            let m = e.metadata()?;
            Ok(Item { name: e.file_name().to_string_lossy().into_owned(), size: m.len(), dir: m.is_dir() })
        })
        .collect()
    }

    fn make_dir(&self, dir: &str) -> Result<()> {
        match fs::create_dir(self.at(dir)) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e.into()),
            _ => Ok(()),
        }
    }

    fn put(&self, path: &str, from: &mut (dyn Read + Send), _size: u64) -> Result<()> {
        let to = self.at(path);
        let part = to.with_extension("part");
        let r = (|| -> Result<()> {
            let mut f = File::create(&part)?;
            std::io::copy(from, &mut f)?;
            f.sync_all()?;
            drop(f);
            Ok(fs::rename(&part, &to)?)
        })();
        if r.is_err() {
            let _ = fs::remove_file(&part);
        }
        r
    }

    fn get(&self, path: &str) -> Result<Box<dyn Read + Send>> {
        Ok(Box::new(File::open(self.at(path))?))
    }

    fn delete(&self, path: &str) -> Result<()> {
        match fs::remove_file(self.at(path)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

/// One backup that is there.
#[derive(Clone, Debug, PartialEq)]
pub struct FarBackup {
    pub device: String,
    pub manifest: Manifest,
}

#[derive(Clone, Debug)]
pub struct Sent {
    pub manifest: Manifest,
    /// What had to travel.
    pub bytes: u64,
}

/// Ids name folders there, and names come from whoever can write there.
fn id_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Reads on, telling how far, and hashes what goes by.
struct Watched<'a> {
    from: File,
    hash: Sha256,
    done: &'a mut u64,
    total: u64,
    progress: Progress<'a>,
    cancel: &'a AtomicBool,
}

impl Read for Watched<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(std::io::Error::other("cancelled"));
        }
        let n = self.from.read(buf)?;
        self.hash.update(&buf[..n]);
        *self.done += n as u64;
        (self.progress)(Phase::Copying, *self.done, self.total);
        Ok(n)
    }
}

fn hash_file(p: &Path, cancel: &AtomicBool) -> Result<(String, u64)> {
    let mut done = 0;
    pump(&mut File::open(p)?, &mut std::io::sink(), &mut done, 0, Phase::Copying, &|_, _, _| {}, cancel)
}

/// Make a backup of `src` there, sending only what it does not have, and keep the newest `keep` of this device.
/// `scratch`: a folder of ours, where the snapshot of the database is made.
#[allow(clippy::too_many_arguments)]
pub fn send(src: &BackupSource, device: &str, place: &dyn Place, scratch: &Path, now_ms: i64, keep: usize, progress: Progress, cancel: &AtomicBool) -> Result<Sent> {
    anyhow::ensure!(id_ok(src.notebook_id) && id_ok(device), "the notebook or the device has an id that cannot name a folder");
    let t0 = web_time::Instant::now();
    let snap = scratch.join("notebook.db");
    let home = format!("{ROOT}/{}/{device}", src.notebook_id);
    let r = send_inner(src, &home, place, &snap, now_ms, progress, cancel);
    let _ = fs::remove_file(&snap);
    let _ = fs::remove_file(snap.with_extension("db-journal"));
    match &r {
        Ok(s) => {
            folio_log::info("backups: sent to the server", &[("files", s.manifest.files.len().into()), ("bytes", s.bytes.into()), ("all_bytes", s.manifest.total_bytes().into()), ("ms", folio_log::since(t0))]);
            // The new one is there and checked: only now do the oldest go. It can wait for the next time.
            if let Err(e) = prune(place, &home, keep) {
                folio_log::warn("backups: could not delete old ones on the server", &[("error", folio_log::err(&e))]);
            }
        }
        Err(e) => folio_log::warn("backups: not sent to the server", &[("error", folio_log::err(e)), ("ms", folio_log::since(t0))]),
    }
    r
}

fn send_inner(src: &BackupSource, home: &str, place: &dyn Place, snap: &Path, now_ms: i64, progress: Progress, cancel: &AtomicBool) -> Result<Sent> {
    // It answers before anything is prepared.
    let (files, copies) = (format!("{home}/files"), format!("{home}/copies"));
    let there: HashMap<String, u64> = place.list(&files)?.into_iter().filter(|i| !i.dir).map(|i| (i.name, i.size)).collect();
    let last = stamps(place, &copies)?.first().and_then(|ms| read_copy(place, &copies, *ms).ok());

    let encrypted = crypto::detect(src.db) != crypto::NotebookKind::Plain;
    let marker = if encrypted && src.dek.is_none() { snapshot_sealed(src.db, snap, cancel)? } else { snapshot_db(src.db, src.dek, snap)? };
    cancelled(cancel)?;
    let mut list = Vec::new();
    let mut from: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut keys = None;
    let (h, n) = hash_file(snap, cancel)?;
    from.insert(h.clone(), snap.to_path_buf());
    list.push(ManifestFile { path: DB_ENTRY.into(), size: n, sha256: h });
    if encrypted {
        let k = header_for_backup(src.db, src.dek)?;
        let h = hex(&Sha256::digest(&k));
        list.push(ManifestFile { path: KEYS_ENTRY.into(), size: k.len() as u64, sha256: h.clone() });
        keys = Some((h, k));
    }
    // What the last one says of an attachment still holds if nobody wrote the file since: no need to read gigabytes
    // again. (Encrypting a notebook anew writes them all again, with the same names and sizes.)
    let known: HashMap<&str, &ManifestFile> = last.iter().flat_map(|m| &m.files).map(|f| (f.path.as_str(), f)).collect();
    for (hash, path) in attachment_blobs(src.db) {
        cancelled(cancel)?;
        let name = entry_for_blob(&hash);
        let Ok(meta) = fs::metadata(&path) else { continue };
        let written = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64);
        let old = known.get(name.as_str()).filter(|f| f.size == meta.len() && last.as_ref().zip(written).is_some_and(|(m, w)| w < m.created_ms));
        let (h, n) = match old {
            Some(f) => (f.sha256.clone(), f.size),
            None => hash_file(&path, cancel)?,
        };
        from.insert(h.clone(), path);
        list.push(ManifestFile { path: name, size: n, sha256: h });
    }

    // Send what is missing (a file cut short has another size).
    let sizes: HashMap<&str, u64> = list.iter().map(|f| (f.sha256.as_str(), f.size)).collect();
    let missing = |h: &str| sizes.get(h).is_some_and(|n| there.get(h) != Some(n));
    let total: u64 = from.keys().filter(|h| missing(h)).map(|h| sizes[h.as_str()]).sum();
    for (i, _) in home.match_indices('/').chain([(home.len(), "")]) {
        place.make_dir(&home[..i])?;
    }
    place.make_dir(&files)?;
    place.make_dir(&copies)?;
    let mut done = 0;
    progress(Phase::Copying, 0, total);
    if let Some((h, k)) = keys.as_ref().filter(|(h, _)| missing(h)) {
        place.put(&format!("{files}/{h}"), &mut k.as_slice(), k.len() as u64)?;
    }
    for (h, path) in from.iter().filter(|(h, _)| missing(h)) {
        cancelled(cancel)?;
        let mut w = Watched { from: File::open(path)?, hash: Sha256::new(), done: &mut done, total, progress, cancel };
        let to = format!("{files}/{h}");
        let r = place.put(&to, &mut w, sizes[h.as_str()]);
        let went = hex(&w.hash.finalize());
        cancelled(cancel)?;
        r?;
        if went != *h {
            let _ = place.delete(&to);
            return Err(BackupError::Damaged(tr!("store-backup-d-checksum", name = h.as_str())).into());
        }
    }
    // Everything has to be there, whole, before the backup exists.
    let now: HashMap<String, u64> = place.list(&files)?.into_iter().map(|i| (i.name, i.size)).collect();
    if let Some((h, _)) = sizes.iter().find(|(h, n)| now.get(**h) != Some(n)) {
        return Err(BackupError::Damaged(tr!("store-backup-d-checksum", name = *h)).into());
    }
    let manifest = Manifest {
        format: FORMAT.into(),
        format_version: FORMAT_VERSION,
        app_version: src.app_version.into(),
        notebook_id: src.notebook_id.into(),
        notebook_name: src.notebook_name.into(),
        created_ms: now_ms,
        encrypted,
        change_marker: marker,
        files: list,
    };
    let text = serde_json::to_vec(&manifest)?;
    place.put(&format!("{copies}/{now_ms}.json"), &mut text.as_slice(), text.len() as u64)?;
    Ok(Sent { manifest, bytes: total })
}

/// The dates of the backups of a device, newest first.
fn stamps(place: &dyn Place, copies: &str) -> Result<Vec<i64>> {
    let mut v: Vec<i64> = place.list(copies)?.into_iter().filter(|i| !i.dir).filter_map(|i| i.name.strip_suffix(".json")?.parse().ok()).collect();
    v.sort_unstable_by(|a, b| b.cmp(a));
    Ok(v)
}

fn read_copy(place: &dyn Place, copies: &str, ms: i64) -> Result<Manifest> {
    let mut b = Vec::new();
    place.get(&format!("{copies}/{ms}.json"))?.take(MANIFEST_MAX).read_to_end(&mut b)?;
    let m: Manifest = serde_json::from_slice(&b).map_err(|_| BackupError::NotABackup)?;
    if m.format != FORMAT || m.files.iter().any(|f| !valid_hash(&f.sha256)) {
        return Err(BackupError::NotABackup.into());
    }
    if m.format_version > FORMAT_VERSION {
        return Err(BackupError::TooNew(m.format_version).into());
    }
    Ok(m)
}

/// Keep the newest `keep`, and only the files they name.
fn prune(place: &dyn Place, home: &str, keep: usize) -> Result<()> {
    let (files, copies) = (format!("{home}/files"), format!("{home}/copies"));
    let all = stamps(place, &copies)?;
    let (stay, go) = all.split_at(all.len().min(keep.max(1)));
    // One that stays and cannot be read: nobody knows which files are its, so nothing is swept.
    let mut used = HashSet::new();
    for ms in stay {
        used.extend(read_copy(place, &copies, *ms)?.files.into_iter().map(|f| f.sha256));
    }
    for ms in go {
        place.delete(&format!("{copies}/{ms}.json"))?;
    }
    let mut swept = 0;
    for f in place.list(&files)?.into_iter().filter(|f| !f.dir && !used.contains(&f.name)) {
        // (only what we write: hashes, and what a cut write left)
        if valid_hash(f.name.trim_end_matches(".part")) {
            place.delete(&format!("{files}/{}", f.name))?;
            swept += 1;
        }
    }
    if !go.is_empty() || swept > 0 {
        folio_log::info("backups: old ones deleted on the server", &[("backups", go.len().into()), ("files", swept.into())]);
    }
    Ok(())
}

/// The backups there, newest first: all those of `notebook`, and the last of each other one.
pub fn list(place: &dyn Place, notebook: Option<&str>) -> Result<Vec<FarBackup>> {
    let mut out = Vec::new();
    for nb in place.list(ROOT)?.into_iter().filter(|i| i.dir && id_ok(&i.name)) {
        let mine = notebook == Some(&nb.name);
        let mut found = Vec::new();
        for dev in place.list(&format!("{ROOT}/{}", nb.name))?.into_iter().filter(|i| i.dir && id_ok(&i.name)) {
            let copies = format!("{ROOT}/{}/{}/copies", nb.name, dev.name);
            let when = stamps(place, &copies)?;
            for ms in when.into_iter().take(if mine { usize::MAX } else { 1 }) {
                match read_copy(place, &copies, ms) {
                    Ok(m) if m.notebook_id == nb.name && m.created_ms == ms => found.push(FarBackup { device: dev.name.clone(), manifest: m }),
                    Ok(_) => folio_log::warn("backups: one on the server is not where it says", &[]),
                    Err(e) => folio_log::warn("backups: one on the server cannot be read", &[("error", folio_log::err(&e))]),
                }
            }
        }
        found.sort_by_key(|b| std::cmp::Reverse(b.manifest.created_ms));
        if !mine {
            found.truncate(1);
        }
        out.extend(found);
    }
    out.sort_by_key(|b| std::cmp::Reverse(b.manifest.created_ms));
    Ok(out)
}

/// Bring one as the `.foliobackup` file `dest`, to be checked and restored like any other.
pub fn bring(place: &dyn Place, b: &FarBackup, dest: &Path, progress: Progress, cancel: &AtomicBool) -> Result<()> {
    anyhow::ensure!(id_ok(&b.manifest.notebook_id) && id_ok(&b.device), "not an id");
    let files = format!("{ROOT}/{}/{}/files", b.manifest.notebook_id, b.device);
    let r = (|| -> Result<()> {
        let mut zw = zip::ZipWriter::new(BufWriter::with_capacity(CHUNK, File::create(dest)?));
        let (total, mut done) = (b.manifest.total_bytes(), 0);
        for f in &b.manifest.files {
            zw.start_file(f.path.as_str(), options(f.size))?;
            // (never more than it says, whatever the server sends)
            let mut from = place.get(&format!("{files}/{}", f.sha256)).with_context(|| f.path.clone())?.take(f.size + 1);
            let (h, n) = pump(&mut from, &mut zw, &mut done, total, Phase::Copying, progress, cancel)?;
            if h != f.sha256 || n != f.size {
                return Err(BackupError::Damaged(tr!("store-backup-d-checksum", name = f.path.as_str())).into());
            }
        }
        zw.start_file(MANIFEST_ENTRY, options(0))?;
        zw.write_all(&serde_json::to_vec_pretty(&b.manifest)?)?;
        zw.finish()?.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        Ok(())
    })();
    if r.is_err() {
        let _ = fs::remove_file(dest);
    }
    r
}

/// Whether backups can be left there: writes a small file, reads it back and deletes it.
pub fn try_out(place: &dyn Place) -> Result<()> {
    place.list(ROOT)?;
    place.make_dir(ROOT)?;
    let name = format!("{ROOT}/folio-{}.txt", uuid::Uuid::new_v4());
    let text = b"Folio";
    place.put(&name, &mut &text[..], text.len() as u64)?;
    let mut back = Vec::new();
    let r = place.get(&name).and_then(|r| Ok(r.take(64).read_to_end(&mut back)?));
    let gone = place.delete(&name);
    r?;
    gone?;
    anyhow::ensure!(back == text, "what was written does not come back");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::{restore_backup, verify_file};
    use crate::{KdfParams, Store, StoreOptions};

    fn quiet(_: Phase, _: u64, _: u64) {}

    fn count(root: &Path, nb: &str, dev: &str) -> (usize, usize) {
        let n = |w: &str| fs::read_dir(root.join("Folio").join(nb).join(dev).join(w)).unwrap().count();
        (n("files"), n("copies"))
    }

    #[test]
    fn an_attachment_travels_once_and_what_nobody_uses_goes() {
        let d = tempfile::tempdir().unwrap();
        let (far, scratch) = (d.path().join("nas"), d.path().join("scratch"));
        fs::create_dir_all(&far).unwrap();
        fs::create_dir_all(&scratch).unwrap();
        let db = d.path().join("nb.db");
        let mut s = Store::create(&db, StoreOptions::default()).unwrap();
        let p = s.create_page(None, "Uno").unwrap().id;
        s.add_attachment_bytes(&vec![7u8; 2 << 20], Some("big.bin"), None).unwrap();
        s.checkpoint().unwrap();
        let place = Folder(far.clone());
        let src = BackupSource { db: &db, dek: None, notebook_id: "nb-1", notebook_name: "Mi libreta", app_version: "0" };
        let stop = AtomicBool::new(false);
        let now = crate::store::now_ms();
        let go = |ms: i64| send(&src, "dev", &place, &scratch, ms, 2, &quiet, &stop).unwrap();
        let a = go(now + 10);
        assert_eq!(a.bytes, a.manifest.total_bytes());
        s.rename_page(&p, "Dos").unwrap();
        let b = go(now + 20);
        assert!(b.bytes < a.bytes - (2 << 20) + 200_000, "the attachment did not go again: {} {}", b.bytes, a.bytes);
        assert_eq!(count(&far, "nb-1", "dev"), (3, 2));
        s.rename_page(&p, "Tres").unwrap();
        go(now + 30);
        assert_eq!(count(&far, "nb-1", "dev"), (3, 2), "two backups, two databases and the attachment");
        assert_eq!(fs::read_dir(&scratch).unwrap().count(), 0);

        let l = list(&place, Some("nb-1")).unwrap();
        assert_eq!(l.iter().map(|b| b.manifest.created_ms).collect::<Vec<_>>(), [now + 30, now + 20]);
        assert_eq!(list(&place, None).unwrap().len(), 1, "of another notebook, the last");
        let file = d.path().join("b.foliobackup");
        bring(&place, &l[1], &file, &quiet, &stop).unwrap();
        assert_eq!(verify_file(&file, &quiet, &stop).unwrap(), l[1].manifest);
        let back = d.path().join("back").join("nb.db");
        fs::create_dir_all(back.parent().unwrap()).unwrap();
        restore_backup(&file, &back, &quiet, &stop).unwrap();
        let r = Store::open(&back, StoreOptions::default()).unwrap();
        assert_eq!(r.page_tree().unwrap()[0].meta.title, "Dos");
        assert_eq!(r.list_attachments().unwrap().len(), 1);

        // Another computer's are its own, and one that was cut short is not a backup.
        send(&src, "other", &place, &scratch, now + 40, 1, &quiet, &stop).unwrap();
        assert_eq!(count(&far, "nb-1", "dev"), (3, 2));
        fs::remove_file(far.join("Folio/nb-1/other/copies").join(format!("{}.json", now + 40))).unwrap();
        assert_eq!(list(&place, Some("nb-1")).unwrap().len(), 2);
    }

    #[test]
    fn a_damaged_file_is_not_restored_and_a_short_one_goes_again() {
        let d = tempfile::tempdir().unwrap();
        let db = d.path().join("nb.db");
        let mut s = Store::create_encrypted_with(&db, StoreOptions::default(), &uuid::Uuid::new_v4().to_string(), KdfParams::insecure_fast_for_tests()).unwrap();
        s.add_attachment_bytes(&vec![1u8; 200_000], Some("a.bin"), None).unwrap();
        s.create_page(None, "TITULO-SECRETO").unwrap();
        s.checkpoint().unwrap();
        let dek = s.data_key().unwrap();
        let far = d.path().join("nas");
        fs::create_dir_all(&far).unwrap();
        let place = Folder(far.clone());
        let src = BackupSource { db: &db, dek: Some(&dek), notebook_id: "nb", notebook_name: "x", app_version: "0" };
        let stop = AtomicBool::new(false);
        let now = crate::store::now_ms();
        send(&src, "dev", &place, d.path(), now + 10, 3, &quiet, &stop).unwrap();
        let files = far.join("Folio/nb/dev/files");
        for f in fs::read_dir(&files).unwrap() {
            let b = fs::read(f.unwrap().path()).unwrap();
            assert!(!b.windows(14).any(|w| w == b"TITULO-SECRETO"), "nothing readable leaves an encrypted notebook");
        }
        let b = list(&place, Some("nb")).unwrap().remove(0);
        assert!(b.manifest.encrypted);
        let hash = &b.manifest.files.iter().find(|f| f.path.starts_with("attachments/")).unwrap().sha256;
        let file = d.path().join("x.foliobackup");
        let good = fs::read(files.join(hash)).unwrap();
        let mut bad = good.clone();
        bad[1000] ^= 1;
        fs::write(files.join(hash), &bad).unwrap();
        assert!(bring(&place, &b, &file, &quiet, &stop).is_err() && !file.exists());
        fs::write(files.join(hash), &good[..5000]).unwrap();
        send(&src, "dev", &place, d.path(), now + 20, 3, &quiet, &stop).unwrap();
        assert_eq!(fs::read(files.join(hash)).unwrap(), good);
        bring(&place, &b, &file, &quiet, &stop).unwrap();

        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(matches!(send(&src, "dev", &place, d.path(), now + 30, 3, &quiet, &stop).unwrap_err().downcast_ref(), Some(BackupError::Cancelled)));
        assert_eq!(list(&place, Some("nb")).unwrap().len(), 2);
    }

    #[test]
    fn a_disk_that_is_not_there_is_not_an_empty_one() {
        let d = tempfile::tempdir().unwrap();
        assert!(try_out(&Folder(d.path().join("no"))).is_err());
        try_out(&Folder(d.path().into())).unwrap();
        assert_eq!(fs::read_dir(d.path().join("Folio")).unwrap().count(), 0);
        for bad in ["", "..", "a/b", "a\\b", "ñ", "a b"] {
            assert!(!id_ok(bad), "{bad}");
        }
    }
}
