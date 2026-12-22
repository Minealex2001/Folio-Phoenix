//! Create an account, sign in on a new computer, recover the access, and show a code to another device.

use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::LinkRequest;
use gpui::{AnyElement, Context};

use super::ui::AccountFlow;
use crate::app::FolioApp;

#[derive(Default)]
pub struct AccountUi {}

impl FolioApp {
    /// Open the dialog. When it ends well, a new account is asked whether to sync the open notebook, and a
    /// computer that signed in sees «En Folio Cloud» (`open_cloud_notebooks`).
    pub(crate) fn open_cloud_account(&mut self, _flow: AccountFlow, _cx: &mut Context<Self>) {}

    /// «Un equipo nuevo quiere entrar · Mostrar código».
    pub(crate) fn cloud_link_requested(&mut self, _r: LinkRequest, _cx: &mut Context<Self>) {}

    pub(crate) fn cloud_link_ended(&mut self, _link: Uuid, _cx: &mut Context<Self>) {}

    pub(crate) fn cloud_account_overlay(&mut self, _cx: &mut Context<Self>) -> Vec<AnyElement> {
        Vec::new()
    }
}
