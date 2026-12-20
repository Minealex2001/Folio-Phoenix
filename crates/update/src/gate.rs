//! Before a release that writes a newer notebook format: a backup of every notebook with the backup
//! engine (`folio_store::backup`), into `<backups>/Antes de actualizar a <version>` (`Before updating to <version>` in an English
//! installation, see `folio_i18n::names_lang`). If any backup
//! fails, the update stops there and nothing is installed.
//!
//! An encrypted notebook that is not open (no key in memory) is backed up sealed: its files are
//! copied as they are on disk, still encrypted (see `create_backup`).

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use folio_store::Dek;
use folio_store::backup::{self, Phase};

use crate::error::{Result, UpdateError};

/// A notebook to back up.
pub struct GateNotebook<'a> {
    pub db: &'a Path,
    pub id: &'a str,
    pub name: &'a str,
    /// The data key of an encrypted notebook that is open now; None otherwise.
    pub dek: Option<&'a Dek>,
}

/// Whether a release writing `notebook_format` needs the backups first.
pub fn needs_backup(notebook_format: i64) -> bool {
    notebook_format > folio_store::schema::latest_version()
}

/// The folder for the backups made before updating to `version`.
pub fn backup_folder(backups_root: &Path, version: &str) -> PathBuf {
    backups_root.join(folio_i18n::tr_name!("names-before-update", version = backup::safe_file_stem(version)))
}

/// Back up every notebook into `out_dir` (created if needed). All or nothing: on the first failure
/// it returns `BackupFailed` and the caller must not install. Progress: (notebook index, count).
pub fn backup_all(
    notebooks: &[GateNotebook],
    out_dir: &Path,
    app_version: &str,
    now_ms: i64,
    stamp: &str,
    progress: &(dyn Fn(usize, usize) + Sync),
    cancel: &AtomicBool,
) -> Result<Vec<PathBuf>> {
    std::fs::create_dir_all(out_dir).map_err(|e| UpdateError::BackupFailed { notebook: "—".into(), reason: e.to_string() })?;
    let mut made = Vec::new();
    for (i, nb) in notebooks.iter().enumerate() {
        progress(i, notebooks.len());
        let src = backup::BackupSource { db: nb.db, dek: nb.dek, notebook_id: nb.id, notebook_name: nb.name, app_version };
        let noop = |_: Phase, _: u64, _: u64| {};
        match backup::create_backup(&src, out_dir, now_ms, stamp, &noop, cancel) {
            Ok(done) => {
                folio_log::info("update: pre-update backup done", &[("notebook", folio_log::text(nb.id)), ("n", (i + 1).into()), ("of", notebooks.len().into())]);
                made.push(done.path)
            }
            Err(e) => {
                folio_log::error("update: pre-update backup failed, nothing is installed", &[("notebook", folio_log::text(nb.id)), ("error", folio_log::err(&e))]);
                return Err(UpdateError::BackupFailed { notebook: nb.name.to_string(), reason: e.to_string() });
            }
        }
    }
    progress(notebooks.len(), notebooks.len());
    Ok(made)
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_store::{Store, StoreOptions};

    fn plain_notebook(dir: &Path, name: &str) -> PathBuf {
        let nb = dir.join(name);
        std::fs::create_dir_all(&nb).unwrap();
        let db = nb.join("notebook.db");
        drop(Store::create(&db, StoreOptions::default()).unwrap());
        db
    }

    #[test]
    fn only_a_newer_format_needs_the_backups() {
        let now = folio_store::schema::latest_version();
        assert!(!needs_backup(now));
        assert!(!needs_backup(now - 1));
        assert!(needs_backup(now + 1));
    }

    #[test]
    fn every_notebook_is_backed_up() {
        let dir = tempfile::tempdir().unwrap();
        let a = plain_notebook(dir.path(), "a");
        let b = plain_notebook(dir.path(), "b");
        let out = backup_folder(&dir.path().join("copias"), "0.3.0");
        let nbs = [
            GateNotebook { db: &a, id: "a", name: "Uno", dek: None },
            GateNotebook { db: &b, id: "b", name: "Dos", dek: None },
        ];
        let made = backup_all(&nbs, &out, "0.2.0", 1, "20261211-0400", &|_, _| {}, &AtomicBool::new(false)).unwrap();
        assert_eq!(made.len(), 2);
        for p in &made {
            assert!(p.starts_with(&out));
            backup::verify_file(p, &|_, _, _| {}, &AtomicBool::new(false)).unwrap();
        }
    }

    #[test]
    fn a_failed_backup_stops_the_update() {
        let dir = tempfile::tempdir().unwrap();
        let a = plain_notebook(dir.path(), "a");
        let missing = dir.path().join("gone").join("notebook.db");
        let out = dir.path().join("out");
        let nbs = [
            GateNotebook { db: &a, id: "a", name: "Uno", dek: None },
            GateNotebook { db: &missing, id: "g", name: "Perdida", dek: None },
        ];
        let r = backup_all(&nbs, &out, "0.2.0", 1, "s", &|_, _| {}, &AtomicBool::new(false));
        match r {
            Err(UpdateError::BackupFailed { notebook, .. }) => assert_eq!(notebook, "Perdida"),
            other => panic!("{other:?}"),
        }
    }
}
