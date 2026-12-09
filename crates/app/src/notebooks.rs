//! The notebooks in the app's data folder: `<data>\notebooks\<id>\notebook.db`
//! plus a small `notebook.json` next to it (display name, last opened time) so
//! they can be listed without opening each database.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::paths::notebooks_dir;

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
        if !db.is_file() {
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
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0)
        });
        out.push(NotebookInfo { id, dir, db, name, last_opened_ms: last });
    }
    out.sort_by(|a, b| b.last_opened_ms.cmp(&a.last_opened_ms).then_with(|| a.id.cmp(&b.id)));
    out
}

/// Make the folder of a new notebook (the database itself is created by the caller).
pub fn create(data: &Path, name: &str) -> std::io::Result<NotebookInfo> {
    let id = crate::ids::uuid_v4();
    let dir = notebooks_dir(data).join(&id);
    fs::create_dir_all(&dir)?;
    let now = now_ms();
    write_meta(&dir, name, now, now)?;
    Ok(NotebookInfo { db: dir.join("notebook.db"), dir, id, name: name.to_string(), last_opened_ms: now })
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
        std::thread::sleep(std::time::Duration::from_millis(5));
        let b = create(d.path(), "B").unwrap();
        // a folder without a database is ignored
        assert!(list(d.path()).is_empty());
        fs::write(&a.db, b"").unwrap();
        fs::write(&b.db, b"").unwrap();
        let l = list(d.path());
        assert_eq!(l.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["B", "A"]);
        std::thread::sleep(std::time::Duration::from_millis(5));
        touch(&a);
        let l = list(d.path());
        assert_eq!(l[0].name, "A");
        assert_eq!(find(&l, "b").unwrap().id, b.id);
        assert_eq!(find(&l, &a.id).unwrap().name, "A");
        assert!(find(&l, "zzz").is_none());
    }
}
