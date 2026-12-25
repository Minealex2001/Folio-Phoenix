//! «Descargar mis datos»: a folder with a backup (`.foliobackup`) of each notebook the account owns, and what
//! the server knows of the account as a JSON file.
//!
//! A notebook that is on this computer is brought up to date first (another device may have written in it) and
//! copied from here; the others come down to a folder of their own that goes away after. What could not be
//! brought up to date is copied as it is here, and said. A notebook with its own password stays encrypted; one
//! that is not on this computer cannot be copied, because opening it needs that password.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use web_time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use folio_cloud_proto::Uuid;
use folio_i18n::tr;
use folio_store::Store;
use folio_store::backup;
use folio_sync::{Account, CloudNotebook, Engine};

use super::live::store_opts;
use super::notebooks::{Half, joining_dir};
use crate::notebooks::{self, NotebookInfo};

/// Without any news for this long, a notebook is copied as it is.
const STALL: Duration = Duration::from_secs(60);

/// A notebook to copy, and the one on this computer, if it is.
#[derive(Clone, Debug)]
pub struct Pick {
    pub nb: CloudNotebook,
    pub name: String,
    pub here: Option<NotebookInfo>,
}

/// What is told while it goes: which one (`None`: the account's file) and how far of everything.
pub type Tell = Arc<dyn Fn(Option<&str>, f32) + Send + Sync>;

#[derive(Debug, Default)]
pub struct Done {
    pub folder: PathBuf,
    /// Copied, but maybe without the last changes.
    pub behind: Vec<String>,
    /// Not copied.
    pub failed: Vec<String>,
}

/// Raises the flag when dropped: what runs on other threads stops with whoever waited for it.
struct Stop(Arc<AtomicBool>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The folder being filled: it goes away unless it is finished. Only ever the one [`run`] just made.
struct Unfinished(Option<PathBuf>);

impl Drop for Unfinished {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            // The thread writing in it ends in a moment.
            crate::threads::spawn(move || {
                for _ in 0..50 {
                    match folio_store::fs::remove_dir_all(&dir) {
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => std::thread::sleep(Duration::from_millis(200)),
                        _ => return,
                    }
                }
                crate::diag::warn("cloud: an unfinished download stays", &[("dir", dir.as_path().into())]);
            });
        }
    }
}

/// Copy `picks` and the account into a new folder in `into`. Dropping it stops it and takes the folder away.
pub async fn run(account: Arc<Account>, engine: Arc<Engine>, data: PathBuf, into: PathBuf, picks: Vec<Pick>, offset_ms: i64, tell: Tell) -> Result<Done> {
    crate::paths::guard_not_old_app_data(&into).map_err(|e| anyhow!(e))?;
    let stamp = crate::backups::file_stamp(crate::keys::now_ms(), offset_ms);
    let folder = into.join(tr!("cloud-yours-export-folder", date = stamp.as_str()));
    folio_store::fs::create_dir(&folder).with_context(|| format!("creating {}", folder.display()))?;
    let mut half = Unfinished(Some(folder.clone()));
    let stop = Arc::new(AtomicBool::new(false));
    let _stop = Stop(stop.clone());

    // The account first: if the server does not answer there is no use in going on.
    tell(None, 0.);
    let file = with_names(&account.export().await?, &account.notebooks().await?)?;
    folio_store::fs::write(folder.join(tr!("cloud-yours-export-file")), file)?;

    let mut done = Done { folder: folder.clone(), ..Default::default() };
    let n = picks.len().max(1) as f32;
    for (i, p) in picks.into_iter().enumerate() {
        let name = p.name.clone();
        let part: Arc<dyn Fn(f32) + Send + Sync> = {
            let (tell, name) = (tell.clone(), name.clone());
            Arc::new(move |f: f32| tell(Some(&name), (i as f32 + f.clamp(0., 1.)) / n))
        };
        part(0.);
        match one(&account, &engine, &data, &folder, p, &stamp, stop.clone(), part).await {
            Ok(true) => {}
            Ok(false) => done.behind.push(name),
            Err(e) => {
                crate::diag::error("cloud: could not download a notebook", &[("error", crate::diag::err(&e))]);
                done.failed.push(name);
            }
        }
    }
    half.0 = None;
    crate::diag::info("cloud: the account's data was downloaded", &[("behind", done.behind.len().into()), ("failed", done.failed.len().into())]);
    Ok(done)
}

/// The server knows the notebooks by their id: their names are added here.
fn with_names(json: &[u8], nbs: &[CloudNotebook]) -> Result<Vec<u8>> {
    let mut v: serde_json::Value = serde_json::from_slice(json).context("the server's answer")?;
    for n in v["notebooks"].as_array_mut().into_iter().flatten() {
        let id: Option<Uuid> = n["id"].as_str().and_then(|s| s.parse().ok());
        if let Some(name) = nbs.iter().find(|c| Some(c.id) == id).and_then(|c| c.name.as_ref()) {
            n["name"] = name.as_str().into();
        }
    }
    Ok(serde_json::to_vec_pretty(&v)?)
}

/// Copy one. False: it may lack the last changes.
#[allow(clippy::too_many_arguments)]
async fn one(account: &Account, engine: &Arc<Engine>, data: &Path, folder: &Path, p: Pick, stamp: &str, stop: Arc<AtomicBool>, tell: Arc<dyn Fn(f32) + Send + Sync>) -> Result<bool> {
    let id = p.nb.id;
    let (db, _half, current) = match &p.here {
        Some(n) => {
            let db = n.db.clone();
            let locked = crate::keys::is_encrypted(&db) && !crate::keys::is_unlocked(&db);
            let current = if locked {
                false
            } else {
                let store = folio_sync::rt::spawn_blocking(move || crate::keys::open_store(&db, store_opts())).await??;
                settle(account, engine, id, Arc::new(Mutex::new(store)), &tell).await
            };
            (n.db.clone(), None, current)
        }
        None if p.nb.own_password => bail!("its password is needed"),
        None => {
            let made = notebooks::create(&joining_dir(data), &p.name)?;
            let half = Half(made.clone());
            let t = tell.clone();
            let progress = Arc::new(move |d: u64, all: u64| t(0.5 * d as f32 / all.max(1) as f32));
            let store = account.join_with_progress(id, None, &made.db, store_opts(), progress).await?;
            let current = settle(account, engine, id, store, &tell).await;
            (made.db.clone(), Some(half), current)
        }
    };
    tell(0.6);
    let (folder, stamp, name) = (folder.to_path_buf(), stamp.to_string(), p.name);
    folio_sync::rt::spawn_blocking(move || {
        let dek = crate::keys::key_of(&db);
        let src = backup::BackupSource { db: &db, dek: dek.as_ref(), notebook_id: &id.to_string(), notebook_name: &name, app_version: env!("CARGO_PKG_VERSION") };
        let step = |ph, d: u64, all: u64| {
            let f = d as f32 / all.max(1) as f32;
            tell(if ph == backup::Phase::Copying { 0.6 + 0.3 * f } else { 0.9 + 0.1 * f });
        };
        backup::create_backup(&src, &folder, crate::keys::now_ms(), &stamp, &step, &stop)
    })
    .await??;
    Ok(current)
}

/// Bring `store` up to date, its attachments too, and let go of it. False if it could not be.
async fn settle(account: &Account, engine: &Arc<Engine>, id: Uuid, store: Arc<Mutex<Store>>, tell: &Arc<dyn Fn(f32) + Send + Sync>) -> bool {
    // The open one is in the engine already, and must stay there.
    let mine = (!engine.status().borrow().notebooks.contains_key(&id)).then(|| engine.ticket());
    let r = async {
        if let Some(t) = mine {
            account.attach_as(engine, t, store.clone(), None).await?;
        }
        engine.nudge();
        wait(engine, id, &store, tell).await
    }
    .await;
    if let Some(t) = mine {
        let _ = engine.detach_as(id, t).await;
        // What was reading it on another thread ends by itself.
        while Arc::strong_count(&store) > 1 {
            folio_sync::rt::sleep(Duration::from_millis(2)).await;
        }
    }
    r.inspect_err(|e| crate::diag::warn("cloud: a notebook is copied as it is here", &[("error", crate::diag::err(e))])).is_ok()
}

async fn wait(engine: &Engine, id: Uuid, store: &Arc<Mutex<Store>>, tell: &Arc<dyn Fn(f32) + Send + Sync>) -> Result<()> {
    let status = engine.status();
    let (mut last, mut since, mut most) = (None, web_time::Instant::now(), 0);
    loop {
        let n = status.borrow().notebooks.get(&id).cloned().context("the engine let go of it")?;
        if let Some(e) = &n.error {
            bail!("{e}");
        }
        let s = store.clone();
        let missing = folio_sync::rt::spawn_blocking(move || missing(&s.lock().unwrap_or_else(|e| e.into_inner()))).await??;
        if n.caught_up && n.pending_changes == 0 && missing == 0 {
            return Ok(());
        }
        most = most.max(missing);
        if missing > 0 {
            tell(0.5 + 0.1 * (1. - missing as f32 / most as f32));
        }
        let now = Some((n.cursor, n.pending_changes, missing));
        if now != last {
            (last, since) = (now, web_time::Instant::now());
        } else if since.elapsed() > STALL {
            bail!("no news for {} s ({} changes to send, {missing} attachments missing)", STALL.as_secs(), n.pending_changes);
        }
        folio_sync::rt::sleep(Duration::from_millis(100)).await;
    }
}

/// Attachments its blocks (and the conversations with Quill) show and it does not have.
fn missing(s: &Store) -> Result<usize> {
    let mut n = 0;
    let own = s.sync_own_pictures()?.into_iter().map(|p| p.0);
    for h in s.sync_attachments_referenced()?.into_iter().chain(own) {
        n += usize::from(s.attachment_info(&h)?.is_none());
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accounts_file_has_the_names() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let nb = |id, name: Option<&str>| CloudNotebook { id, name: name.map(Into::into), own_password: false, owned: true, team: None, bytes: 0, changed_ms: None };
        let json = serde_json::json!({ "account": {}, "notebooks": [{ "id": a, "bytes": 3 }, { "id": b }] }).to_string();
        let v: serde_json::Value = serde_json::from_slice(&with_names(json.as_bytes(), &[nb(a, Some("Casa")), nb(b, None)]).unwrap()).unwrap();
        assert_eq!((v["notebooks"][0]["name"].as_str(), v["notebooks"][0]["bytes"].as_u64()), (Some("Casa"), Some(3)));
        assert!(v["notebooks"][1].get("name").is_none());
        assert!(with_names(b"no", &[]).is_err());
    }

    #[test]
    fn an_unfinished_folder_goes_away() {
        let d = tempfile::TempDir::new().unwrap();
        let (gone, kept) = (d.path().join("a"), d.path().join("b"));
        for p in [&gone, &kept] {
            folio_store::fs::create_dir(p).unwrap();
            folio_store::fs::write(p.join("x"), b"x").unwrap();
        }
        drop(Unfinished(Some(gone.clone())));
        let mut k = Unfinished(Some(kept.clone()));
        k.0 = None;
        drop(k);
        for _ in 0..100 {
            if !folio_store::fs::exists(&gone) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!folio_store::fs::exists(&gone) && folio_store::fs::exists(&kept.join("x")));
    }
}
