//! In a browser there is no asking Notion (it does not answer to other pages): nothing of `notion.rs`.

use std::path::Path;

use folio_ui::Tokens;
use gpui::{AnyElement, Context, Entity};
use zeroize::Zeroizing;

use super::ImpexView;
use crate::field::TextField;

pub(super) struct Far {
    pub(super) field: Entity<TextField>,
    pub(super) focus: bool,
    pub(super) busy: bool,
}

impl Far {
    pub(super) fn new(field: Entity<TextField>) -> Self {
        Self { field, focus: false, busy: false }
    }
}

pub(crate) fn halfway(_: &Path) -> Option<Option<Zeroizing<String>>> {
    None
}

impl ImpexView {
    pub(crate) fn open_connect(&mut self, _: &mut Context<Self>) {}
    pub(crate) fn go_on(&mut self, _: Zeroizing<String>, _: &mut Context<Self>) {}
    pub(super) fn far_leave(&mut self, _: bool, _: &mut Context<Self>) {}
    pub(super) fn far_ask(&mut self, _: &mut Context<Self>) {}
    pub(super) fn far_bring(&mut self, _: &mut Context<Self>) {}
    pub(super) fn far_stop(&mut self, _: &mut Context<Self>) {}
    pub(super) fn far_half(&self) -> bool {
        false
    }
    pub fn is_bringing(&self) -> bool {
        false
    }
    pub(super) fn far_count(&self) -> (usize, usize) {
        (0, 1)
    }
    pub(super) fn far_go_on(&mut self, _: &mut Context<Self>) {}
    pub(super) fn connect(&self, _: &Tokens, _: &mut Context<Self>) -> Vec<AnyElement> {
        Vec::new()
    }
    pub(super) fn pick(&self, _: &Tokens, _: &mut Context<Self>) -> Vec<AnyElement> {
        Vec::new()
    }
    pub(super) fn copying(&self, _: &Tokens) -> Vec<AnyElement> {
        Vec::new()
    }
    pub(super) fn far_revoke(&self) -> Option<AnyElement> {
        None
    }
    pub(crate) fn far_pill(&self, _: &gpui::App) -> Option<gpui::Div> {
        None
    }
}
