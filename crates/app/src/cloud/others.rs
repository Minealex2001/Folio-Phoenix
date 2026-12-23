//! The notebooks of the account that are here but not open in the window: the engine has them too, so they are
//! up to date when they are opened, with or without a connection.
//!
//! Only those Folio can read by itself: with no password, or unlocked (the locked ones: `boxes.rs`). Whoever needs the file of one for itself
//! [reserves](Cloud::reserve) it first. The open one is reserved by [`Cloud::release`] until a notebook opens.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use web_time::{Duration, Instant};

use folio_cloud_proto::Uuid;
use folio_sync::{AccountError, SyncEvent};
use gpui::prelude::*;
use gpui::{Context, Task};

use super::{Cloud, Held, Told, start_hold, sync_dialog};
use crate::notebooks::NotebookInfo;

/// How often the list is looked over: a notebook brought here, taken out of the trash, unlocked…
const EVERY: Duration = Duration::from_secs(60);
/// The window opens its own first.
const FIRST: Duration = Duration::from_secs(5);
/// One that could not start, and not for lack of a connection, is tried again after this.
const RETRY: Duration = Duration::from_secs(600);

struct Other {
    id: Uuid,
    held: Held,
    attached: bool,
    /// When it may be tried again, if it could not start.
    failed: Option<Instant>,
    /// The last time other devices changed it.
    changed: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Others {
    held: HashMap<PathBuf, Other>,
    reserved: HashSet<PathBuf>,
    _tick: Option<Task<()>>,
}

/// Which of the copies here the engine should have: the first of each cloud notebook, unless it is the open one.
fn wanted(copies: Vec<(Uuid, NotebookInfo)>, open: Option<&Path>, readable: impl Fn(&Path) -> bool) -> HashMap<PathBuf, Uuid> {
    let mut taken: HashSet<Uuid> = copies.iter().filter(|(_, n)| Some(n.db.as_path()) == open).map(|c| c.0).collect();
    copies.into_iter().filter(|(_, n)| Some(n.db.as_path()) != open && readable(&n.db)).filter(|(id, _)| taken.insert(*id)).map(|(id, n)| (n.db, id)).collect()
}

/// Folio can open it with no one there.
pub(super) fn readable(db: &Path) -> bool {
    folio_store::fs::is_file(&db) && (!crate::keys::is_encrypted(db) || crate::keys::is_unlocked(db))
}

impl Cloud {
    /// Look the list over every so often, while there is an engine.
    pub(super) fn follow_others(&mut self, cx: &mut Context<Self>) {
        self.others._tick = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIRST).await;
            loop {
                let Ok(copies) = this.update(cx, |this, cx| this.local_copies(cx)) else { return };
                let copies = copies.await;
                if this.update(cx, |this, cx| {
                    this.deliver(&copies, cx);
                    this.set_others(copies, cx);
                }).is_err() {
                    return;
                }
                cx.background_executor().timer(EVERY).await;
            }
        }));
    }

    fn set_others(&mut self, copies: Vec<(Uuid, NotebookInfo)>, cx: &mut Context<Self>) {
        let (Some(account), Some(engine), Some(rt)) = (self.account(), self.engine.clone(), self.rt.clone()) else { return };
        let open = self.open.as_ref().map(|o| o.db.clone());
        let mut want = wanted(copies, open.as_deref(), |db| readable(db) && !self.others.reserved.contains(db));
        // What the server deleted stays there, saying so.
        let lost = |o: &Other| match o.failed {
            Some(again) => Instant::now() >= again,
            None => o.attached && self.status.notebooks.get(&o.id).is_none_or(|n| n.problem == Some(folio_sync::SyncProblem::OpensAnotherWay)),
        };
        let out: Vec<PathBuf> = self.others.held.iter().filter(|(db, o)| want.get(*db) != Some(&o.id) || lost(o)).map(|(db, _)| db.clone()).collect();
        self.drop_others(out);
        want.retain(|db, _| !self.others.held.contains_key(db));
        for (db, id) in want {
            let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
            let held = start_hold(&rt, account.clone(), engine.clone(), db.clone(), None, tell);
            let mine = held.given_up.clone();
            self.others.held.insert(db.clone(), Other { id, held, attached: false, failed: None, changed: None });
            cx.spawn(async move |this, cx| {
                while let Some(t) = told.recv().await {
                    let ok = this.update(cx, |this, cx| {
                        let Some(o) = this.others.held.get_mut(&db).filter(|o| std::sync::Arc::ptr_eq(&o.held.given_up, &mine)) else { return false };
                        match t {
                            Told::Linked(id) => o.id = id,
                            Told::Attached => o.attached = true,
                            // Seen to when it is opened, if it has to wait.
                            Told::Password(_) => {}
                            Told::Failed(e) => {
                                crate::diag::warn("cloud: a notebook that is not open could not start syncing", &[("error", crate::diag::err(&e))]);
                                // Its password is asked for when it is opened.
                                let offline = sync_dialog::is_offline(&e) && e.downcast_ref() != Some(&AccountError::NeedsNotebookPassword);
                                o.failed = Some(Instant::now() + if offline { Duration::ZERO } else { RETRY });
                            }
                        }
                        cx.notify();
                        true
                    });
                    if !ok.unwrap_or(false) {
                        break;
                    }
                }
            })
            .detach();
        }
        crate::diag::debug("cloud: notebooks not open", &[("synced", self.others.held.len().into())]);
    }

    fn drop_others(&mut self, dbs: impl IntoIterator<Item = PathBuf>) {
        let gone: Vec<Held> = dbs.into_iter().filter_map(|db| self.others.held.remove(&db)).map(|o| o.held).collect();
        super::let_go_all(gone);
    }

    pub(super) fn stop_others(&mut self) {
        self.others._tick = None;
        let all: Vec<_> = self.others.held.keys().cloned().collect();
        self.drop_others(all);
    }

    /// Let go of a notebook's file and leave it alone until [`Cloud::unreserve`]. When this returns the engine has no
    /// connection to it, open or not. It does not wait for the network.
    pub fn reserve(&mut self, db: &Path) {
        self.others.reserved.insert(db.to_path_buf());
        self.drop_others([db.to_path_buf()]);
    }

    pub fn unreserve(&mut self, db: &Path) {
        self.others.reserved.remove(db);
    }

    /// A notebook opened: it is the window's, and the one that was open is no longer. True if it changed just now:
    /// the window may have read it before.
    pub(super) fn opened_among_others(&mut self, db: &Path) -> bool {
        self.others.reserved.clear();
        let changed = self.others.held.get(db).and_then(|o| o.changed).is_some_and(|t| t.elapsed() < EVERY);
        self.drop_others([db.to_path_buf()]);
        changed
    }

    /// Take in a change of a notebook that is not open; anything else comes back.
    pub(super) fn of_another(&mut self, ev: SyncEvent, cx: &mut Context<Self>) -> Option<SyncEvent> {
        let (SyncEvent::Applied { notebook, .. } | SyncEvent::Attachments { notebook }) = &ev else { return Some(ev) };
        let Some((db, o)) = self.others.held.iter_mut().find(|(_, o)| o.id == *notebook) else { return Some(ev) };
        o.changed = Some(Instant::now());
        if let SyncEvent::Applied { accounts_gone, .. } = ev
            && !accounts_gone.is_empty()
        {
            let db = db.clone();
            cx.background_spawn(async move { accounts_gone.iter().for_each(|(id, place)| crate::cal_accounts::forget_secret_closed(&db, id, place)) }).detach();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_gets_each_readable_notebook_once() {
        let nb = |n: &str| NotebookInfo { id: n.into(), name: n.into(), dir: n.into(), db: PathBuf::from(n).join("notebook.db"), last_opened_ms: 0 };
        let ids: Vec<Uuid> = (0..3).map(|_| Uuid::new_v4()).collect();
        // `c` is a folder copied by hand from `b`; `d`, one copied from the open one.
        let copies = || vec![(ids[0], nb("a")), (ids[1], nb("b")), (ids[1], nb("c")), (ids[0], nb("d")), (ids[2], nb("locked"))];
        let read = |db: &Path| !db.starts_with("locked");
        let open = nb("a").db;
        assert_eq!(wanted(copies(), Some(&open), read), HashMap::from([(nb("b").db, ids[1])]));
        assert_eq!(wanted(copies(), None, read), HashMap::from([(nb("a").db, ids[0]), (nb("b").db, ids[1])]));
        assert!(wanted(copies(), None, |_| false).is_empty());
    }
}
