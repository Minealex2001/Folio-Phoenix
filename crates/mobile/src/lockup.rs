//! The password of the open notebook: put, changed or taken away, its recovery key, and how soon it shuts. The cloud
//! follows, as on the desktop (`crates/app/src/cloud/password.rs`): what there is to do is written next to the notebook
//! before its file changes, in the same words, so it is not forgotten with no connection; the password never is, and
//! without it the next opening with it finishes the change.

use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::Context as _;
use folio_cloud_proto::recovery::RecoveryKey;
use folio_i18n::tr;
use folio_store::Store;
use folio_sync::Account;
use serde_json::Value;
use zeroize::Zeroizing;

use crate::notebook::{Notebook, opts, read_link};
use crate::{Folio, Inner, Locked, Problem, Res, Result, lock};

/// What the cloud has to do with the notebook's password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Due {
    /// It has this one; `reseal`: what is there goes up again under a new key.
    Put { reseal: bool },
    /// This one in place of the one it has there, if it has one there.
    Change,
    /// It has none.
    Remove,
}

const WORDS: [(&str, Due); 4] = [("put", Due::Put { reseal: false }), ("reseal", Due::Put { reseal: true }), ("change", Due::Change), ("remove", Due::Remove)];

fn due(dir: &Path) -> Option<Due> {
    let v: Value = serde_json::from_slice(&std::fs::read(dir.join("cloud.json")).ok()?).ok()?;
    let word = v.get("password")?.as_str()?;
    WORDS.iter().find(|(w, _)| *w == word).map(|(_, d)| *d)
}

/// Nothing is written for a notebook that is not in the cloud.
fn note(dir: &Path, d: Option<Due>) {
    let Some(id) = read_link(dir).filter(|_| due(dir) != d) else { return };
    let mut v = serde_json::json!({ "notebook": id.to_string() });
    if let Some(word) = WORDS.iter().find(|(_, x)| Some(*x) == d) {
        v["password"] = word.0.into();
    }
    if let Err(e) = std::fs::write(dir.join("cloud.json"), v.to_string()) {
        folio_log::warn("phone: could not note that the password changed", &[("error", folio_log::err(&e))]);
    }
}

fn want(dir: &Path, d: Due) {
    // One that did not get there yet is put, not changed.
    note(dir, Some(match (due(dir), d) { (Some(p @ Due::Put { .. }), Due::Change) => p, (_, d) => d }));
}

/// The notebook's id in the cloud, if it has its own password there.
async fn own_password(account: &Account, store: &Arc<Mutex<Store>>) -> Res<Option<folio_cloud_proto::Uuid>> {
    let Some(id) = folio_sync::account::cloud_notebook(store).await? else { return Ok(None) };
    Ok(account.notebooks().await?.iter().any(|n| n.id == id && n.own_password).then_some(id))
}

impl Notebook {
    /// Do in the cloud what waits for this notebook, which the engine must not have yet.
    pub(crate) async fn settle_password(&self, account: &Account, store: &Arc<Mutex<Store>>) -> Res<()> {
        let dir = &self.info().dir;
        let fresh = lock(&self.fresh).clone();
        // Not as it would be with this done here: it was not, after all.
        let encrypted = self.key().is_some();
        let Some(d) = due(dir).filter(|d| encrypted != (*d == Due::Remove)) else {
            note(dir, None);
            if let Some(k) = &fresh
                && let Some(id) = own_password(account, store).await?
            {
                account.set_notebook_recovery(id, k).await?;
            }
            *lock(&self.fresh) = None;
            return Ok(());
        };
        if d == Due::Remove {
            account.set_own_password(store, None, None, false).await?;
        } else {
            let typed = self.typed();
            // It waits for the password.
            let Some(pw) = typed else { return Ok(()) };
            if d != Due::Change || own_password(account, store).await?.is_some() {
                account.set_own_password(store, Some(pw.as_bytes()), fresh.as_ref(), d == Due::Put { reseal: true }).await?;
            }
        }
        note(dir, None);
        *lock(&self.fresh) = None;
        folio_log::info("phone: the notebook's password is the same in the cloud", &[]);
        Ok(())
    }

    /// Out of the engine and back: what waits is done on the way.
    fn again(self: &Arc<Self>, me: &Inner) {
        let engine = lock(&me.signed).as_ref().map(|s| s.engine.clone());
        if let Some(e) = engine {
            me.rt.block_on(self.let_go(&e));
            self.sync();
        }
    }

    fn keep_key(&self, text: &str) {
        *lock(&self.fresh) = RecoveryKey::parse(text).ok();
    }

    fn known_as(&self, password: Zeroizing<String>) {
        *lock(&self.typed) = Some(password);
    }
}

impl Inner {
    fn opened(&self) -> Result<Arc<Notebook>> {
        if self.hearing.busy() {
            return Err(Problem::Other { text: tr!("data-backup-meeting-running") });
        }
        Ok(lock(&self.open).clone().context("no notebook is open")?)
    }

    /// Close the open notebook and turn its file into another, which is opened. If it could not be, the one there was.
    fn turned(self: &Arc<Self>, nb: Arc<Notebook>, password: Option<&Zeroizing<String>>, turn: impl FnOnce(Store) -> Res<Store>) -> Result<Arc<Notebook>> {
        let _no_copies = lock(&crate::copies::BUSY);
        let info = nb.info().clone();
        let old = nb.typed();
        let key = nb.key().cloned();
        self.close();
        // Whoever still has it finds it empty: nobody else may have the file open.
        nb.empty(&self.data)?;
        drop(nb);
        let made = match &key {
            Some(k) => Store::open_with_dek(&info.db, opts("folio-phone"), k),
            None => Store::open(&info.db, opts("folio-phone")),
        }
        .and_then(turn);
        match made {
            Ok(s) => self.open_as(info, |_| Ok(s), password.cloned()),
            Err(e) => {
                let _ = self.open_as(
                    info,
                    |n| match &key {
                        Some(k) => Store::open_with_dek(&n.db, opts("folio-phone"), k),
                        None => Store::open(&n.db, opts("folio-phone")),
                    },
                    old,
                );
                Err(e.into())
            }
        }
    }
}

/// The notebook that is open. The one there was is no use after [`Self::put_password`] and [`Self::drop_password`].
#[uniffi::export]
impl Folio {
    /// The one that is open now: after a change that failed, not the one there was.
    pub fn current(&self) -> Option<Arc<Notebook>> {
        lock(&self.0.open).clone()
    }

    /// Encrypt it. Its recovery key is said once. `reseal`: what is in the cloud goes up again under a new key.
    pub fn put_password(&self, password: String, reseal: bool) -> Result<Locked> {
        let nb = self.0.opened()?;
        let password = Zeroizing::new(password);
        want(&nb.info().dir, Due::Put { reseal });
        let mut key = String::new();
        let notebook = self.0.turned(nb, Some(&password), |s| {
            let mut s = s.encrypt_notebook(&password)?;
            key = s.add_recovery_key()?.to_text().to_string();
            Ok(s)
        })?;
        if notebook.cloud().is_some() {
            notebook.keep_key(&key);
            notebook.again(&self.0);
        }
        Ok(Locked { notebook, key })
    }

    /// It is not encrypted any more, for who knows the password.
    pub fn drop_password(&self, password: String) -> Result<Arc<Notebook>> {
        let nb = self.0.opened()?;
        let password = Zeroizing::new(password);
        nb.store().verify_password(&password)?;
        want(&nb.info().dir, Due::Remove);
        self.0.turned(nb, None, |s| s.decrypt_notebook(&password))
    }

    /// Another password. The finger is off: it was for who knew the one before.
    pub fn change_password(&self, now: String, new: String) -> Result<()> {
        let nb = self.0.opened()?;
        let (now, new) = (Zeroizing::new(now), Zeroizing::new(new));
        nb.store().change_password(&now, &new)?;
        want(&nb.info().dir, Due::Change);
        nb.quick_drop()?;
        nb.known_as(new);
        nb.again(&self.0);
        Ok(())
    }

    /// Another recovery key, said once; the one before opens nothing.
    pub fn renew_key(&self, password: String) -> Result<String> {
        let nb = self.0.opened()?;
        let password = Zeroizing::new(password);
        let key = {
            let mut s = nb.store();
            s.verify_password(&password)?;
            s.add_recovery_key()?.to_text().to_string()
        };
        if nb.cloud().is_some() {
            nb.keep_key(&key);
            nb.again(&self.0);
        }
        Ok(key)
    }

    /// Open a notebook of this phone with its recovery key, giving it a new password: the one before was forgotten.
    pub fn recover(&self, id: String, key: String, password: String) -> Result<Arc<Notebook>> {
        let (key, password) = (Zeroizing::new(key), Zeroizing::new(password));
        let n = folio_store::notebooks::list(&self.0.data).into_iter().find(|n| n.id == id).context("the notebook is not here")?;
        let dir = n.dir.clone();
        let nb = self.0.open_as(
            n,
            |n| {
                let mut s = Store::open_with_recovery_key(&n.db, opts("folio-phone"), &key)?;
                s.reset_password(&password)?;
                want(&dir, Due::Change);
                Ok(s)
            },
            Some(password.clone()),
        )?;
        nb.quick_drop()?;
        Ok(nb)
    }
}

#[uniffi::export]
impl Notebook {
    /// The cloud still has the old password: it waits for a connection, or for the new one to be typed.
    pub fn password_waits(&self) -> Option<String> {
        due(&self.info().dir).map(|d| if d == Due::Remove || self.typed().is_some() { tr!("cloud-set-password-waits") } else { tr!("cloud-set-password-waits-unlock") })
    }

    /// Minutes out of sight after which it shuts, for all the devices; `None`: never.
    pub fn set_shuts_after(&self, minutes: Option<u32>) -> Result<()> {
        self.write(|s| {
            let mut p = crate::more::prefs(s)?;
            p.insert("lockOnMinimize".into(), (minutes == Some(1)).into());
            if minutes != Some(1) {
                p.insert("autoLockMinutes".into(), minutes.unwrap_or(0).into());
            }
            crate::more::set_prefs(s, &p)
        })
    }
}

impl Notebook {
    /// Its file is of nobody here any more.
    fn empty(&self, data: &Path) -> Res<()> {
        let at = data.join(format!("shut-{}", folio_cloud_proto::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&at)?;
        let none = Store::create(at.join("none.db"), opts("folio-phone"));
        // The system keeps what is open until it is closed.
        let _ = std::fs::remove_dir_all(&at);
        *self.store() = none?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_waits_is_said_as_on_the_desktop() {
        let d = tempfile::tempdir().unwrap();
        want(d.path(), Due::Change);
        assert_eq!(due(d.path()), None, "it is not in the cloud");
        crate::notebook::write_link(d.path(), folio_cloud_proto::Uuid::new_v4());
        want(d.path(), Due::Put { reseal: true });
        assert!(std::fs::read_to_string(d.path().join("cloud.json")).unwrap().contains("\"password\":\"reseal\""));
        want(d.path(), Due::Change);
        assert_eq!(due(d.path()), Some(Due::Put { reseal: true }), "it never had one there");
        want(d.path(), Due::Remove);
        assert_eq!(due(d.path()), Some(Due::Remove));
        note(d.path(), None);
        assert_eq!((due(d.path()), read_link(d.path()).is_some()), (None, true));
    }
}
