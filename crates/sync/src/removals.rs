//! Taking a device out of the account, to the end. It goes through several calls (its session, the signed
//! list, a new key for each notebook) and Folio may close, or lose the connection, between any two: what is
//! left is kept in `<data dir>/cloud/removals.json` (ids only) and finished later, when the engine starts
//! ([`Account::start_engine`]) or while it runs, without asking anything again: the server already took the
//! device out with the password proved.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::DeviceRevoked;
use folio_cloud_proto::wire::{Reject, Role};
use folio_store::fs;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::account::{Account, AccountError, needs_password};
use crate::rt;
use crate::transport::{Rejected, http_status};

/// What the clones of an [`Account`] share.
#[derive(Default)]
pub(crate) struct Shared {
    /// One removal at a time.
    removing: tokio::sync::Mutex<()>,
    /// Someone is already waiting to finish them.
    later: AtomicBool,
    /// Signed in with the recovery key: its proof, until there is a new password.
    pub(crate) recovery: Mutex<Option<Zeroizing<[u8; 32]>>>,
    pub(crate) owners: crate::engine::Owners,
    /// Reading the teams, one at a time.
    pub(crate) teams: tokio::sync::Mutex<()>,
    /// [`Account::settle_teams`], one at a time.
    pub(crate) settling: tokio::sync::Mutex<()>,
}

/// A removal not finished yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Removal {
    account: Uuid,
    device: Uuid,
    /// The last counter the server took from it. `None`: the server may not have taken it out yet.
    last_counter: Option<u64>,
    /// It left the signed list.
    unlisted: bool,
    /// The notebooks that still have to change key (`None`: not asked yet).
    notebooks: Option<Vec<Uuid>>,
}

fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("cloud").join("removals.json")
}

fn read(data_dir: &Path) -> Result<Vec<Removal>> {
    match fs::read(path(data_dir)) {
        Ok(b) => serde_json::from_slice(&b).context("the removals not finished"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

fn write(data_dir: &Path, all: &[Removal]) -> Result<()> {
    let p = path(data_dir);
    if all.is_empty() {
        return match fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        };
    }
    fs::create_dir_all(p.parent().expect("a folder"))?;
    let tmp = p.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec(all)?).and_then(|()| fs::rename(&tmp, &p)).with_context(|| format!("writing {}", p.display()))
}

/// Keep what is left of a removal, or forget it when nothing is `left`.
fn keep(data_dir: &Path, r: &Removal, left: bool) -> Result<()> {
    let mut all = read(data_dir)?;
    all.retain(|o| (o.account, o.device) != (r.account, r.device));
    if left {
        all.push(r.clone());
    }
    write(data_dir, &all)
}

fn refused(e: &anyhow::Error) -> bool {
    e.downcast_ref() == Some(&AccountError::ConfirmPassword)
}

impl Account {
    /// Take a device out: its session ends, it leaves the signed list, and the account, the notebooks it owns and the
    /// teams it administrates change key (those of others, when their owner's Folio sees it). Needs [`Account::confirm_password`] first. Never this device (sign out instead).
    /// Cut short, it is finished later by itself; it can also be asked again.
    pub async fn remove_device(&self, device: Uuid) -> Result<()> {
        if device == self.device.id() {
            bail!("a device does not remove itself: sign out");
        }
        let _one = self.shared.removing.lock().await;
        let r = Removal { account: self.account, device, last_counter: None, unlisted: false, notebooks: None };
        keep(&self.place.data_dir, &r, true)?;
        let done = self.finish_removal(r).await;
        if done.is_err() {
            self.finish_later();
        }
        done
    }

    /// Finish the removals that were cut short (an earlier run, a lost connection).
    pub async fn finish_removals(&self) -> Result<()> {
        let _one = self.shared.removing.lock().await;
        let mut failed = None;
        for r in read(&self.place.data_dir)?.into_iter().filter(|r| r.account == self.account) {
            match self.finish_removal(r).await {
                // The server never took it out, and the password was proved too long ago: it is still in the
                // list of devices, to be asked again.
                Err(e) if refused(&e) => {}
                Err(e) => failed = Some(e),
                Ok(()) => {}
            }
        }
        failed.map_or(Ok(()), Err)
    }

    /// Whether a removal of this account is not finished.
    pub fn removals_pending(&self) -> bool {
        read(&self.place.data_dir).is_ok_and(|v| v.iter().any(|r| r.account == self.account))
    }

    /// Finish them in the background, however long the connection takes. Needs a tokio runtime.
    pub(crate) fn finish_later(&self) {
        if !self.removals_pending() || self.shared.later.swap(true, Ordering::AcqRel) {
            return;
        }
        let a = self.clone();
        rt::spawn(async move {
            let mut wait = Duration::from_millis(500);
            while a.removals_pending() {
                match a.finish_removals().await {
                    Ok(()) => break,
                    Err(e) if http_status(&e) == Some(401) || matches!(e.downcast_ref(), Some(Rejected(Reject::Unproven))) => break,
                    Err(e) => folio_log::info("sync: a device removal is not finished yet", &[("error", folio_log::err(&e))]),
                }
                rt::sleep(wait).await;
                wait = (wait * 2).min(Duration::from_secs(300));
            }
            a.shared.later.store(false, Ordering::Release);
        });
    }

    /// Go on from where it was, keeping what is left after each step.
    async fn finish_removal(&self, mut r: Removal) -> Result<()> {
        let dir = &self.place.data_dir;
        let last_counter = match r.last_counter {
            Some(n) => n,
            None => {
                // Before anything: what the password opens has to go on with the account's new key.
                if self.may_renew().await? == Some(false) {
                    keep(dir, &r, false)?;
                    return Err(AccountError::ConfirmPassword.into());
                }
                let out = self.t.cbor::<(), DeviceRevoked>("DELETE", &format!("/devices/{}", r.device), None, true).await.map_err(needs_password);
                match out {
                    Ok(d) => d.last_counter,
                    Err(e) => {
                        if refused(&e) || http_status(&e) == Some(404) {
                            keep(dir, &r, false)?;
                        }
                        return Err(e);
                    }
                }
            }
        };
        r.last_counter = Some(last_counter);
        keep(dir, &r, true)?;
        if !r.unlisted {
            let out = match self.renew_keys(r.device, last_counter).await {
                Ok(false) => self.unlist(r.device, last_counter).await,
                o => o.map(drop),
            };
            match out {
                Ok(()) => {}
                // It signed in again meanwhile, and is a device like any other.
                Err(e) if refused(&e) => {}
                Err(e) => return Err(e),
            }
            r.unlisted = true;
            keep(dir, &r, true)?;
        }
        let mut left = match r.notebooks.take() {
            Some(v) => v,
            None => self.notebook_rows().await?.into_iter().filter(|n| n.role == Role::Owner).map(|n| n.id).collect(),
        };
        r.notebooks = Some(left.clone());
        keep(dir, &r, true)?;
        let mut failed = None;
        for nb in left.clone() {
            if let Err(e) = self.rotate_epoch(nb, None, &[]).await {
                // Deleted meanwhile is fine.
                if !matches!(e.downcast_ref(), Some(Rejected(Reject::UnknownNotebook))) {
                    folio_log::error("sync: a notebook kept its key after a device was removed", &[("notebook", folio_log::text(nb.to_string())), ("error", folio_log::err(&e))]);
                    failed = Some(e);
                    continue;
                }
            }
            left.retain(|n| *n != nb);
            r.notebooks = Some(left.clone());
            keep(dir, &r, true)?;
        }
        if let Some(e) = failed {
            return Err(e.context("the device is out, but a notebook could not change its key"));
        }
        keep(dir, &r, false)?;
        folio_log::info("sync: device removed", &[("device", folio_log::text(r.device.to_string()))]);
        Ok(())
    }

    /// Sign the device list without `device`.
    async fn unlist(&self, device: Uuid, last_counter: u64) -> Result<()> {
        let keeper = self.keeper();
        for attempt in 0..5 {
            let list = keeper.list().await?;
            if list.device(&device).is_none() {
                return Ok(());
            }
            match keeper.put(&list.without_device(&device, last_counter, folio_log::now_ms())).await {
                Ok(()) => return Ok(()),
                // Another device changed the list meanwhile.
                Err(e) if http_status(&e) == Some(409) && attempt < 4 => {}
                Err(e) => return Err(needs_password(e)),
            }
        }
        unreachable!("the loop returns")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_left_survives_and_goes() {
        let d = tempfile::tempdir().unwrap();
        let mut r = Removal { account: Uuid::new_v4(), device: Uuid::new_v4(), last_counter: None, unlisted: false, notebooks: None };
        let other = Removal { device: Uuid::new_v4(), ..r.clone() };
        assert_eq!(read(d.path()).unwrap(), []);
        keep(d.path(), &r, true).unwrap();
        keep(d.path(), &other, true).unwrap();
        r.last_counter = Some(7);
        r.notebooks = Some(vec![Uuid::new_v4()]);
        keep(d.path(), &r, true).unwrap();
        assert_eq!(read(d.path()).unwrap(), [other.clone(), r.clone()]);
        keep(d.path(), &r, false).unwrap();
        keep(d.path(), &other, false).unwrap();
        assert!(!path(d.path()).exists());
    }
}
