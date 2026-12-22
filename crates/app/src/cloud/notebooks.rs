//! A notebook into the cloud, out of it, and from it to this computer. These need the notebook's file for
//! themselves: the window lets go of it (as an in-place encryption does) and opens it again after.

use std::path::Path;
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
            let store = Arc::new(Mutex::new(crate::keys::open_store(&db, store_opts())?));
            account.unlink(store).await
        })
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
    /// The local copies of the account's notebooks: cloud id and notebook. An encrypted one that is locked
    /// cannot say; it is left out.
    pub fn local_copies(&self, cx: &Context<Self>) -> Task<Vec<(Uuid, NotebookInfo)>> {
        let data = self.data_dir().to_path_buf();
        cx.background_spawn(async move { local_copies(&data) })
    }
}

fn local_copies(data: &Path) -> Vec<(Uuid, NotebookInfo)> {
    notebooks::list(data)
        .into_iter()
        .filter(|n| !crate::keys::is_encrypted(&n.db) || crate::keys::is_unlocked(&n.db))
        .filter_map(|n| {
            let s = crate::keys::open_store(&n.db, store_opts()).ok()?;
            Some((folio_sync::account::linked_notebook(&s).ok()??, n))
        })
        .collect()
}

async fn join(account: &Account, data: &Path, nb: CloudNotebook, unlock: Option<NotebookUnlock>, progress: Arc<dyn Fn(u64, u64) + Send + Sync>) -> Result<NotebookInfo> {
    let copies = {
        let data = data.to_path_buf();
        tokio::task::spawn_blocking(move || local_copies(&data)).await?
    };
    if let Some((_, n)) = copies.into_iter().find(|(id, _)| *id == nb.id) {
        return Ok(n);
    }
    crate::paths::guard_not_old_app_data(data).map_err(|e| anyhow::anyhow!(e))?;
    let name = nb.name.clone().unwrap_or_else(|| folio_i18n::tr!("data-notebooks-synced-name"));
    let info = notebooks::create(data, &name)?;
    // Whatever stops it (an error, or the person cancelling, which drops this future) leaves nothing half made.
    let mut half = Half(Some(info.clone()));
    let r = async {
        let u = match &unlock {
            None => None,
            Some(NotebookUnlock::Password(p)) => Some(Unlock::Password(p.as_bytes())),
            Some(NotebookUnlock::Recovery { key, .. }) => Some(Unlock::Recovery(key)),
        };
        drop(account.join_with_progress(nb.id, u, &info.db, store_opts(), progress).await?);
        // Its own password protects it here too.
        if let Some(NotebookUnlock::Password(p) | NotebookUnlock::Recovery { password: p, .. }) = unlock {
            let db = info.db.clone();
            tokio::task::spawn_blocking(move || crate::keys::encrypt(&db, &p)).await??;
        }
        anyhow::Ok(())
    }
    .await;
    r?;
    half.0 = None;
    crate::diag::info("cloud: notebook brought from the cloud", &[("id", crate::diag::text(&info.id))]);
    Ok(info)
}

/// The folder of a notebook being brought: goes away unless it was finished. Only ever the folder
/// `join` just made inside our own data folder.
struct Half(Option<NotebookInfo>);

impl Drop for Half {
    fn drop(&mut self) {
        if let Some(i) = &self.0 {
            if let Err(e) = std::fs::remove_dir_all(&i.dir) {
                crate::diag::warn("cloud: could not remove a half-made notebook", &[("id", crate::diag::text(&i.id)), ("error", crate::diag::err(&e))]);
            }
        }
    }
}
