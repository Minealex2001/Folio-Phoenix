//! The web: a page cannot be over other programs.

use gpui::App;

pub fn enabled() -> bool {
    false
}

pub fn install(_: &mut App) {}

pub fn toggle(_: &mut App) {}

pub fn oye(_: &App) -> Option<bool> {
    None
}

pub fn toggle_oye(_: &mut App) {}

pub fn hears(_: &App) -> bool {
    false
}

pub fn all_notebooks(_: &App) -> bool {
    false
}

pub mod settings {
    use gpui::{AnyElement, App, IntoElement, div};

    pub fn section(_: &App) -> AnyElement {
        div().into_any_element()
    }
}
