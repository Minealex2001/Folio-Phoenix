//! «Sincronizar con la libreta bloqueada»: the sealed mailboxes ([`folio_sync::mailbox`]) of this computer's
//! encrypted notebooks. Folio forgets a notebook's key when it locks, with this on or off: what goes on is done
//! without it.
//!
//! One is left when a notebook locks and when Folio quits with it unlocked; every so often each is sent and filled;
//! and it is emptied when the notebook is attached again (`start_hold`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use web_time::Duration;

use folio_cloud_proto::Uuid;
use folio_sync::mailbox::{self, BoxState};
use gpui::prelude::*;
use gpui::{App, Context, Entity, Global, Task};

use super::{Cloud, CloudEvent, live, notebooks};
use crate::keys;
use crate::notebooks::NotebookInfo;

/// Leaving one waits for no network; this is for a disk or a keychain that does not answer.
const WAIT: Duration = Duration::from_secs(4);

#[derive(Default)]
pub(super) struct Boxes {
    /// How each was after its last round; `None`: it could not be done.
    states: HashMap<PathBuf, Option<BoxState>>,
    rounds: HashMap<PathBuf, Task<()>>,
}

/// The window's [`Cloud`], for when Folio quits: the window may be gone by then.
pub struct CloudGlobal(pub Entity<Cloud>);

impl Global for CloudGlobal {}

/// The window's cloud.
pub fn get(cx: &App) -> Option<Entity<Cloud>> {
    cx.try_global::<CloudGlobal>().map(|g| g.0.clone())
}

/// Folio is quitting and everything is written: leave the mailboxes of the notebooks that are unlocked.
pub fn on_quit(cx: &mut App) {
    if let Some(c) = cx.try_global::<CloudGlobal>().map(|g| g.0.clone()) {
        c.update(cx, |c, _| c.box_up_unlocked());
    }
}

fn locked(db: &Path) -> bool {
    keys::is_encrypted(db) && !keys::is_unlocked(db)
}

impl Cloud {
    pub fn locked_sync(&self) -> bool {
        self.notes.locked_sync && cfg!(not(target_arch = "wasm32"))
    }

    pub fn set_locked_sync(&mut self, on: bool, cx: &mut Context<Self>) {
        self.notes.locked_sync = on;
        self.notes.save(&self.data);
        if !on {
            self.discard_boxes(cx);
        }
        crate::diag::info("cloud: syncing locked notebooks", &[("on", on.into())]);
        cx.notify();
    }

    pub(super) fn discard_boxes(&mut self, cx: &mut Context<Self>) {
        self.boxes = Boxes::default();
        let copies = self.local_copies(cx);
        cx.background_spawn(async move {
            for (_, n) in copies.await {
                if let Err(e) = mailbox::discard(&n.dir) {
                    crate::diag::warn("cloud: could not throw away a mailbox", &[("error", crate::diag::err(&e))]);
                }
            }
        })
        .detach();
    }

    /// The notebook at `db` is about to lock: everything is written, nobody else has its file ([`Cloud::release`]) and
    /// its key is still known. When this returns its file is closed.
    pub fn box_up(&mut self, db: &Path) {
        if !self.locked_sync() || !keys::is_encrypted(db) || !keys::is_unlocked(db) {
            return;
        }
        let (Some(account), Some(engine), Some(rt), Some(dir)) = (self.account(), self.engine.clone(), self.rt.clone(), db.parent()) else { return };
        let t0 = web_time::Instant::now();
        let store = match keys::open_store(db, live::store_opts()) {
            Ok(s) => s,
            Err(e) => return crate::diag::warn("cloud: could not open a notebook to leave its mailbox", &[("error", crate::diag::err(&e))]),
        };
        if !matches!(folio_sync::account::linked_notebook(&store), Ok(Some(_))) || !matches!(folio_sync::account::is_of_another(&store, account.account), Ok(false)) {
            return;
        }
        let store = Arc::new(Mutex::new(store));
        #[cfg(target_arch = "wasm32")] // never: there are no mailboxes there
        let r: Result<anyhow::Result<()>, ()> = {
            let _ = (account, engine, rt, dir, store);
            Err(())
        };
        #[cfg(not(target_arch = "wasm32"))]
        let r = rt.block_on(async {
            let r = folio_sync::rt::timeout(WAIT, account.box_up(&engine, store.clone(), dir)).await;
            // What was reading it on another thread when the time was up ends by itself.
            let closed = async {
                while Arc::strong_count(&store) > 1 {
                    folio_sync::rt::sleep(Duration::from_millis(2)).await;
                }
            };
            let _ = folio_sync::rt::timeout(WAIT, closed).await;
            r
        });
        self.boxes.states.remove(db);
        match r {
            Ok(Ok(())) => crate::diag::info("cloud: a notebook locks and goes on syncing", &[("ms", crate::diag::since(t0))]),
            Ok(Err(e)) => crate::diag::warn("cloud: no mailbox for a notebook that locks", &[("error", crate::diag::err(&e))]),
            Err(_) => crate::diag::warn("cloud: leaving a mailbox took too long", &[("ms", crate::diag::since(t0))]),
        }
    }

    fn box_up_unlocked(&mut self) {
        if !self.locked_sync() || self.account().is_none() {
            return;
        }
        self.release();
        self.stop_others();
        for (_, n) in notebooks::copies_in(&self.data) {
            // Once: Folio may be told twice that it is quitting.
            if !mailbox::exists(&n.dir) {
                self.box_up(&n.db);
            }
        }
    }

    /// Something locked just now: do not wait for the next look.
    pub fn deliver_now(&mut self, cx: &mut Context<Self>) {
        if !self.locked_sync() {
            return;
        }
        let copies = self.local_copies(cx);
        cx.spawn(async move |this, cx| {
            let copies = copies.await;
            this.update(cx, |this, cx| this.deliver(&copies, cx)).ok();
        })
        .detach();
    }

    /// Send and fill the mailboxes of the locked notebooks among these.
    pub(super) fn deliver(&mut self, copies: &[(Uuid, NotebookInfo)], cx: &mut Context<Self>) {
        self.boxes.states.retain(|db, _| locked(db));
        if !self.locked_sync() {
            return;
        }
        let Some(engine) = self.engine.clone() else { return };
        for (id, n) in copies {
            if !locked(&n.db) || !mailbox::exists(&n.dir) || self.boxes.rounds.contains_key(&n.db) {
                continue;
            }
            let (id, dir, db, engine) = (*id, n.dir.clone(), n.db.clone(), engine.clone());
            let t = self.with_account(|a| async move { a.box_round(&engine, id, &dir).await }, cx);
            let key = db.clone();
            let round = cx.spawn(async move |this, cx| {
                let r = t.await;
                this.update(cx, |this, cx| {
                    this.boxes.rounds.remove(&db);
                    let state = match r {
                        Ok(s) => s,
                        Err(e) => {
                            crate::diag::info("cloud: a mailbox waits for another time", &[("why", crate::diag::err(&e))]);
                            None
                        }
                    };
                    if this.boxes.states.insert(db, state) != Some(state) {
                        cx.emit(CloudEvent::Status);
                        cx.notify();
                    }
                })
                .ok();
            });
            self.boxes.rounds.insert(key, round);
        }
    }

    pub(super) fn stop_boxes(&mut self) {
        self.boxes = Boxes::default();
    }

    /// How a locked notebook is said to be.
    pub fn locked_line(&self, db: &Path) -> String {
        match self.boxes.states.get(db) {
            Some(Some(BoxState { to_send: 0, .. })) => folio_i18n::tr!("cloud-set-nb-locked-synced"),
            Some(Some(_)) => folio_i18n::tr!("cloud-set-nb-locked-not-up"),
            _ => folio_i18n::tr!("cloud-set-nb-locked"),
        }
    }
}
