//! Where the window keeps Folio Cloud's dialogs, and how the rest of the app opens them.
//! The dialogs are in `account_dialog.rs` (create, sign in, recover, show a code) and
//! `notebooks_dialog.rs` («En Folio Cloud»); the status popover is in `status_ui.rs`.

use gpui::{AnyElement, Context};

use super::Session;
use crate::app::FolioApp;

/// Which account dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountFlow {
    Create,
    SignIn,
}

#[derive(Default)]
pub struct CloudUi {
    /// Owned by `account_dialog.rs`.
    pub account: super::account_dialog::AccountUi,
    /// The notebook of the first use goes to the cloud as soon as it is open and the account too.
    pub sync_when_open: Option<String>,
    /// Owned by `notebooks_dialog.rs`.
    pub notebooks: super::notebooks_dialog::NotebooksUi,
    pub(super) share: super::share::ShareUi,
    /// Owned by `talk.rs`.
    pub(super) talk: super::talk::TalkUi,
    /// Owned by `publish.rs`.
    pub(super) publish: super::publish::PublishUi,
    /// «Espacio» (`space_dialog.rs`).
    pub(crate) space: Option<(gpui::Entity<super::space_dialog::SpaceDialog>, gpui::Subscription)>,
    /// The backups in the cloud (`copies.rs`).
    pub(crate) copies: super::copies::Copies,
    /// «Descargar mis datos» (`export_dialog.rs`).
    pub(super) export: Option<(gpui::Entity<super::export_dialog::ExportDialog>, gpui::Subscription)>,
}

impl FolioApp {
    /// What the first use left to do: put its notebook in the cloud. It waits for the flow to be gone.
    pub(crate) fn cloud_sync_wanted(&mut self, cx: &mut Context<Self>) {
        if self.cloud_ui.sync_when_open.is_none() || self.sec.onboarding.is_some() || self.is_locked() {
            return;
        }
        let cloud = self.cloud.read(cx);
        let local = match (cloud.session(), cloud.open_notebook()) {
            (Session::Opening { .. }, _) | (Session::In(_), None) => return,
            (Session::In(_), Some(n)) => n.cloud.is_none(),
            _ => false,
        };
        let id = self.cloud_ui.sync_when_open.take();
        if local && id == self.notebook_id {
            self.cloud_sync_toggle(true, cx);
        }
    }

    /// The dialogs, drawn over Ajustes (`security_overlays`).
    pub(crate) fn cloud_overlays(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out: Vec<_> = self.cloud_space_overlay().into_iter().collect();
        out.extend(self.cloud_ui.share.overlays());
        out.extend(self.cloud_notebooks_overlay(cx));
        out.extend(self.cloud_export_overlay());
        out.extend(self.cloud_account_overlay(cx));
        out
    }
}
