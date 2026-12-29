//! Quill in the app (first delivery: ask the notebook, answers with citations, read only). See
//! docs/QUILL_ARQUITECTURA.md. `service.rs` holds the state and runs the work off the UI thread; the other
//! files draw it: the panel tab, the full screen («Quill» in the menu), Ajustes › Quill, the set-up flow
//! and the consent sheet. Retrieval and prompts are `folio-quill`; models are `folio-llm`.
//!
//! Debug-only test hooks: read only under `cfg(debug_assertions)` (`service::debug_env`); a release build
//! never reads them and can never build the fake provider (tests in `backend.rs`):
//! - `FOLIO_QUILL_FAKE=1`: Quill on with the deterministic fake provider, without touching `quill.json`.
//! - `FOLIO_QUILL_FAKE_MODEL=<fake|fake-slow|fake-truncated|fake-error-<kind>>`: its script (`folio_llm::fake`).
//! - `FOLIO_QUILL_FAKE_MODELS=<fichero>`: one fake script per question of the run (line N for question N, the last
//!   repeats), e.g. `fake-tool:rename_page:{"page":"Ideas","title":"X"}`, to try every change tool in one session.
//! - `FOLIO_QUILL_FAKE_TAINT=1`: every read counts as text of a meeting (the permission card's «No» variant).
//! - `FOLIO_TEST_AREA_DRAFT=<texto con \n>`: multi-line text areas (`crate::textarea`) start with that text.
//! - `FOLIO_QUILL_FAKE_DELAY_MS=<ms>`: pause between streamed words (40 by default).
//! - `FOLIO_QUILL_SLEEP_SECS=<s>`: the mascot falls asleep after that long unused (10 min by default; corner.rs).
//! - `FOLIO_QUILL_FAKE_AS=<mistral|openai|anthropic|gemini|meta|deepseek|ollama|lmstudio>`: the fake plays that provider (its
//!   consent sheet, its «salió del equipo» line), still with no network.
//! - `FOLIO_QUILL_TEST_SERVER=http://127.0.0.1:<port>`: requests to `https://<host>/<path>` (model lists, «Probar»,
//!   questions) go to `<server>/<host>/<path>`, a local stand-in (`backend::test_wire_url`).

pub mod answer_text;
pub(crate) mod attachments;
mod backend;
// Actions with permission: the chat's tool host, the permission card (reusable) and the list of changes.
pub mod changes;
pub mod host;
pub mod permission_card;
pub(crate) mod chat;
mod consent;
pub(crate) mod context;
// Quill's face (the mascot of the approved mockup) and «Quill en la esquina».
pub mod corner;
pub mod mascot;
// Quill on a meeting: the summary, the speakers' names and the questions of the meeting screen.
pub mod meeting;
pub(crate) mod dictation;
pub mod draw;
pub mod plan_view;
pub mod flows_view;
pub mod live_help;
// Several connections and models: the chip's menu, using and removing connections.
mod cloud_ui;
mod connections;
mod engine_glue;
pub(crate) mod engine_impl;
mod glue;
pub mod keys;
// Automatic memory: the learner, Quill › Memoria, «Importar de otra IA» and its section of Ajustes.
pub mod learn;
pub mod memory_import;
pub mod memory_view;
pub mod settings_memory;
// The local MCP server: the host, its lifecycle and dialogs; Ajustes › Quill › «Conectar otras apps (MCP)».
pub mod mcp_glue;
pub mod settings_mcp;
// Quill using other apps' MCP servers: the client glue and Ajustes › Quill › «Herramientas externas (MCP)».
pub mod ext_mcp;
// Quill's own tools for GitHub Copilot inside Quill: a private MCP server per question on the chat's host.
pub mod copilot_bridge;
pub mod settings_ext_mcp;
// Quill and the web: `buscar_web` / `leer_web` and Ajustes › Quill › Web.
pub mod web_tools;
pub mod settings_web;
mod panel;
pub mod prefs;
mod screen;
pub mod service;
mod settings;
// «Qué usa cada cosa»: the model of each task (Ajustes › Quill › Modelo y proveedor).
mod settings_tasks;
// «Consumo»: the conversation's total in the chat's header and Ajustes › Quill › Consumo.
pub(crate) mod settings_usage;
pub(crate) mod setup;
mod setup_copilot;
mod temporary;
pub use folio_quill::usage;
pub mod suggest;
// Quill inside the editor (proposals on a selection, an empty line, `/quill`): logic and its hub glue.
pub mod others;
pub mod inline;
pub mod inline_view;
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
    /// «Quill en la esquina» (`corner.rs`): drawn by the chrome, bottom right.
    pub corner: Entity<QuillView>,
    #[allow(dead_code)]
    pub settings: Entity<QuillView>,
    /// The local MCP server (`mcp_glue.rs`) and its questions over the window.
    pub mcp: Entity<mcp_glue::McpGlue>,
    pub mcp_dialogs: Entity<mcp_glue::McpDialogs>,
}

struct SettingsPane(Entity<QuillView>);
impl Global for SettingsPane {}

impl Quill {
    pub fn new<V: 'static>(cx: &mut Context<V>) -> Self {
        // Calendar tools read and write local wall times (`folio_quill::actions`).
        folio_quill::actions::set_local_offset(crate::cal_data::offset_at);
        let hub = cx.new(QuillHub::new);
        let mk = |place: Place, cx: &mut Context<V>| {
            let h = hub.clone();
            cx.new(|cx| QuillView::new(h, place, cx))
        };
        let panel = mk(Place::Panel, cx);
        let full = mk(Place::Full, cx);
        let overlays = mk(Place::Overlays, cx);
        let corner = mk(Place::Corner, cx);
        let settings = mk(Place::Settings, cx);
        cx.set_global(SettingsPane(settings.clone()));
        let (mcp, mcp_dialogs) = mcp_glue::create(hub.clone(), cx);
        ext_mcp::install();
        settings_ext_mcp::install(hub.clone(), cx);
        settings_web::install(hub.clone(), cx);
        Self { hub, panel, full, overlays, corner, settings, mcp, mcp_dialogs }
    }
}

/// The sub-pages of Ajustes › «Quill e IA», shown indented under it in the Ajustes sidebar only while it is
/// selected (owner, 2026-12-14: not one long vertical page). A page appears only once it has something real
/// in it: «Permisos» waits for the actions interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SettingsPage {
    /// On/off and what Quill is.
    #[default]
    General,
    /// Provider, region, key, model, advanced address, consent per provider.
    Model,
    /// What Quill may change on its own (rules per kind of action).
    Permissions,
    /// Automatic memory: sources, learning.
    Memory,
    /// «Conectar otras apps (MCP)»: Folio as a server.
    Apps,
    /// «Herramientas externas (MCP)»: Quill using other apps' servers.
    External,
    /// The notebook's index, meaning search and the engine's models on disk.
    Index,
    /// «Consumo»: tokens per connection, today and this month, and the soft limits (`settings_usage.rs`).
    Usage,
    /// «Web»: let Quill read and search the web (`settings_web.rs`).
    Web,
    /// «En el ordenador»: Quill over any program (`crate::assist`).
    Computer,
}

impl SettingsPage {
    /// The pages offered today, in order.
    pub fn offered() -> &'static [SettingsPage] {
        if cfg!(target_arch = "wasm32") {
            // Other apps cannot reach a page, nor it them; the index there is only words, and keeps itself.
            return &[SettingsPage::General, SettingsPage::Model, SettingsPage::Usage, SettingsPage::Permissions, SettingsPage::Memory, SettingsPage::Web];
        }
        &[SettingsPage::General, SettingsPage::Computer, SettingsPage::Model, SettingsPage::Usage, SettingsPage::Permissions, SettingsPage::Memory, SettingsPage::Apps, SettingsPage::External, SettingsPage::Web, SettingsPage::Index]
    }
    pub fn label(self) -> &'static str {
        use folio_i18n::tr_static;
        match self {
            SettingsPage::General => tr_static!("quillui-misc-page-general"),
            SettingsPage::Model => tr_static!("quillui-misc-page-model"),
            SettingsPage::Permissions => tr_static!("quillui-misc-page-permissions"),
            SettingsPage::Memory => tr_static!("quillui-misc-page-memory"),
            SettingsPage::Apps => tr_static!("quillui-misc-page-apps"),
            SettingsPage::External => tr_static!("quillui-misc-page-external"),
            SettingsPage::Index => tr_static!("quillui-misc-page-index"),
            SettingsPage::Usage => tr_static!("quillui-misc-page-usage"),
            SettingsPage::Web => tr_static!("quillui-misc-page-web"),
            SettingsPage::Computer => tr_static!("assist-pc-page"),
        }
    }
    /// Extra words for the Ajustes search.
    pub fn keywords(self) -> &'static str {
        match self {
            SettingsPage::General => "activar quill asistente enable assistant",
            SettingsPage::Model => "modelo proveedor model provider key clave api mistral openai claude gemini meta deepseek ollama lm studio region europa url avanzado",
            SettingsPage::Permissions => "permisos permitir siempre nunca acciones cambios permissions allow always never actions changes",
            SettingsPage::Memory => "memoria recuerdos aprender importar memory memories learn import",
            SettingsPage::Apps => "mcp conectar apps claude desktop cursor token cliente connect client",
            SettingsPage::External => "mcp herramientas externas external tools servers jira empresa company oauth iniciar sesion sign in usar otras apps",
            SettingsPage::Index => "indice busqueda significado motor modelos descargados index search meaning engine models downloaded",
            SettingsPage::Usage => "consumo tokens gasto creditos limite coste factura uso aviso mes usage spending credits limit cost bill month",
            SettingsPage::Web => "web internet buscar buscador search engine browser navegador enlaces links brave searxng qwant ecosia staan tavily kagi",
            SettingsPage::Computer => "asistente pildora atajo voz hablar mensajes whatsapp temporizador volumen assistant pill shortcut voice speak messages timer volume",
        }
    }
}

/// The page Ajustes is showing (read by the hub's `render_settings` and the section files).
#[derive(Clone, Copy, Default)]
pub struct SettingsPageGlobal(pub SettingsPage);
impl Global for SettingsPageGlobal {}

/// The current sub-page of Ajustes › Quill.
pub fn settings_page(cx: &App) -> SettingsPage {
    cx.try_global::<SettingsPageGlobal>().map(|g| g.0).unwrap_or_default()
}

/// Show another sub-page: redraws Quill's settings view.
pub fn set_settings_page(page: SettingsPage, cx: &mut App) {
    cx.set_global(SettingsPageGlobal(page));
    if let Some(p) = cx.try_global::<SettingsPane>().map(|p| p.0.clone()) {
        p.update(cx, |_, cx| cx.notify());
    }
}

/// Ajustes › Quill (drawn by the hub of the window).
pub fn settings_pane(cx: &App) -> AnyElement {
    match cx.try_global::<SettingsPane>() {
        Some(p) => p.0.clone().into_any_element(),
        None => folio_ui::surfaces::EmptyState::new(folio_ui::IconName::Sparkles, "Quill").description(folio_i18n::tr!("quillui-misc-unavailable")).into_any_element(),
    }
}
