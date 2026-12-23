//! Where the window keeps Folio Cloud's dialogs, and how the rest of the app opens them.
//! The dialogs are in `account_dialog.rs` (create, sign in, recover, show a code) and
//! `notebooks_dialog.rs` («En Folio Cloud»); the status popover is in `status_ui.rs`.

use gpui::{AnyElement, Context};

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
    /// Owned by `notebooks_dialog.rs`.
    pub notebooks: super::notebooks_dialog::NotebooksUi,
    /// «Descargar mis datos» (`export_dialog.rs`).
    pub(super) export: Option<(gpui::Entity<super::export_dialog::ExportDialog>, gpui::Subscription)>,
}

impl FolioApp {
    /// The dialogs, drawn over Ajustes (`security_overlays`).
    pub(crate) fn cloud_overlays(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = self.cloud_notebooks_overlay(cx);
        out.extend(self.cloud_export_overlay());
        out.extend(self.cloud_account_overlay(cx));
        out
    }
}
