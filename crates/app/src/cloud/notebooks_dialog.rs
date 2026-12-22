//! «En Folio Cloud»: the account's notebooks, to bring them to this computer.

use gpui::{AnyElement, Context};

use crate::app::FolioApp;

#[derive(Default)]
pub struct NotebooksUi {}

impl FolioApp {
    pub(crate) fn open_cloud_notebooks(&mut self, _cx: &mut Context<Self>) {}

    /// «Sincronizar esta libreta» switched on or off (asks for the password of an encrypted one).
    pub(crate) fn cloud_sync_toggle(&mut self, _on: bool, _cx: &mut Context<Self>) {}

    pub(crate) fn cloud_notebooks_overlay(&mut self, _cx: &mut Context<Self>) -> Vec<AnyElement> {
        Vec::new()
    }
}
