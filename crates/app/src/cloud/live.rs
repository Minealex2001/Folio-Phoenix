//! The open notebook in the window: other devices' changes, shown as they arrive. The engine says which
//! pages changed; the window reloads the tree and, if the open page changed, reopens it where it was, but
//! never under someone typing (it waits until the page has been still for a second and the writer has saved).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use folio_store::{StoreOptions, Synchronous};
use folio_sync::SyncEvent;
use gpui::{AsyncApp, Context, WeakEntity};
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use super::{Cloud, CloudEvent};
use crate::app::FolioApp;
use crate::writer::SaveState;

/// Remote changes arriving close together are applied to the window at once.
const COALESCE: Duration = Duration::from_millis(300);
/// The open page is not reloaded until it has been still this long.
const IDLE: Duration = Duration::from_secs(1);

/// The engine's own connection to a notebook (default member: the file says which).
pub(super) fn store_opts() -> StoreOptions {
    StoreOptions { synchronous: Synchronous::Normal, actor: "folio-sync".into(), cache_kib: 8 * 1024, ..Default::default() }
}

/// Remote changes gathered for one refresh.
#[derive(Clone, Debug, Default)]
pub struct Pending {
    pub pages: BTreeSet<String>,
    pub tree: bool,
    /// Events were lost (a slow window): read everything again.
    pub all: bool,
}

impl Pending {
    /// Take in a change of a notebook; anything else comes back.
    fn add(&mut self, ev: SyncEvent) -> Option<SyncEvent> {
        match ev {
            SyncEvent::Applied { pages, tree, .. } => {
                self.pages.extend(pages);
                self.tree |= tree;
                None
            }
            ev => Some(ev),
        }
    }

    fn is_empty(&self) -> bool {
        self.pages.is_empty() && !self.tree && !self.all
    }
}

thread_local! {
    /// A page reload waiting for the person to stop typing (UI thread only).
    static WAITING: std::cell::RefCell<Option<(PathBuf, String)>> = const { std::cell::RefCell::new(None) };
    /// A later look at [`WAITING`] is already scheduled (one at a time, however many events come).
    static RETRY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl FolioApp {
    /// What Folio Cloud says. The screens watch the entity themselves.
    pub(crate) fn on_cloud_event(&mut self, ev: &CloudEvent, cx: &mut Context<Self>) {
        match ev {
            CloudEvent::Applied(p) => self.cloud_apply(p.clone(), cx),
            CloudEvent::Account | CloudEvent::Status => cx.notify(),
            CloudEvent::LinkRequested(r) => self.cloud_link_requested(r.clone(), cx),
            CloudEvent::LinkEnded(link) => self.cloud_link_ended(*link, cx),
            CloudEvent::PasskeysChanged => {}
        }
    }

    /// Apply what other devices changed to the window.
    pub(super) fn cloud_apply(&mut self, p: Pending, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        crate::diag::debug("sync: remote changes shown", &[("pages", p.pages.len().into()), ("tree", p.tree.into()), ("all", p.all.into())]);
        self.screens_dirty(cx);
        let shown = self.page.read(cx).page_id().map(str::to_string);
        let reload = shown.filter(|id| p.all || p.pages.contains(id));
        if let Some(page) = &reload {
            WAITING.with(|w| *w.borrow_mut() = Some((db.clone(), page.clone())));
        }
        if p.tree || p.all {
            // The page is reopened from the new rows (a remote rename shows in its title too).
            if reload.is_some() {
                self.after_tree.push(Box::new(|this, cx| this.cloud_reload_when_idle(cx)));
            }
            self.reload_tree(None, cx);
        } else if reload.is_some() {
            self.cloud_reload_when_idle(cx);
        }
    }

    /// Reopen the page waiting in [`WAITING`] once nobody is typing in it.
    fn cloud_reload_when_idle(&mut self, cx: &mut Context<Self>) {
        let Some((db, page)) = WAITING.with(|w| w.borrow().clone()) else { return };
        if self.db.as_deref() != Some(db.as_path()) || self.page.read(cx).page_id() != Some(page.as_str()) {
            WAITING.with(|w| *w.borrow_mut() = None);
            return;
        }
        let since_edit = self.page.read(cx).last_edit.map(|t| t.elapsed());
        let saved = self.writer.as_ref().is_none_or(|w| w.state() == SaveState::Saved);
        if since_edit.is_some_and(|d| d < IDLE) || !saved {
            if RETRY.with(|r| r.replace(true)) {
                return;
            }
            let wait = IDLE.saturating_sub(since_edit.unwrap_or(Duration::ZERO)).max(Duration::from_millis(100));
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                RETRY.with(|r| r.set(false));
                this.update(cx, |this, cx| this.cloud_reload_when_idle(cx)).ok();
            })
            .detach();
            return;
        }
        WAITING.with(|w| *w.borrow_mut() = None);
        // The writer has nothing queued (checked above), so the page is read with every local change.
        if let Some(ix) = self.rows.iter().position(|r| r.id == page) {
            let scroll = self.page.read(cx).scroll_state();
            let t0 = Instant::now();
            self.open_row(ix, None, false, scroll, cx);
            crate::diag::debug("sync: open page reloaded with remote changes", &[("ms", crate::diag::since(t0))]);
        }
    }
}

/// Forward the engine's events, the notebook's gathered into one refresh at most every [`COALESCE`].
/// Ends when the engine stops or the window goes.
pub(super) async fn pump(this: WeakEntity<Cloud>, mut rx: tokio::sync::broadcast::Receiver<SyncEvent>, cx: &mut AsyncApp) {
    loop {
        let mut p = Pending::default();
        let mut other = Vec::new();
        match rx.recv().await {
            Ok(ev) => other.extend(p.add(ev)),
            Err(RecvError::Lagged(_)) => p.all = true,
            Err(RecvError::Closed) => break,
        }
        if !p.is_empty() {
            cx.background_executor().timer(COALESCE).await;
        }
        let mut closed = false;
        loop {
            match rx.try_recv() {
                Ok(ev) => other.extend(p.add(ev)),
                Err(TryRecvError::Lagged(_)) => p.all = true,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Closed) => {
                    closed = true;
                    break;
                }
            }
        }
        let gone = this.update(cx, |this, cx| {
            for ev in other {
                this.on_event(ev, cx);
            }
            if !p.is_empty() {
                cx.emit(CloudEvent::Applied(p));
            }
        });
        if gone.is_err() || closed {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_cloud_proto::Uuid;

    #[test]
    fn pending_gathers_events() {
        let mut p = Pending::default();
        let nb = Uuid::new_v4();
        assert!(p.is_empty());
        assert!(p.add(SyncEvent::Applied { notebook: nb, pages: BTreeSet::from(["a".to_string()]), tree: false }).is_none());
        assert!(p.add(SyncEvent::Applied { notebook: nb, pages: BTreeSet::from(["b".to_string()]), tree: true }).is_none());
        assert_eq!(p.pages.len(), 2);
        assert!(p.tree && !p.all && !p.is_empty());
        assert_eq!(p.add(SyncEvent::PasskeysChanged), Some(SyncEvent::PasskeysChanged));
    }
}
