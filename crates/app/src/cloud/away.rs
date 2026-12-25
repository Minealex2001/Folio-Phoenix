//! «Este ordenador no es mío», in a browser: nothing is kept in it, and the session ends when the tab is closed.
//! On a computer of one's own there is no such thing and all of this answers no.

use folio_cloud_proto::Uuid;
use folio_sync::SyncStatus;
use gpui::{AppContext as _, Context};

use super::{Cloud, Session};
use crate::app::FolioApp;
use crate::notebooks;
use crate::writer::SaveState;

/// Whether everything written in these notebooks (`None`: one that is not in the cloud) is on the server.
fn all_sent(links: impl IntoIterator<Item = Option<Uuid>>, status: &SyncStatus) -> bool {
    links.into_iter().all(|id| id.and_then(|id| status.notebooks.get(&id)).is_some_and(|n| n.pending_changes == 0 && n.caught_up && n.error.is_none()))
}

impl Cloud {
    /// It can be asked for: there is nothing of anybody in this browser yet.
    pub fn may_be_away(&self) -> bool {
        cfg!(target_arch = "wasm32") && matches!(self.session, Session::None) && notebooks::list(&self.data).is_empty() && notebooks::list_trash(&self.data).is_empty()
    }

    /// The next account opened here is on somebody else's computer.
    pub fn set_away(&mut self, away: bool, cx: &mut Context<Self>) {
        self.wants_away = away && self.may_be_away();
        cx.notify();
    }

    pub fn wants_away(&self) -> bool {
        self.wants_away
    }

    /// Nothing is being kept.
    pub fn is_away(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        return crate::web::is_away();
        #[cfg(not(target_arch = "wasm32"))]
        false
    }

    /// An account opens.
    pub(super) fn away_in(&mut self, a: &std::sync::Arc<folio_sync::Account>, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.wants_away) && !self.is_away() {
            return;
        }
        #[cfg(target_arch = "wasm32")]
        crate::web::leave_nothing(&a.base, &a.session);
        let a = a.clone();
        let t = self.run(async move { a.brief().await }, cx);
        cx.background_spawn(async move {
            if let Err(e) = t.await {
                crate::diag::warn("cloud: the server was not told that this computer is somebody else's", &[("error", crate::diag::err(&e))]);
            }
        })
        .detach();
    }

    /// The session is over: Folio starts again with nothing, unless something written here is nowhere else.
    pub(super) fn away_out(&self, lost: bool) {
        #[cfg(target_arch = "wasm32")]
        if self.is_away() {
            crate::web::ended();
            if !lost {
                crate::web::again();
            }
        }
        let _ = lost;
    }

    pub(super) fn unsent(&self) -> bool {
        !all_sent(notebooks::list(&self.data).iter().map(|n| super::notebooks::read_link(&n.dir)), &self.status)
    }
}

impl FolioApp {
    /// Closing now would lose something written on somebody else's computer.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn cloud_would_lose(&self, cx: &Context<Self>) -> bool {
        self.writer.as_ref().is_some_and(|w| w.state() != SaveState::Saved) || self.cloud.read(cx).unsent()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_sync::{NotebookStatus, SyncState};

    #[test]
    fn only_what_the_server_has_can_go() {
        let id = Uuid::from_u128(1);
        let status = |pending_changes, caught_up, error: Option<&str>| SyncStatus {
            state: SyncState::UpToDate,
            conflicts: 0,
            notebooks: [(id, NotebookStatus { cursor: 0, pending_changes, caught_up, conflicts: 0, error: error.map(Into::into), problem: None, role: None, members: 0 })].into(),
        };
        let good = status(0, true, None);
        assert!(all_sent([], &good));
        assert!(all_sent([Some(id)], &good));
        assert!(!all_sent([Some(id), None], &good), "one that is only here");
        assert!(!all_sent([Some(id), Some(Uuid::from_u128(2))], &good), "one the engine does not have yet");
        assert!(!all_sent([Some(id)], &status(1, true, None)));
        assert!(!all_sent([Some(id)], &status(0, false, None)));
        assert!(!all_sent([Some(id)], &status(0, true, Some("no space"))));
    }
}
