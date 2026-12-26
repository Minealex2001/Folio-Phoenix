//! Music in a browser: Folio for the web has none (its player and its keyring are of a computer).

use gpui::{AnyElement, App, Context, Render, WeakEntity, Window, div, prelude::*};

use crate::app::FolioApp;

#[derive(Clone, Debug, PartialEq)]
pub enum MusicMenu {}

pub struct MusicCard;

impl MusicCard {
    pub fn make(_: &mut App) -> Option<gpui::Entity<Self>> {
        None
    }

    pub fn in_page(&self, _: &App) -> bool {
        false
    }
}

impl Render for MusicCard {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub struct MusicPage;

impl Render for MusicPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub fn playable(_: &str) -> bool {
    false
}

pub fn play_url(_: &str, _: &mut App) {}

pub fn watch<V: 'static>(_: &mut Context<V>) -> Option<gpui::Subscription> {
    None
}

pub fn connected(_: &App) -> Option<bool> {
    None
}

pub fn home_card(_: &folio_ui::Tokens, _: f32, _: &mut App) -> Option<AnyElement> {
    None
}

pub fn zen(_: bool, _: &mut App) {}

pub fn start(_: std::path::PathBuf, _: WeakEntity<FolioApp>, _: &mut App) {}

impl FolioApp {
    pub(crate) fn show_music(&mut self, _: &mut Context<Self>) {}

    pub(crate) fn show_music_settings(&mut self, _: &mut Context<Self>) {}

    pub(crate) fn open_music_view(&mut self, _: &mut Context<Self>) {}

    pub(crate) fn music_seen(&self, _: bool, _: &mut Context<Self>) {}

    pub(crate) fn close_music_tab(&mut self, _: &mut Context<Self>) {}

    pub(crate) fn render_player(&self, _: &folio_ui::Tokens, _: &Window, _: &mut Context<Self>) -> Option<AnyElement> {
        None
    }

    pub(crate) fn music_menu(&self, what: &MusicMenu, _: &mut Context<Self>) -> folio_ui::overlays::Menu {
        match *what {}
    }
}
