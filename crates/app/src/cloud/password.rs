//! The password of a notebook that is in the cloud, put, changed or taken away on this computer: the cloud
//! follows (`Account::set_own_password`).
//!
//! What there is to do is written next to the notebook, in its `cloud.json`, before its file changes, so it is
//! not forgotten with no connection or when Folio closes. The password itself never is: it stays in memory
//! while the notebook is open, and otherwise the next unlocking with it finishes the change. It is done when
//! the notebook is given to the engine, before the engine has it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use folio_cloud_proto::recovery::RecoveryKey;
use folio_i18n::tr;
use folio_store::Store;
use folio_sync::{Account, SyncState};
use gpui::Context;
use zeroize::Zeroizing;

use super::{Cloud, CloudEvent, notebooks, sync_dialog};

/// What the cloud has to do with the notebook's password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    /// It has this one; `reseal`: what is there goes up again under a new key.
    Put { reseal: bool },
    /// This one in place of the one it has there, if it has one there.
    Change,
    /// It has none.
    Remove,
}

impl Due {
    const ALL: [(&'static str, Due); 4] = [("put", Due::Put { reseal: false }), ("reseal", Due::Put { reseal: true }), ("change", Due::Change), ("remove", Due::Remove)];

    pub(super) fn parse(s: &str) -> Option<Due> {
        Due::ALL.iter().find(|(n, _)| *n == s).map(|(_, d)| *d)
    }

    pub(super) fn text(self) -> &'static str {
        Due::ALL.iter().find(|(_, d)| *d == self).map_or("", |(n, _)| n)
    }

    /// The notebook is not as it would be with this done here: it was not, after all.
    fn stale(self, encrypted: bool) -> bool {
        encrypted == (self == Due::Remove)
    }
}

/// The cloud is to do this with the notebook at `db`, if it is there. The last thing asked is what counts, but for a
/// change of a password that did not get there yet.
pub fn want(db: &Path, due: Due) {
    let Some(dir) = db.parent() else { return };
    let due = match (notebooks::password_due(dir), due) {
        (Some(p @ Due::Put { .. }), Due::Change) => p,
        (_, d) => d,
    };
    notebooks::note_password_due(dir, Some(due));
}

/// Something of the notebook's password waits for the cloud.
pub fn due(db: &Path) -> Option<Due> {
    notebooks::password_due(db.parent()?)
}

/// What the person typed or was shown for the notebook at `db`.
pub(super) struct Typed {
    db: PathBuf,
    password: Option<Zeroizing<String>>,
    recovery: Option<RecoveryKey>,
}

impl Typed {
    pub(super) fn is_of(&self, db: &Path) -> bool {
        self.db == db
    }
}

/// How [`settle`] ended.
pub(super) enum Settled {
    /// Nothing waits any more.
    Done,
    /// It waits for the password.
    Waits,
    Failed(anyhow::Error),
}

/// Do in the cloud what waits for this notebook, which the engine must not have yet.
pub(super) async fn settle(account: &Account, store: &Arc<Mutex<Store>>, db: &Path, typed: Option<&Typed>) -> Settled {
    let r = settle_it(account, store, db, typed).await;
    match r {
        Ok(true) => Settled::Done,
        Ok(false) => Settled::Waits,
        Err(e) => Settled::Failed(e),
    }
}

async fn settle_it(account: &Account, store: &Arc<Mutex<Store>>, db: &Path, typed: Option<&Typed>) -> Result<bool> {
    let recovery = typed.and_then(|t| t.recovery.as_ref());
    let dir = db.parent().unwrap_or(db);
    let Some(due) = notebooks::password_due(dir).filter(|d| !d.stale(crate::keys::is_encrypted(db))) else {
        notebooks::note_password_due(dir, None);
        if let Some(k) = recovery
            && let Some(id) = own_password(account, store).await?
        {
            account.set_notebook_recovery(id, k).await?;
        }
        return Ok(true);
    };
    if due == Due::Remove {
        account.set_own_password(store, None, None, false).await?;
    } else {
        let Some(pw) = typed.and_then(|t| t.password.as_ref()) else { return Ok(false) };
        if due != Due::Change || own_password(account, store).await?.is_some() {
            account.set_own_password(store, Some(pw.as_bytes()), recovery, due == Due::Put { reseal: true }).await?;
        }
    }
    notebooks::note_password_due(dir, None);
    crate::diag::info("cloud: the notebook's password is the same in the cloud", &[("change", due.text().into())]);
    Ok(true)
}

/// The notebook's id in the cloud, if it has its own password there.
async fn own_password(account: &Account, store: &Arc<Mutex<Store>>) -> Result<Option<folio_cloud_proto::Uuid>> {
    let Some(id) = folio_sync::account::cloud_notebook(store).await? else { return Ok(None) };
    Ok(account.notebooks().await?.iter().any(|n| n.id == id && n.own_password).then_some(id))
}

impl Cloud {
    /// The password of the notebook at `db`, just typed. It is kept only while something waits for it.
    pub fn password_typed(&mut self, db: &Path, password: Zeroizing<String>, cx: &mut Context<Self>) {
        if due(db).is_none() {
            return;
        }
        self.typed_mut(db).password = Some(password);
        self.settle_open(db, cx);
    }

    /// A new recovery key of the open notebook: it opens it in the cloud too.
    pub fn recovery_made(&mut self, db: &Path, key: &str, cx: &mut Context<Self>) {
        let linked = self.open.as_ref().is_some_and(|o| o.db == db && o.cloud.is_some());
        let Ok(key) = RecoveryKey::parse(key) else { return };
        if linked {
            self.typed_mut(db).recovery = Some(key);
            self.settle_open(db, cx);
        }
    }

    /// The notebook at `db` is being locked: nothing typed for it stays in memory.
    pub fn forget_typed(&mut self) {
        self.typed = None;
    }

    fn typed_mut(&mut self, db: &Path) -> &mut Typed {
        // Whoever is using the earlier one keeps it until it ends.
        let old = self.typed.take().filter(|t| t.is_of(db));
        let (password, recovery) = old.map_or((None, None), |t| (t.password.clone(), t.recovery.clone()));
        Arc::get_mut(self.typed.insert(Arc::new(Typed { db: db.to_path_buf(), password, recovery }))).expect("just made")
    }

    /// Give the notebook to the engine again, if it is open: what waits is done on the way.
    fn settle_open(&mut self, db: &Path, cx: &mut Context<Self>) {
        if self.open.as_ref().is_some_and(|o| o.db == db) && self.account().is_some() {
            self.attach_open(cx);
        }
    }

    pub(super) fn settled(&mut self, s: Settled, cx: &mut Context<Self>) {
        let waits = match s {
            Settled::Done => {
                self.typed = None;
                false
            }
            Settled::Waits => true,
            Settled::Failed(e) => {
                crate::diag::warn("cloud: the notebook keeps its old password in the cloud", &[("error", crate::diag::err(&e))]);
                if sync_dialog::is_offline(&e) {
                    self.settle_later(cx);
                } else {
                    cx.emit(CloudEvent::PasswordNotChanged);
                }
                true
            }
        };
        if std::mem::replace(&mut self.password_waits, waits) != waits {
            cx.emit(CloudEvent::Status);
            cx.notify();
        }
    }

    /// Once there is a connection again.
    fn settle_later(&mut self, cx: &mut Context<Self>) {
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let again = this.update(cx, |this, cx| {
                    if this.generation != generation || !this.password_waits {
                        return false;
                    }
                    if matches!(this.status.state, SyncState::Offline { .. } | SyncState::Connecting) {
                        return true;
                    }
                    this.attach_open(cx);
                    false
                });
                if !again.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// The notebook got a password on another computer, or lost it: find out again what opens it.
    pub(super) fn opens_another_way(&mut self, cx: &mut Context<Self>) {
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            // Never in a circle, whatever the server says.
            cx.background_executor().timer(Duration::from_millis(800)).await;
            this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.attach_open(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// The open notebook waits for its password here: if it is taken away on another computer, it goes on by itself.
    pub(super) fn open_once_unlocked(&mut self, cx: &mut Context<Self>) {
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(60)).await;
                let asked = this.update(cx, |this, cx| {
                    let o = this.open.as_ref().filter(|_| this.generation == generation)?;
                    // Opened meanwhile.
                    o.problem.as_ref().filter(|e| e.downcast_ref() == Some(&folio_sync::AccountError::NeedsNotebookPassword))?;
                    let id = o.cloud?;
                    Some((id, this.with_account(|a| async move { a.notebooks().await }, cx)))
                });
                let Ok(Some((id, asked))) = asked else { return };
                let Ok(all) = asked.await else { continue };
                if all.iter().any(|n| n.id == id && !n.own_password) {
                    this.update(cx, |this, cx| {
                        if this.generation == generation {
                            this.attach_open(cx);
                        }
                    })
                    .ok();
                    return;
                }
            }
        })
        .detach();
    }

    /// What to say of the open notebook's password while the cloud has another.
    pub(super) fn password_line(&self) -> Option<String> {
        let db = &self.open.as_ref()?.db;
        (self.password_waits && self.account().is_some()).then_some(())?;
        Some(match due(db)? {
            Due::Remove => tr!("cloud-set-password-remove-waits"),
            _ if self.typed.is_some() => tr!("cloud-set-password-waits"),
            _ => tr!("cloud-set-password-waits-unlock"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_waits_is_kept_next_to_the_notebook() {
        let d = tempfile::TempDir::new().unwrap();
        let db = d.path().join("notebook.db");
        // Not in the cloud: there is nothing to do.
        want(&db, Due::Remove);
        assert_eq!(due(&db), None);
        let id = folio_cloud_proto::Uuid::new_v4();
        notebooks::note_link(&db, Some(id));
        assert_eq!(due(&db), None);
        for (_, w) in Due::ALL {
            notebooks::note_password_due(d.path(), None);
            want(&db, w);
            assert_eq!(due(&db), Some(w));
            // Opening it writes the id again.
            notebooks::note_link(&db, Some(id));
            assert_eq!(due(&db), Some(w));
        }
        // Changed before the first one got there: it is still put, with the new sealing.
        want(&db, Due::Put { reseal: true });
        want(&db, Due::Change);
        assert_eq!(due(&db), Some(Due::Put { reseal: true }));
        want(&db, Due::Remove);
        assert_eq!(due(&db), Some(Due::Remove));
        notebooks::note_password_due(d.path(), None);
        assert_eq!(due(&db), None);
        notebooks::note_link(&db, None);
        want(&db, Due::Change);
        assert_eq!(due(&db), None);
    }

    #[test]
    fn a_change_that_was_not_made_here_is_not_made_there() {
        for (_, w) in Due::ALL {
            assert_eq!(w.stale(true), w == Due::Remove);
            assert_eq!(w.stale(false), w != Due::Remove);
        }
    }
}
