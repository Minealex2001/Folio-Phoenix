//! A notebook into the cloud, out of it, and from it to this computer. These need the notebook's file for
//! themselves: the window lets go of it (as an in-place encryption does) and opens it again after.
//!
//! The notebook's file says which cloud notebook it is (kv `local.sync.notebook`), but an encrypted one that
//! is locked cannot be read, so a small `cloud.json` next to it repeats the id (it is no secret: the server
//! knows it). It is written when the notebook opens, goes with the folder to the trash and back, and a backup
//! does not carry it: a restored copy is another notebook.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, Result};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::recovery::RecoveryKey;
use folio_sync::{Account, CloudNotebook, Unlock};
use gpui::prelude::*;
use gpui::{Context, Task};
use zeroize::Zeroizing;

use super::live::store_opts;
use super::{Cloud, CloudEvent};
use crate::app::FolioApp;
use crate::notebooks::{self, NotebookInfo};

/// What opens a notebook with its own password.
pub enum NotebookUnlock {
    Password(Zeroizing<String>),
    /// Its recovery key, and the password it will have on this computer.
    Recovery { key: RecoveryKey, password: Zeroizing<String> },
}

impl FolioApp {
    /// «Sincronizar esta libreta» on: put the open notebook in the cloud and open it again. An encrypted one
    /// needs its password (it protects the notebook in the cloud too), and gives a recovery key to show once.
    pub(crate) fn cloud_publish_open(&mut self, password: Option<Zeroizing<String>>, cx: &mut Context<Self>) -> Task<Result<Option<RecoveryKey>>> {
        let Some((db, account)) = self.db.clone().zip(self.cloud.read(cx).account()) else {
            return Task::ready(Err(anyhow::anyhow!("no notebook or no account")));
        };
        if self.in_memory || crate::keys::is_encrypted(&db) != password.is_some() {
            return Task::ready(Err(folio_sync::AccountError::NeedsNotebookPassword.into()));
        }
        let name = self.notebook_name.to_string();
        self.exclusive(cx, async move {
            if let Some(pw) = &password {
                // The one that opens it here, not a typo that would only be found out on another device.
                crate::keys::unlock_with_password(&db, pw)?;
            }
            let store = Arc::new(Mutex::new(crate::keys::open_store(&db, store_opts())?));
            let (id, _, key) = account.publish(store, password.as_ref().map(|p| p.as_bytes()), password.is_some()).await?;
            note_link(&db, Some(id));
            if let Err(e) = account.name_notebook(id, &name).await {
                crate::diag::warn("cloud: the notebook is in the cloud without its name", &[("error", crate::diag::err(&e))]);
            }
            Ok(key)
        })
    }

    /// «Sincronizar esta libreta» off: it stays here, and in the cloud as it was.
    pub(crate) fn cloud_unlink_open(&mut self, cx: &mut Context<Self>) -> Task<Result<()>> {
        let Some((db, account)) = self.db.clone().zip(self.cloud.read(cx).account()) else {
            return Task::ready(Err(anyhow::anyhow!("no notebook or no account")));
        };
        self.exclusive(cx, async move {
            unlink(&account, &db).await
        })
    }

    /// The person deleted this notebook from the cloud: its copies on this computer stop syncing now (a
    /// locked one cannot be written; it says so when it opens). The open one waits while something else has
    /// its file: a recording, or an encryption in place.
    pub(crate) fn cloud_forget_deleted(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let cloud = self.cloud.clone();
        cx.spawn(async move |this, cx| {
            loop {
                let copies = cloud.update(cx, |c, cx| c.local_copies(cx)).await;
                let copies = copies.into_iter().filter(|c| c.0 == id).map(|c| c.1.db).collect();
                let Ok(false) = this.update(cx, |this, cx| this.unlink_deleted(copies, cx)) else { return };
                while this.read_with(cx, |this, _| this.notebook_in_use()).unwrap_or(false) {
                    cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                }
            }
        })
        .detach();
    }

    /// Something is working with the open notebook's file that must not be cut short.
    fn notebook_in_use(&self) -> bool {
        self.sec.busy || self.meet.busy()
    }

    /// Unlink these copies, but the open one if it is in use: then it is `false`.
    fn unlink_deleted(&mut self, copies: Vec<PathBuf>, cx: &mut Context<Self>) -> bool {
        let copies = copies.into_iter().filter(|db| !crate::keys::is_encrypted(db) || crate::keys::is_unlocked(db)).collect();
        let (closed, open) = split_copies(copies, self.db.as_deref(), self.notebook_in_use());
        if let Some(account) = self.cloud.read(cx).account().filter(|_| !closed.is_empty()) {
            let t = self.cloud.update(cx, |c, cx| {
                closed.iter().for_each(|db| c.reserve(db));
                let dbs = closed.clone();
                let t = c.run(
                    async move {
                        for db in dbs {
                            unlink(&account, &db).await?;
                        }
                        Ok(())
                    },
                    cx,
                );
                cx.spawn(async move |this, cx| {
                    let r = t.await;
                    this.update(cx, |c, _| closed.iter().for_each(|db| c.unreserve(db))).ok();
                    r
                })
            });
            log_unlink(t, cx);
        }
        if open == OpenCopy::Free {
            let t = self.cloud_unlink_open(cx);
            log_unlink(t, cx);
        }
        open != OpenCopy::InUse
    }

    /// The password of the open notebook changed on this computer: change it in the cloud too, if the
    /// notebook has its own there.
    pub(crate) fn cloud_password_changed(&mut self, password: Zeroizing<String>, cx: &mut Context<Self>) {
        let Some((id, account)) = ({
            let c = self.cloud.read(cx);
            c.open_notebook().and_then(|o| o.cloud).zip(c.account())
        }) else {
            return;
        };
        let password = Arc::new(password);
        let pw = password.clone();
        let t = self.cloud.update(cx, |c, cx| {
            c.run(
                async move {
                    if account.notebooks().await?.iter().any(|n| n.id == id && n.own_password) {
                        account.set_notebook_password(id, pw.as_bytes()).await?;
                    }
                    Ok(())
                },
                cx,
            )
        });
        cx.spawn(async move |this, cx| {
            let Err(e) = t.await else { return };
            this.update(cx, |this, cx| {
                if e.downcast_ref() == Some(&folio_sync::AccountError::ConfirmPassword) {
                    let again = move |a: &mut FolioApp, cx: &mut Context<FolioApp>| a.cloud_password_changed(password.as_ref().clone(), cx);
                    return this.cloud_confirm_password(Box::new(again), cx);
                }
                crate::diag::warn("cloud: the notebook keeps its old password in the cloud", &[("error", crate::diag::err(&e))]);
                this.toast_error(folio_i18n::tr!("cloud-set-password-not-changed"), cx);
            })
            .ok();
        })
        .detach();
    }

    /// Run `f` with no connection of the window to the open notebook, then open it again, as it was.
    fn exclusive<T: Send + 'static>(&mut self, cx: &mut Context<Self>, f: impl Future<Output = Result<T>> + Send + 'static) -> Task<Result<T>> {
        self.sec.busy = true;
        self.sec.saved = Some(crate::lock_app::SavedSession::of(&self.tabs));
        self.release_connections(cx);
        let t = self.cloud.update(cx, |c, cx| c.run(f, cx));
        // Detached from the caller: the notebook comes back whatever happens to the dialog that asked.
        let (tx, rx) = tokio::sync::oneshot::channel();
        cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| {
                this.sec.busy = false;
                this.reopen_converted(cx);
            })
            .ok();
            let _ = tx.send(r);
        })
        .detach();
        cx.background_spawn(async move { rx.await.context("the window closed")? })
    }

    /// Bring a notebook of the account to this computer (one already here is only returned). `progress`:
    /// bytes done and total. Open it with `switch_notebook`.
    pub(crate) fn cloud_join(&mut self, nb: CloudNotebook, unlock: Option<NotebookUnlock>, progress: Arc<dyn Fn(u64, u64) + Send + Sync>, cx: &mut Context<Self>) -> Task<Result<NotebookInfo>> {
        self.cloud.update(cx, |c, cx| {
            let Some(account) = c.account() else { return Task::ready(Err(anyhow::anyhow!("no account"))) };
            let data = c.data_dir().to_path_buf();
            let t = c.run(async move { join(&account, &data, nb, unlock, progress).await }, cx);
            cx.emit(CloudEvent::Status);
            t
        })
    }
}

impl Cloud {
    /// The local copies of the account's notebooks: cloud id and notebook, encrypted or not.
    pub fn local_copies(&self, cx: &Context<Self>) -> Task<Vec<(Uuid, NotebookInfo)>> {
        let data = self.data_dir().to_path_buf();
        cx.background_spawn(async move { local_copies(&data) })
    }
}

/// The open notebook among the copies of a deleted one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpenCopy {
    /// It is none of them.
    None,
    Free,
    /// Its file must be left alone for now.
    InUse,
}

/// The copies that are not open, and how the open one is.
fn split_copies(copies: Vec<PathBuf>, open: Option<&Path>, in_use: bool) -> (Vec<PathBuf>, OpenCopy) {
    let (mine, closed): (Vec<_>, Vec<_>) = copies.into_iter().partition(|db| Some(db.as_path()) == open);
    let open = match (mine.is_empty(), in_use) {
        (true, _) => OpenCopy::None,
        (false, false) => OpenCopy::Free,
        (false, true) => OpenCopy::InUse,
    };
    (closed, open)
}

fn log_unlink(t: Task<Result<()>>, cx: &mut Context<FolioApp>) {
    cx.spawn(async move |_, _| {
        if let Err(e) = t.await {
            crate::diag::warn("cloud: could not unlink a deleted notebook", &[("error", crate::diag::err(&e))]);
        }
    })
    .detach();
}

async fn unlink(account: &Account, db: &Path) -> Result<()> {
    let store = Arc::new(Mutex::new(crate::keys::open_store(db, store_opts())?));
    account.unlink(store).await?;
    note_link(db, None);
    Ok(())
}

fn link_file(dir: &Path) -> PathBuf {
    dir.join("cloud.json")
}

/// Write down (or forget) which cloud notebook the one at `db` is. Best effort: it is written again the next
/// time the notebook opens.
pub(super) fn note_link(db: &Path, id: Option<Uuid>) {
    let Some(dir) = db.parent() else { return };
    if read_link(dir) == id {
        return;
    }
    let f = link_file(dir);
    let r = match id {
        Some(id) => std::fs::write(&f, serde_json::json!({ "notebook": id.to_string() }).to_string()),
        None => std::fs::remove_file(&f),
    };
    if let Err(e) = r.or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }) {
        crate::diag::warn("cloud: could not note which notebook this is", &[("error", crate::diag::err(&e))]);
    }
}

fn read_link(dir: &Path) -> Option<Uuid> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(link_file(dir)).ok()?).ok()?;
    v.get("notebook")?.as_str()?.parse().ok()
}

fn local_copies(data: &Path) -> Vec<(Uuid, NotebookInfo)> {
    notebooks::list(data).into_iter().filter_map(|n| Some((read_link(&n.dir)?, n))).collect()
}

/// The copy of a cloud notebook in the notebook trash.
pub(super) fn in_trash(data: &Path, id: Uuid) -> Option<String> {
    notebooks::list_trash(data).into_iter().find(|t| read_link(&t.dir) == Some(id)).map(|t| t.id)
}

/// Where notebooks are built while they come down: out of the list until they are whole.
pub(super) fn joining_dir(data: &Path) -> PathBuf {
    data.join("cloud").join("joining")
}

/// What a download that was cut short by closing Folio left behind.
pub(super) fn clear_unfinished(data: &Path) {
    let dir = joining_dir(data);
    if dir.is_dir()
        && let Err(e) = std::fs::remove_dir_all(&dir)
    {
        crate::diag::warn("cloud: could not clear unfinished downloads", &[("error", crate::diag::err(&e))]);
    }
}

async fn join(account: &Account, data: &Path, nb: CloudNotebook, unlock: Option<NotebookUnlock>, progress: Arc<dyn Fn(u64, u64) + Send + Sync>) -> Result<NotebookInfo> {
    let id = nb.id;
    let here = {
        let data = data.to_path_buf();
        tokio::task::spawn_blocking(move || {
            if let Some((_, n)) = local_copies(&data).into_iter().find(|(i, _)| *i == id) {
                return Ok(Some(n));
            }
            // In the notebook trash: that one comes back, instead of a second copy next to it.
            let Some(trashed) = in_trash(&data, id) else { return Ok(None) };
            notebooks::restore_from_trash(&data, &trashed)?;
            anyhow::Ok(notebooks::list(&data).into_iter().find(|n| n.id == trashed))
        })
        .await??
    };
    if let Some(n) = here {
        return Ok(n);
    }
    crate::paths::guard_not_old_app_data(data).map_err(|e| anyhow::anyhow!(e))?;
    let name = nb.name.clone().unwrap_or_else(|| folio_i18n::tr!("data-notebooks-synced-name"));
    let made = notebooks::create(&joining_dir(data), &name)?;
    // Whatever stops it (an error, or the person cancelling, which drops this future) leaves nothing half made.
    let _half = Half(made.clone());
    let u = match &unlock {
        None => None,
        Some(NotebookUnlock::Password(p)) => Some(Unlock::Password(p.as_bytes())),
        Some(NotebookUnlock::Recovery { key, .. }) => Some(Unlock::Recovery(key)),
    };
    drop(account.join_with_progress(id, u, &made.db, store_opts(), progress).await?);
    let data = data.to_path_buf();
    // Not cancelled from here on: it takes a moment and leaves the notebook whole.
    let info = tokio::task::spawn_blocking(move || finish_join(&data, &made, id, unlock)).await??;
    crate::diag::info("cloud: notebook brought from the cloud", &[("id", crate::diag::text(&info.id))]);
    Ok(info)
}

/// Protect a notebook that came down with its own password, and put it among the others.
fn finish_join(data: &Path, made: &NotebookInfo, id: Uuid, unlock: Option<NotebookUnlock>) -> Result<NotebookInfo> {
    let password = unlock.map(|u| match u {
        NotebookUnlock::Password(p) | NotebookUnlock::Recovery { password: p, .. } => p,
    });
    if let Some(p) = &password {
        let r = crate::keys::encrypt(&made.db, p);
        crate::keys::forget(&made.db);
        r?;
    }
    note_link(&made.db, Some(id));
    // It must not become the one Folio opens at start.
    notebooks::mark_unopened(made)?;
    let dir = crate::paths::notebooks_dir(data).join(&made.id);
    std::fs::create_dir_all(crate::paths::notebooks_dir(data))?;
    // Windows may hold a file a moment longer (an antivirus, the search index).
    let mut tries = 0;
    while let Err(e) = std::fs::rename(&made.dir, &dir) {
        tries += 1;
        if tries == 20 {
            return Err(e).context("putting the notebook among the others");
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let info = NotebookInfo { db: dir.join("notebook.db"), dir, last_opened_ms: 0, ..made.clone() };
    if let Some(p) = &password {
        // The password was just typed: «Abrir» does not ask for it again.
        if let Err(e) = crate::keys::unlock_with_password(&info.db, p) {
            crate::diag::warn("cloud: a notebook that came down did not open with its password", &[("error", crate::diag::err(&e))]);
        }
    }
    Ok(info)
}

/// The folder a notebook is built in: goes away unless it was moved to its place. Only ever the folder
/// `join` just made under [`joining_dir`].
pub(super) struct Half(pub(super) NotebookInfo);

impl Drop for Half {
    fn drop(&mut self) {
        let dir = self.0.dir.clone();
        if !dir.exists() {
            return;
        }
        // A cancelled download may still be writing: its last call ends in a moment.
        std::thread::spawn(move || {
            for _ in 0..50 {
                match std::fs::remove_dir_all(&dir) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => std::thread::sleep(std::time::Duration::from_millis(200)),
                    _ => return,
                }
            }
            crate::diag::warn("cloud: a half-made notebook stays until Folio starts again", &[]);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_open_copy_of_a_deleted_notebook_waits_while_in_use() {
        let (a, b) = (PathBuf::from("a/notebook.db"), PathBuf::from("b/notebook.db"));
        let all = || vec![a.clone(), b.clone()];
        assert_eq!(split_copies(all(), Some(&a), true), (vec![b.clone()], OpenCopy::InUse));
        assert_eq!(split_copies(all(), Some(&a), false), (vec![b.clone()], OpenCopy::Free));
        // Another notebook is open, busy or not: the copies are free.
        let other = PathBuf::from("c/notebook.db");
        assert_eq!(split_copies(all(), Some(&other), true), (all(), OpenCopy::None));
        assert_eq!(split_copies(all(), None, true), (all(), OpenCopy::None));
    }

    #[test]
    fn the_link_goes_with_the_folder() {
        let d = tempfile::TempDir::new().unwrap();
        let n = notebooks::create(d.path(), "x").unwrap();
        std::fs::write(&n.db, b"").unwrap();
        assert!(local_copies(d.path()).is_empty());
        let id = Uuid::new_v4();
        note_link(&n.db, Some(id));
        assert_eq!(local_copies(d.path()).iter().map(|c| c.0).collect::<Vec<_>>(), [id]);
        notebooks::move_to_trash(d.path(), &n.id, 1).unwrap();
        assert!(local_copies(d.path()).is_empty());
        assert_eq!(in_trash(d.path(), id), Some(n.id.clone()));
        assert_eq!(in_trash(d.path(), Uuid::new_v4()), None);
        notebooks::restore_from_trash(d.path(), &n.id).unwrap();
        note_link(&n.db, None);
        note_link(&n.db, None);
        assert!(local_copies(d.path()).is_empty());
    }

    #[test]
    fn unfinished_downloads_are_not_notebooks() {
        let d = tempfile::TempDir::new().unwrap();
        let n = notebooks::create(&joining_dir(d.path()), "x").unwrap();
        std::fs::write(&n.db, b"").unwrap();
        assert!(notebooks::list(d.path()).is_empty());
        clear_unfinished(d.path());
        assert!(!n.dir.exists());
    }

    #[test]
    fn a_finished_download_is_listed_and_not_the_last_opened() {
        let d = tempfile::TempDir::new().unwrap();
        let made = notebooks::create(&joining_dir(d.path()), "x").unwrap();
        std::fs::write(&made.db, b"").unwrap();
        let id = Uuid::new_v4();
        let info = finish_join(d.path(), &made, id, None).unwrap();
        assert!(info.db.is_file() && !made.dir.exists());
        let l = local_copies(d.path());
        assert_eq!((l[0].0, l[0].1.id.as_str(), l[0].1.last_opened_ms), (id, info.id.as_str(), 0));
    }
}
