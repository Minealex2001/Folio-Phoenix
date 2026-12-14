//! The closed registry of Quill's tools (docs/QUILL_ARQUITECTURA.md, «Memoria, acciones y MCP»). The same list
//! serves Quill's chat and the local MCP server: nothing outside it can run, and nothing here touches security
//! settings, keys, Quill's own settings or anything outside the open notebook.
//!
//! Reading never asks. Every change belongs to one [`Action`]: the permission («Permitir siempre / una vez /
//! Nunca») is remembered per action, except [`Action::DeleteForever`], which always asks.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Kinds of change, the unit of «Permitir siempre» and «Nunca» (Ajustes › Quill › Permisos).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Add, change or remove blocks in an existing page.
    EditPage,
    /// Create a page (with its first blocks).
    CreatePage,
    /// Rename, move, or change the icon of a page.
    OrganizePages,
    /// Create tasks, mark them done or not, change their date.
    Tasks,
    /// Move a page to the trash (it can be restored).
    Trash,
    /// Delete for ever (a page in the trash, or empty the trash). Always asks; no «siempre», no «nunca» kept.
    DeleteForever,
    /// Appearance settings only: theme, accent, title font. Never security, accounts, keys or Quill's own.
    Appearance,
}

impl Action {
    pub const ALL: [Action; 7] =
        [Action::EditPage, Action::CreatePage, Action::OrganizePages, Action::Tasks, Action::Trash, Action::DeleteForever, Action::Appearance];

    pub fn id(self) -> &'static str {
        match self {
            Action::EditPage => "edit_page",
            Action::CreatePage => "create_page",
            Action::OrganizePages => "organize_pages",
            Action::Tasks => "tasks",
            Action::Trash => "trash",
            Action::DeleteForever => "delete_forever",
            Action::Appearance => "appearance",
        }
    }

    pub fn from_id(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.id() == s)
    }

    /// Spanish name for cards and Ajustes ("Editar páginas").
    pub fn label(self) -> &'static str {
        match self {
            Action::EditPage => "Editar páginas",
            Action::CreatePage => "Crear páginas",
            Action::OrganizePages => "Organizar páginas",
            Action::Tasks => "Tareas",
            Action::Trash => "Mover a la papelera",
            Action::DeleteForever => "Borrar para siempre",
            Action::Appearance => "Apariencia",
        }
    }

    /// «Permitir siempre» is offered (false only for deleting for ever).
    pub fn can_always(self) -> bool {
        self != Action::DeleteForever
    }
}

/// What the user decided for an action (kept per installation, Ajustes › Quill › Permisos).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    #[default]
    Ask,
    Always,
    Never,
}

/// The answer to one permission card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    AllowAlways,
    AllowOnce,
    /// Never for this action type (kept as [`Rule::Never`]).
    Never,
    /// Only this request (requests that came from a meeting's or a page's text, MCP «Denegar»).
    No,
}

/// One tool of the registry.
#[derive(Clone, Debug)]
pub struct ToolDef {
    pub name: &'static str,
    /// For the model: what it does and when to use it (Spanish is fine; models read both).
    pub description: &'static str,
    /// JSON Schema of the arguments (the subset every provider accepts).
    pub parameters: Value,
    /// `None`: reads (never asks).
    pub action: Option<Action>,
}

/// Who is calling: Quill's chat, or an MCP client (by the name it gave in `initialize`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    Chat { conversation_id: Option<String> },
    Mcp { client: String },
}

/// Where the content that led to a call came from, so «Permitir siempre» does not apply when the turn read
/// text Quill does not trust to give orders (a meeting transcript today; the web later).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Taint {
    /// This turn read a meeting transcript (through search or a tool).
    pub meeting_text: bool,
}

impl Taint {
    pub fn any(self) -> bool {
        self.meeting_text
    }
}
