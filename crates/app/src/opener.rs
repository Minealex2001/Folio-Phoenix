//! Startup: choose / create / import the notebook to show. Runs on the
//! background executor; no GPUI types.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use folio_core::{PageTreeEntry, Vault};
use folio_store::synth::{SynthSpec, generate_v1_vault};
use folio_store::{Store, StoreOptions, Synchronous};

use crate::notebooks::{self, NotebookInfo};
use crate::paths;
use crate::writer::{WriterHandle, WriterOptions};

#[derive(Debug, Clone)]
pub enum Source {
    /// Synthetic page in memory only; nothing is stored.
    Stress(usize),
    /// The most recently used notebook (a new empty one if there is none).
    MostRecent,
    /// A notebook of the data folder, by id or display name.
    Notebook(String),
    /// Import a v1 repo directory into a NEW notebook.
    Import(PathBuf),
    /// Same, for an old-app vault found by display name.
    ImportName(String),
    /// New synthetic notebook.
    Synthetic { pages: usize, blocks_per_page: usize, huge_page: Option<usize> },
}

#[derive(Debug, Clone)]
pub struct Startup {
    pub source: Source,
    pub open_largest: bool,
    pub data_dir: Option<PathBuf>,
}

pub struct OpenedNotebook {
    pub info: NotebookInfo,
    pub tree: Vec<PageTreeEntry>,
    pub writer: WriterHandle,
    pub largest_page: Option<String>,
    /// The read connection used for the tree, kept open so opening a page
    /// does not pay for a new connection (~5 ms) every time.
    pub reader: Arc<Mutex<Store>>,
    pub elapsed: Duration,
    pub tree_elapsed: Duration,
    /// The data folder in use (also where the settings file lives).
    pub data_dir: PathBuf,
    /// Whether the side panel was left open in this notebook (None: never set).
    pub panel_open: Option<bool>,
    /// The tree rows left open in this notebook (page ids; see `tree_state.rs`).
    pub expanded: Vec<String>,
    /// The notebook's own settings (`notebook_prefs.rs`), as stored.
    pub notebook_prefs: Option<Vec<u8>>,
}

/// Open the store at `db` for reading (a separate connection from the writer's).
pub fn open_reader(db: &Path) -> Result<Store> {
    crate::keys::open_store(db, StoreOptions { synchronous: Synchronous::Normal, actor: "folio-reader".into(), cache_kib: 16 * 1024, ..Default::default() })
}

/// The notebook is encrypted and has no key yet: the app shows the unlock screen for it.
#[derive(Debug, Clone)]
pub struct NeedsPassword {
    pub info: NotebookInfo,
}

impl std::fmt::Display for NeedsPassword {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the notebook \"{}\" is locked", self.info.name)
    }
}

impl std::error::Error for NeedsPassword {}

/// There is no notebook yet (first run): the app shows the create-notebook flow.
#[derive(Debug, Clone, Copy)]
pub struct NoNotebooks;

impl std::fmt::Display for NoNotebooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "there are no notebooks yet")
    }
}

impl std::error::Error for NoNotebooks {}

/// A notebook just made by [`create_notebook`].
pub struct CreatedNotebook {
    pub info: NotebookInfo,
    /// The recovery key, shown to the user once (None: plain notebook or not requested).
    pub recovery: Option<folio_store::RecoveryKey>,
}

/// Create a notebook with one first page. `password`: encrypted (Argon2 parameters calibrated for
/// this machine) or plain. `want_recovery`: also make a recovery key (encrypted only). An encrypted
/// notebook is left unlocked (its key is remembered) so it can be opened straight away.
pub fn create_notebook(data: &Path, name: &str, icon: &str, password: Option<&str>, want_recovery: bool) -> Result<CreatedNotebook> {
    create_notebook_impl(data, name, icon, password.map(|p| (p, None)), want_recovery)
}

/// [`create_notebook`] with explicit KDF parameters (tests use the fast ones).
pub fn create_notebook_with(
    data: &Path,
    name: &str,
    icon: &str,
    password: Option<(&str, folio_store::KdfParams)>,
    want_recovery: bool,
) -> Result<CreatedNotebook> {
    create_notebook_impl(data, name, icon, password.map(|(p, k)| (p, Some(k))), want_recovery)
}

fn create_notebook_impl(
    data: &Path,
    name: &str,
    icon: &str,
    password: Option<(&str, Option<folio_store::KdfParams>)>,
    want_recovery: bool,
) -> Result<CreatedNotebook> {
    paths::guard_not_old_app_data(data).map_err(|e| anyhow!(e))?;
    std::fs::create_dir_all(data)?;
    let info = notebooks::create(data, name.trim())?;
    let result = (|| -> Result<Option<folio_store::RecoveryKey>> {
        let opts = StoreOptions { synchronous: Synchronous::Normal, actor: "folio-app".into(), cache_kib: 64 * 1024, ..Default::default() };
        let mut store = match password {
            None => Store::create(&info.db, opts)?,
            Some((pw, None)) => Store::create_encrypted(&info.db, opts, pw)?,
            Some((pw, Some(kdf))) => Store::create_encrypted_with(&info.db, opts, pw, kdf)?,
        };
        store.create_page(None, &folio_i18n::tr!("shell-misc-welcome-page"))?;
        store.checkpoint()?;
        if password.is_some() {
            crate::keys::remember(&info.db, store.data_key()?);
        }
        let recovery = if password.is_some() && want_recovery { Some(store.add_recovery_key()?) } else { None };
        Ok(recovery)
    })();
    match result {
        Ok(recovery) => {
            crate::nbmeta::set_icon(&info.dir, icon);
            Ok(CreatedNotebook { info, recovery })
        }
        Err(e) => {
            // Only ever remove the folder this call just created inside our own data dir.
            crate::keys::forget(&info.db);
            crate::diag::error("notebook: could not create notebook; removing what was made", &[("encrypted", password.is_some().into()), ("error", crate::diag::err(&e))]);
            if let Err(r) = std::fs::remove_dir_all(&info.dir) {
                crate::diag::warn("notebook: could not delete the half-made notebook folder", &[("dir", info.dir.as_path().into()), ("error", crate::diag::err(&r))]);
            }
            Err(e)
        }
    }
}

fn new_store(db: &Path) -> Result<Store> {
    Store::create(db, StoreOptions { synchronous: Synchronous::Normal, actor: "folio-app".into(), cache_kib: 64 * 1024, ..Default::default() })
}

/// Find the old-app vault whose display name is `name` (read-only).
fn find_old_vault(name: &str) -> Result<PathBuf> {
    let dir = folio_core::default_vaults_dir().ok_or_else(|| anyhow!("no old-app vaults folder found"))?;
    for repo in folio_core::discover_vaults(&dir) {
        let Ok(v) = Vault::open(&repo) else { continue };
        if v.display_name().is_some_and(|n| n.eq_ignore_ascii_case(name)) {
            return Ok(repo);
        }
    }
    bail!("no old-app vault with that display name")
}

fn import_into_new_notebook(data: &Path, repo: &Path, name_hint: Option<String>) -> Result<NotebookInfo> {
    let vault = Vault::open(repo)?;
    let name = vault
        .display_name()
        .or(name_hint)
        .or_else(|| repo.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "Imported notebook".into());
    let info = notebooks::create(data, &name)?;
    let result = (|| -> Result<()> {
        let mut store = new_store(&info.db)?;
        let rep = store.import_v1(repo)?;
        store.checkpoint()?;
        crate::diag::info("import: notebook imported into a new notebook", &[("pages", rep.pages.into()), ("blocks", rep.blocks.into()), ("ms", crate::diag::ms(rep.elapsed)), ("pages_not_loaded", rep.pages_load_failed.into()), ("empty_or_duplicate_ids", rep.duplicate_or_empty_block_ids.into())]);
        Ok(())
    })();
    if let Err(e) = result {
        crate::diag::error("import: import failed; removing the half-made notebook", &[("source", repo.into()), ("error", crate::diag::err(&e))]);
        // Only ever remove the folder this call just created inside our own data dir.
        if let Err(r) = std::fs::remove_dir_all(&info.dir) {
            crate::diag::warn("import: could not delete the half-made notebook", &[("dir", info.dir.as_path().into()), ("error", crate::diag::err(&r))]);
        }
        return Err(e);
    }
    Ok(info)
}

/// The guided migration from the old app («Folio anterior»): a NEW notebook made from the old
/// notebook `old` (left untouched). `key`: from `folio_store::oldvault::unlock_old_vault` (needed
/// if `old.encrypted`; check the password with it first, so a wrong one creates nothing).
/// `new_password`: encrypt the new notebook with it (Argon2 calibrated for this machine), else it
/// is plain. Cancel or failure removes the half-made notebook. An encrypted one is left unlocked.
pub fn import_old_notebook(
    data: &Path,
    old: &folio_store::oldvault::OldVault,
    key: Option<&folio_store::oldvault::OldKey>,
    new_password: Option<&str>,
    progress: folio_store::oldvault::OldProgress,
) -> Result<(NotebookInfo, folio_store::ImportReport)> {
    import_old_notebook_with(data, old, key, new_password.map(|p| (p, None)), progress)
}

/// [`import_old_notebook`] with explicit KDF parameters for the new notebook (tests).
pub fn import_old_notebook_with(
    data: &Path,
    old: &folio_store::oldvault::OldVault,
    key: Option<&folio_store::oldvault::OldKey>,
    new_password: Option<(&str, Option<folio_store::KdfParams>)>,
    progress: folio_store::oldvault::OldProgress,
) -> Result<(NotebookInfo, folio_store::ImportReport)> {
    paths::guard_not_old_app_data(data).map_err(|e| anyhow!(e))?;
    std::fs::create_dir_all(data)?;
    let info = notebooks::create(data, &old.label())?;
    let encrypting = new_password.is_some();
    let result = (|| -> Result<folio_store::ImportReport> {
        let opts = StoreOptions { synchronous: Synchronous::Normal, actor: "folio-app".into(), cache_kib: 64 * 1024, ..Default::default() };
        let mut store = match new_password {
            None => Store::create(&info.db, opts)?,
            Some((pw, None)) => Store::create_encrypted(&info.db, opts, pw)?,
            Some((pw, Some(k))) => Store::create_encrypted_with(&info.db, opts, pw, k)?,
        };
        let rep = store.import_old_vault(old, key, progress)?;
        store.checkpoint()?;
        if new_password.is_some() {
            crate::keys::remember(&info.db, store.data_key()?);
        }
        Ok(rep)
    })();
    match result {
        Ok(rep) => Ok((info, rep)),
        Err(e) => {
            // Only ever remove the folder this call just created inside our own data dir.
            crate::keys::forget(&info.db);
            if e.downcast_ref::<folio_store::Cancelled>().is_some() {
                crate::diag::info("import: migration cancelled; removing the half-made notebook", &[]);
            } else {
                crate::diag::error("import: old-app notebook migration failed; removing the half-made notebook", &[("new_encrypted", encrypting.into()), ("error", crate::diag::err(&e))]);
            }
            if let Err(r) = std::fs::remove_dir_all(&info.dir) {
                crate::diag::warn("import: could not delete the half-made notebook", &[("dir", info.dir.as_path().into()), ("error", crate::diag::err(&r))]);
            }
            Err(e)
        }
    }
}

fn synthetic_notebook(data: &Path, pages: usize, blocks_per_page: usize, huge: Option<usize>) -> Result<NotebookInfo> {
    let label = match huge {
        Some(n) => format!("Synthetic {pages}p x {blocks_per_page}b + {n}-block page"),
        None => format!("Synthetic {pages}p x {blocks_per_page}b"),
    };
    let tmp = data.join(format!("tmp-synth-{}", crate::ids::uuid_v4()));
    let repo = tmp.join("repo");
    let spec = SynthSpec {
        pages,
        blocks_per_page,
        seed: 7,
        big_page_blocks: huge.unwrap_or(0),
        extra_block_pct: 0,
        bloat_tree_json_bytes: 0,
    };
    let t0 = Instant::now();
    generate_v1_vault(&repo, spec)?;
    let info = notebooks::create(data, &label)?;
    let result = (|| -> Result<()> {
        let mut store = new_store(&info.db)?;
        let rep = store.import_v1(&repo)?;
        store.checkpoint()?;
        crate::diag::info("notebook: synthetic notebook created", &[("pages", rep.pages.into()), ("blocks", rep.blocks.into()), ("ms", crate::diag::since(t0))]);
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    if let Err(e) = result {
        let _ = std::fs::remove_dir_all(&info.dir);
        return Err(e);
    }
    Ok(info)
}

fn empty_notebook(data: &Path) -> Result<NotebookInfo> {
    let info = notebooks::create(data, "My notebook")?;
    let mut store = new_store(&info.db)?;
    store.create_page(None, "Welcome")?;
    store.checkpoint()?;
    Ok(info)
}

/// Resolve the source to a notebook, open it, and spawn its writer.
pub fn open_notebook(startup: &Startup) -> Result<OpenedNotebook> {
    let t0 = Instant::now();
    let data = match &startup.data_dir {
        Some(d) => d.clone(),
        None => paths::data_dir().map_err(|e| anyhow!(e))?,
    };
    paths::guard_not_old_app_data(&data).map_err(|e| anyhow!(e))?;
    std::fs::create_dir_all(&data).with_context(|| format!("creating {}", data.display()))?;
    // Deleted notebooks older than 30 days go for good (the app starts, or switches notebook).
    for id in notebooks::purge_expired(&data, notebooks::now_ms()) {
        crate::diag::info("notebook: expired notebook deleted from the trash", &[("id", crate::diag::text(&id)), ("days", notebooks::TRASH_DAYS.into())]);
    }

    let existing = notebooks::list(&data);
    crate::diag::debug("notebook: notebooks found", &[("notebooks", existing.len().into()), ("data", data.as_path().into())]);
    let info = match &startup.source {
        Source::Stress(_) => bail!("stress mode has no notebook"),
        // FOLIO_SYNC_JOIN (debug builds, cloud_dev.rs): the notebook built from the server.
        Source::MostRecent => match crate::cloud_dev::joined_notebook(&data, &existing).as_ref().or(existing.first()) {
            Some(n) => n.clone(),
            // First run: the app shows the create-notebook flow (the old behaviour of silently
            // making a notebook stays available for scripts and tests through the environment).
            None if std::env::var_os("FOLIO_AUTO_NOTEBOOK").is_some() => empty_notebook(&data)?,
            None => return Err(NoNotebooks.into()),
        },
        Source::Notebook(key) => notebooks::find(&existing, key)
            .cloned()
            .ok_or_else(|| anyhow!("no notebook \"{key}\" in {}", data.display()))?,
        Source::Import(repo) => {
            if !repo.is_dir() {
                bail!("{} is not a directory", repo.display());
            }
            import_into_new_notebook(&data, repo, None)?
        }
        Source::ImportName(name) => {
            let repo = find_old_vault(name)?;
            import_into_new_notebook(&data, &repo, Some(name.clone()))?
        }
        Source::Synthetic { pages, blocks_per_page, huge_page } => {
            synthetic_notebook(&data, *pages, *blocks_per_page, *huge_page)?
        }
    };
    // An encrypted notebook without a key: the app shows the unlock screen (never a failure).
    if crate::keys::is_encrypted(&info.db) && !crate::keys::is_unlocked(&info.db) {
        crate::diag::info("notebook: encrypted and no key, asking for the password", &[("id", crate::diag::text(&info.id))]);
        return Err(NeedsPassword { info }.into());
    }
    notebooks::touch(&info);
    // FOLIO_SYNC_DEV (debug builds): into the cloud before the connections below open, so they act
    // as the account (cloud_dev.rs).
    crate::cloud_dev::publish_if_needed(&data, &info);

    let t1 = Instant::now();
    let reader = open_reader(&info.db)?;
    let tree = reader.page_tree()?;
    let tree_elapsed = t1.elapsed();
    let largest_page = if startup.open_largest { reader.largest_page()?.map(|(id, _)| id) } else { None };
    let panel_open = reader.kv_get("ui.side_panel_open")?.map(|v| v.as_slice() == b"1");
    // Lenient: a notebook that cannot say which rows were open opens with them closed.
    let expanded = reader.kv_get(crate::tree_state::KEY).ok().flatten().map(|b| crate::tree_state::decode(&b)).unwrap_or_default();
    let notebook_prefs = reader.kv_get(crate::notebook_prefs::KEY).ok().flatten();
    let writer = WriterHandle::spawn(&info.db, WriterOptions::default()).inspect_err(|e| {
        crate::diag::error("notebook: could not start the writer", &[("id", crate::diag::text(&info.id)), ("error", crate::diag::err(e))]);
    })?;
    crate::diag::info("notebook: opened", &[("id", crate::diag::text(&info.id)), ("pages", tree.len().into()), ("encrypted", crate::keys::is_encrypted(&info.db).into()), ("tree_ms", crate::diag::ms(tree_elapsed)), ("ms", crate::diag::since(t0))]);
    Ok(OpenedNotebook {
        info,
        tree,
        writer,
        largest_page,
        reader: Arc::new(Mutex::new(reader)),
        elapsed: t0.elapsed(),
        tree_elapsed,
        data_dir: data,
        panel_open,
        expanded,
        notebook_prefs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn startup(data: &Path, source: Source) -> Startup {
        Startup { source, open_largest: true, data_dir: Some(data.to_path_buf()) }
    }

    #[test]
    fn first_run_asks_for_the_create_flow() {
        let d = TempDir::new().unwrap();
        let e = open_notebook(&startup(d.path(), Source::MostRecent)).err().expect("no notebook yet");
        assert!(e.downcast_ref::<NoNotebooks>().is_some(), "{e:#}");
        assert!(notebooks::list(d.path()).is_empty());
    }

    #[test]
    fn a_created_notebook_opens_and_is_reused() {
        let d = TempDir::new().unwrap();
        create_notebook(d.path(), "Mi libreta", "leaf", None, false).unwrap();
        let a = open_notebook(&startup(d.path(), Source::MostRecent)).unwrap();
        assert_eq!(a.tree.len(), 1);
        let b = open_notebook(&startup(d.path(), Source::MostRecent)).unwrap();
        assert_eq!(a.info.id, b.info.id);
        assert_eq!(notebooks::list(d.path()).len(), 1);
        assert!(b.largest_page.is_some());
    }

    #[test]
    fn synthetic_and_huge_page_notebooks() {
        let d = TempDir::new().unwrap();
        let n = open_notebook(&startup(
            d.path(),
            Source::Synthetic { pages: 20, blocks_per_page: 5, huge_page: Some(300) },
        ))
        .unwrap();
        assert!(!n.tree.is_empty());
        let r = open_reader(&n.info.db).unwrap();
        let (id, count) = r.largest_page().unwrap().unwrap();
        assert_eq!(count, 300);
        assert_eq!(n.largest_page.as_deref(), Some(id.as_str()));
        // the temp repo is gone; only the notebook remains
        let left: Vec<_> = std::fs::read_dir(d.path()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left.len(), 1, "{left:?}");
        // most recent is the new one
        let again = open_notebook(&startup(d.path(), Source::MostRecent)).unwrap();
        assert_eq!(again.info.id, n.info.id);
    }

    #[test]
    fn import_creates_a_new_notebook_and_never_modifies_the_source() {
        let d = TempDir::new().unwrap();
        let src = TempDir::new().unwrap();
        let repo = src.path().join("repo");
        generate_v1_vault(&repo, SynthSpec { pages: 5, blocks_per_page: 4, seed: 3, ..Default::default() }).unwrap();
        let snapshot = |p: &Path| {
            let mut v: Vec<(String, u64)> = Vec::new();
            fn walk(p: &Path, v: &mut Vec<(String, u64)>) {
                for e in std::fs::read_dir(p).unwrap().flatten() {
                    let path = e.path();
                    if path.is_dir() {
                        walk(&path, v);
                    } else {
                        v.push((path.display().to_string(), std::fs::metadata(&path).unwrap().len()));
                    }
                }
            }
            walk(p, &mut v);
            v.sort();
            v
        };
        let before = snapshot(&repo);
        let n = open_notebook(&startup(d.path(), Source::Import(repo.clone()))).unwrap();
        assert_eq!(snapshot(&repo), before);
        let r = open_reader(&n.info.db).unwrap();
        assert_eq!(r.counts().unwrap().pages, 5);
        assert_eq!(n.info.name, "Synthetic");
        // importing again makes another notebook, never reuses
        let n2 = open_notebook(&startup(d.path(), Source::Import(repo))).unwrap();
        assert_ne!(n.info.id, n2.info.id);
        assert!(open_notebook(&startup(d.path(), Source::Import(d.path().join("missing")))).is_err());
        // failed import leaves no half-made notebook behind
        assert_eq!(notebooks::list(d.path()).len(), 2);
    }

    #[test]
    fn old_encrypted_notebook_becomes_a_new_encrypted_one_and_cancel_leaves_nothing() {
        use folio_store::oldvault::{OldStage, find_old_vaults, unlock_old_vault};
        let fx = Path::new(env!("CARGO_MANIFEST_DIR")).join("../store/tests/fixtures/old_vaults");
        let old = find_old_vaults(&fx).into_iter().find(|v| v.id == "v1-hardened").unwrap();
        let pw = "Contraseña de prueba ñandú 🦜 42";
        let key = unlock_old_vault(&old, pw).unwrap();
        let d = TempDir::new().unwrap();
        let fast = Some(folio_store::KdfParams::insecure_fast_for_tests());
        // cancelled while the pages go in: no notebook is left
        let e = import_old_notebook_with(d.path(), &old, Some(&key), Some((pw, fast)), &mut |st, _, _| st != OldStage::Pages).err().unwrap();
        assert!(e.is::<folio_store::Cancelled>(), "{e:#}");
        assert!(notebooks::list(d.path()).is_empty());
        let (info, rep) = import_old_notebook_with(d.path(), &old, Some(&key), Some((pw, fast)), &mut |_, _, _| true).unwrap();
        assert_eq!((rep.pages, info.name.as_str()), (6, "Migrada al árbol"));
        assert!(crate::keys::is_encrypted(&info.db));
        let n = open_notebook(&startup(d.path(), Source::Notebook(info.id.clone()))).unwrap();
        assert_eq!(n.tree.len(), 5);
        crate::keys::forget(&info.db);
    }

    #[test]
    fn named_notebook_lookup() {
        let d = TempDir::new().unwrap();
        create_notebook(d.path(), "My notebook", "leaf", None, false).unwrap();
        let a = open_notebook(&startup(d.path(), Source::MostRecent)).unwrap();
        let b = open_notebook(&startup(d.path(), Source::Notebook("my NOTEBOOK".into()))).unwrap();
        assert_eq!(a.info.id, b.info.id);
        assert!(open_notebook(&startup(d.path(), Source::Notebook("nope".into()))).is_err());
    }
}
