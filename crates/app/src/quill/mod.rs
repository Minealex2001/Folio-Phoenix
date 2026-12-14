//! Quill in the app (first delivery: ask the notebook, answers with citations, read only). See
//! docs/QUILL_ARQUITECTURA.md. `service.rs` holds the state and runs the work off the UI thread; the other
//! files draw it: the panel tab, the full screen («Quill» in the menu), Ajustes › Quill, the set-up flow
//! and the consent sheet. Retrieval and prompts are `folio-quill`; models are `folio-llm`.
//!
//! Debug-only test hooks: read only under `cfg(debug_assertions)` (`service::debug_env`); a release build
//! never reads them and can never build the fake provider (tests in `backend.rs`):
//! - `FOLIO_QUILL_FAKE=1`: Quill on with the deterministic fake provider, without touching `quill.json`.
//! - `FOLIO_QUILL_FAKE_MODEL=<fake|fake-slow|fake-truncated|fake-error-<kind>>`: its script (`folio_llm::fake`).
//! - `FOLIO_QUILL_FAKE_DELAY_MS=<ms>`: pause between streamed words (40 by default).
//! - `FOLIO_QUILL_FAKE_AS=<mistral|openai|anthropic|gemini|ollama|lmstudio>`: the fake plays that provider (its
//!   consent sheet, its «salió del equipo» line), still with no network.

pub mod answer_text;
mod backend;
mod chat;
mod consent;
mod engine_glue;
mod engine_impl;
mod glue;
pub mod keys;
mod panel;
pub mod prefs;
mod screen;
pub mod service;
mod settings;
mod setup;
mod view;

use gpui::{AnyElement, App, AppContext, Context, Entity, Global, IntoElement};

pub use panel::panel_column;
pub use service::QuillHub;
pub use view::{Place, QuillView};

/// The Quill tab of the right panel (shown first; the other tabs keep their numbers).
pub const TAB_QUILL: usize = 4;

/// The hub and its views, owned by the window.
pub struct Quill {
    pub hub: Entity<QuillHub>,
    pub panel: Entity<QuillView>,
    pub full: Entity<QuillView>,
    pub overlays: Entity<QuillView>,
    #[allow(dead_code)]
    pub settings: Entity<QuillView>,
}

struct SettingsPane(Entity<QuillView>);
impl Global for SettingsPane {}

impl Quill {
    pub fn new<V: 'static>(cx: &mut Context<V>) -> Self {
        let hub = cx.new(QuillHub::new);
        let mk = |place: Place, cx: &mut Context<V>| {
            let h = hub.clone();
            cx.new(|cx| QuillView::new(h, place, cx))
        };
        let panel = mk(Place::Panel, cx);
        let full = mk(Place::Full, cx);
        let overlays = mk(Place::Overlays, cx);
        let settings = mk(Place::Settings, cx);
        cx.set_global(SettingsPane(settings.clone()));
        Self { hub, panel, full, overlays, settings }
    }
}

/// Ajustes › Quill (drawn by the hub of the window).
pub fn settings_pane(cx: &App) -> AnyElement {
    match cx.try_global::<SettingsPane>() {
        Some(p) => p.0.clone().into_any_element(),
        None => folio_ui::surfaces::EmptyState::new(folio_ui::IconName::Sparkles, "Quill").description("No disponible en esta ventana.").into_any_element(),
    }
}
