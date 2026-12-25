//! The notebooks in the app's data folder: `<data>\notebooks\<id>\notebook.db`
//! plus a small `notebook.json` next to it (display name, last opened time) so
//! they can be listed without opening each database.

use crate::fs;
use std::path::{Path, PathBuf};
use web_time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};


/// Where they are inside the data folder.
pub fn notebooks_dir(data: &Path) -> PathBuf {
    data.join("notebooks")
}

#[derive(Debug, Clone)]
pub struct NotebookInfo {
    pub id: String,
    pub dir: PathBuf,
    pub db: PathBuf,
    pub name: String,
    pub last_opened_ms: u64,
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Rename a notebook's folder. Windows refuses while any program has a file of it open, and an antivirus or the
/// search index often do for a moment: it is tried again for a while.
fn move_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut tries = if cfg!(windows) { 20 } else { 0 };
    loop {
        match fs::rename(from, to) {
            Err(e) if tries > 0 && matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {
                tries -= 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            r => return r,
        }
    }
}

fn meta_path(dir: &Path) -> PathBuf {
    dir.join("notebook.json")
}

fn write_meta(dir: &Path, name: &str, created_ms: u64, last_opened_ms: u64) -> std::io::Result<()> {
    let body = json!({"name": name, "createdMs": created_ms, "lastOpenedMs": last_opened_ms}).to_string();
    let tmp = dir.join("notebook.json.tmp");
    fs::write(&tmp, body)?;
    fs::rename(&tmp, meta_path(dir))
}

/// Every notebook folder that holds a `notebook.db`, most recently opened first.
pub fn list(data: &Path) -> Vec<NotebookInfo> {
    let Ok(rd) = fs::read_dir(notebooks_dir(data)) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let dir = e.path();
        let db = dir.join("notebook.db");
        if !crate::fs::is_file(&db) {
            continue;
        }
        let id = e.file_name().to_string_lossy().into_owned();
        let meta: Option<Value> =
            fs::read(meta_path(&dir)).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let name = meta
            .as_ref()
            .and_then(|m| m.get("name"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| id.clone());
        let last = meta.as_ref().and_then(|m| m.get("lastOpenedMs")).and_then(Value::as_u64).unwrap_or_else(|| {
            fs::metadata(&db)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0)
        });
        // Notebook names never reach the log or a crash report.
        folio_log::forget([&name]);
        out.push(NotebookInfo { id, dir, db, name, last_opened_ms: last });
    }
    out.sort_by(|a, b| b.last_opened_ms.cmp(&a.last_opened_ms).then_with(|| a.id.cmp(&b.id)));
    out
}

/// Make the folder of a new notebook (the database itself is created by the caller).
pub fn create(data: &Path, name: &str) -> std::io::Result<NotebookInfo> {
    // The name never reaches the log, not even in the line that says this notebook was made.
    folio_log::forget([name]);
    let id = uuid::Uuid::new_v4().to_string();
    let dir = notebooks_dir(data).join(&id);
    fs::create_dir_all(&dir).inspect_err(|e| folio_log::error("notebook: could not create the notebook folder", &[("dir", dir.as_path().into()), ("error", folio_log::err(e))]))?;
    folio_log::info("notebook: folder created", &[("id", folio_log::text(&id))]);
    let now = now_ms();
    write_meta(&dir, name, now, now)?;
    Ok(NotebookInfo { db: dir.join("notebook.db"), dir, id, name: name.to_string(), last_opened_ms: now })
}

/// A notebook made but not opened yet (a restored backup): it must not become the one Folio opens at start.
pub fn mark_unopened(info: &NotebookInfo) -> std::io::Result<()> {
    write_meta(&info.dir, &info.name, now_ms(), 0)
}

/// Record "opened just now".
pub fn touch(info: &NotebookInfo) {
    let created = fs::read(meta_path(&info.dir))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|m| m.get("createdMs").and_then(Value::as_u64))
        .unwrap_or_else(now_ms);
    let _ = write_meta(&info.dir, &info.name, created, now_ms());
}

// -- the notebook trash -------------------------------------------------------------------------
//
// Deleting a notebook moves its whole folder to `<data>/notebooks-trash/<id>` (files kept, out of the
// switcher) with a `trashed.json` saying when. It can be restored for 30 days; after that it is removed
// at startup. Nothing here needs the notebook's password: an encrypted one is moved or removed as files.

/// Days a deleted notebook is kept.
pub const TRASH_DAYS: u64 = 30;
const DAY_MS: u64 = 86_400_000;

/// What a notebook takes up, attachments and all.
pub fn size(dir: &Path) -> u64 {
    let Ok(rd) = fs::read_dir(dir) else { return 0 };
    rd.flatten().map(|e| if crate::fs::is_dir(&e.path()) { size(&e.path()) } else { e.metadata().map(|m| m.len()).unwrap_or(0) }).sum()
}

pub fn trash_dir(data: &Path) -> PathBuf {
    data.join("notebooks-trash")
}

#[derive(Debug, Clone)]
pub struct TrashedNotebook {
    pub id: String,
    pub dir: PathBuf,
    pub name: String,
    pub trashed_ms: u64,
    pub encrypted: bool,
}

impl TrashedNotebook {
    /// When it will be removed for good.
    pub fn purge_at_ms(&self) -> u64 {
        self.trashed_ms + TRASH_DAYS * DAY_MS
    }
}

/// Move a notebook (its folder must not be open) to the trash.
pub fn move_to_trash(data: &Path, id: &str, now_ms: u64) -> std::io::Result<()> {
    let from = notebooks_dir(data).join(id);
    if id.is_empty() || id.contains(['/', '\\', '.']) || !crate::fs::is_dir(&from) {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no such notebook"));
    }
    let to = trash_dir(data).join(id);
    let r = (|| {
        fs::create_dir_all(trash_dir(data))?;
        if crate::fs::exists(&to) {
            fs::remove_dir_all(&to)?;
        }
        fs::write(from.join("trashed.json"), json!({"trashedMs": now_ms}).to_string())?;
        move_dir(&from, &to).inspect_err(|_| {
            let _ = fs::remove_file(from.join("trashed.json"));
        })
    })();
    match &r {
        Ok(()) => folio_log::info("notebook: moved to the trash", &[("id", folio_log::text(id))]),
        Err(e) => folio_log::error("notebook: could not move to the trash", &[("id", folio_log::text(id)), ("error", folio_log::err(e))]),
    }
    r
}

/// The notebooks in the trash, most recently deleted first.
pub fn list_trash(data: &Path) -> Vec<TrashedNotebook> {
    let Ok(rd) = fs::read_dir(trash_dir(data)) else { return Vec::new() };
    let mut v: Vec<TrashedNotebook> = rd
        .flatten()
        .filter(|e| crate::fs::is_dir(&e.path()))
        .map(|e| {
            let dir = e.path();
            let id = e.file_name().to_string_lossy().into_owned();
            let read = |f: &str| fs::read(dir.join(f)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
            let name = read("notebook.json").and_then(|m| m.get("name").and_then(Value::as_str).map(str::to_string)).unwrap_or_else(|| id.clone());
            let trashed_ms = read("trashed.json").and_then(|m| m.get("trashedMs").and_then(Value::as_u64)).unwrap_or(0);
            let encrypted = crate::crypto::detect(&dir.join("notebook.db")) != crate::NotebookKind::Plain;
            folio_log::forget([&name]);
            TrashedNotebook { id, dir, name, trashed_ms, encrypted }
        })
        .collect();
    v.sort_by(|a, b| b.trashed_ms.cmp(&a.trashed_ms).then_with(|| a.id.cmp(&b.id)));
    v
}

/// Put a deleted notebook back among the others.
pub fn restore_from_trash(data: &Path, id: &str) -> std::io::Result<()> {
    let from = trash_dir(data).join(id);
    let to = notebooks_dir(data).join(id);
    if id.is_empty() || id.contains(['/', '\\', '.']) || !crate::fs::is_dir(&from) {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no such notebook in the trash"));
    }
    if crate::fs::exists(&to) {
        return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "a notebook with that id exists"));
    }
    let r = fs::create_dir_all(notebooks_dir(data)).and_then(|_| move_dir(&from, &to));
    if let Err(e) = &r {
        folio_log::error("notebook: could not take out of the trash", &[("id", folio_log::text(id)), ("error", folio_log::err(e))]);
        return r;
    }
    let _ = fs::remove_file(to.join("trashed.json"));
    folio_log::info("notebook: restored from the trash", &[("id", folio_log::text(id))]);
    Ok(())
}

/// Remove a deleted notebook for good.
pub fn purge(data: &Path, id: &str) -> std::io::Result<()> {
    if id.is_empty() || id.contains(['/', '\\', '.']) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "bad id"));
    }
    let dir = trash_dir(data).join(id);
    if !crate::fs::is_dir(&dir) {
        return Ok(());
    }
    let r = fs::remove_dir_all(&dir);
    match &r {
        Ok(()) => folio_log::info("notebook: deleted permanently from the trash", &[("id", folio_log::text(id))]),
        Err(e) => folio_log::error("notebook: could not delete from the trash", &[("id", folio_log::text(id)), ("dir", dir.as_path().into()), ("error", folio_log::err(e))]),
    }
    r
}

/// Remove what has been in the trash for more than [`TRASH_DAYS`]. Returns the ids removed.
pub fn purge_expired(data: &Path, now_ms: u64) -> Vec<String> {
    list_trash(data)
        .into_iter()
        .filter(|t| t.purge_at_ms() <= now_ms)
        .filter_map(|t| match purge(data, &t.id) {
            Ok(()) => Some(t.id),
            Err(e) => {
                folio_log::warn("notebook: could not delete an expired notebook from the trash", &[("id", folio_log::text(&t.id)), ("error", folio_log::err(&e))]);
                None
            }
        })
        .collect()
}

/// Find by id, or by display name (case-insensitive).
pub fn find<'a>(all: &'a [NotebookInfo], key: &str) -> Option<&'a NotebookInfo> {
    all.iter().find(|n| n.id == key).or_else(|| all.iter().find(|n| n.name.eq_ignore_ascii_case(key)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn list_orders_by_last_opened_and_touch_updates() {
        let d = TempDir::new().unwrap();
        assert!(list(d.path()).is_empty());
        let a = create(d.path(), "A").unwrap();
        std::thread::sleep(web_time::Duration::from_millis(5));
        let b = create(d.path(), "B").unwrap();
        // a folder without a database is ignored
        assert!(list(d.path()).is_empty());
        fs::write(&a.db, b"").unwrap();
        fs::write(&b.db, b"").unwrap();
        let l = list(d.path());
        assert_eq!(l.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["B", "A"]);
        std::thread::sleep(web_time::Duration::from_millis(5));
        touch(&a);
        let l = list(d.path());
        assert_eq!(l[0].name, "A");
        assert_eq!(find(&l, "b").unwrap().id, b.id);
        assert_eq!(find(&l, &a.id).unwrap().name, "A");
        assert!(find(&l, "zzz").is_none());
    }

    #[test]
    fn trash_moves_restores_and_purges_after_30_days() {
        let d = TempDir::new().unwrap();
        let a = create(d.path(), "A").unwrap();
        let b = create(d.path(), "B").unwrap();
        fs::write(&a.db, b"x").unwrap();
        fs::write(&b.db, b"y").unwrap();
        let t0 = 1_000_000_000_000u64;
        move_to_trash(d.path(), &a.id, t0).unwrap();
        assert_eq!(list(d.path()).iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["B"], "out of the switcher");
        let tr = list_trash(d.path());
        assert_eq!((tr.len(), tr[0].name.as_str(), tr[0].trashed_ms), (1, "A", t0));
        assert_eq!(fs::read(tr[0].dir.join("notebook.db")).unwrap(), b"x", "files kept");
        // restore
        restore_from_trash(d.path(), &a.id).unwrap();
        assert_eq!(list(d.path()).len(), 2);
        assert!(list_trash(d.path()).is_empty());
        assert!(!crate::fs::exists(&a.dir.join("trashed.json")));
        // expiry with an injected clock: kept on day 29, removed on day 30
        move_to_trash(d.path(), &a.id, t0).unwrap();
        move_to_trash(d.path(), &b.id, t0 + 5 * DAY_MS).unwrap();
        assert!(purge_expired(d.path(), t0 + 29 * DAY_MS).is_empty());
        assert_eq!(purge_expired(d.path(), t0 + 30 * DAY_MS), vec![a.id.clone()]);
        assert_eq!(list_trash(d.path()).len(), 1);
        // delete for good
        purge(d.path(), &b.id).unwrap();
        assert!(list_trash(d.path()).is_empty() && list(d.path()).is_empty());
        assert!(move_to_trash(d.path(), "../x", t0).is_err());
    }
}
