//! The web: a page cannot be over other programs.

use gpui::App;

pub fn enabled() -> bool {
    false
}

pub fn toggle(_: &mut App) {}

pub mod settings {
    use gpui::{AnyElement, App, IntoElement, div};

    pub fn section(_: &App) -> AnyElement {
        div().into_any_element()
    }
}
