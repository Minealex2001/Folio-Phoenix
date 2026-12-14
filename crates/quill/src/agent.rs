//! The turn loop with tools (docs/QUILL_ARQUITECTURA.md, «Memoria, acciones y MCP»): the model answers or calls
//! tools; reads run at once, changes go through the [`ToolHost`] (which asks the user and applies them); the results
//! go back to the model until it answers, up to [`MAX_STEPS`] rounds.
//!
//! No GPUI and no store lock held while the model generates: the host does the work.

use folio_llm::ToolCall;
use serde_json::Value;

use crate::tools::{Action, Taint};

/// Rounds of tool calls in one turn before Quill stops and says so.
pub const MAX_STEPS: usize = 8;

/// What the loop tells the app while a turn runs (besides the streamed text).
#[derive(Clone, Debug, PartialEq)]
pub enum AgentEvent {
    /// A tool started: its name and a short Spanish line («Buscando “demo”», «Leyendo “Lanzamiento”»).
    ToolStarted { call_id: String, tool: String, summary: String },
    /// It finished (ok or not; `summary` says what happened in a few words).
    ToolFinished { call_id: String, ok: bool, summary: String },
    /// A change was applied (its row in `quill_changes`).
    Changed { change_id: i64, action: Action, summary: String },
    /// A new round of the model starts (the text streamed before belongs to the previous round).
    Round(usize),
}

/// The result of one tool call, as the model will read it.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolOutcome {
    /// JSON or text for the model. Notebook text inside is wrapped as data (see `prompt`).
    pub content: String,
    pub ok: bool,
    /// What the call read, for the citations of the final answer and for [`Taint`].
    pub sources: Vec<crate::Source>,
    pub taint: Taint,
}

/// Runs the tools for the loop. The app implements it (store, writer, permission cards); tests use a fake.
pub trait ToolHost: Send {
    /// Run one call. Blocks while a permission card waits for the user (the loop's thread, never the UI's).
    /// `taint` is everything the turn read so far. Errors the model can act on (unknown page, bad arguments,
    /// «el usuario no lo permite») come back as `ToolOutcome { ok: false, .. }`, not as `Err`.
    fn call(&mut self, call: &ToolCall, taint: Taint) -> ToolOutcome;
}

/// Arguments of a call, checked: the object, or a Spanish error for the model.
pub fn object_args(call: &ToolCall) -> Result<&serde_json::Map<String, Value>, String> {
    if !call.valid_json {
        return Err(format!("Los argumentos de «{}» no son JSON válido.", call.name));
    }
    call.arguments.as_object().ok_or_else(|| format!("Los argumentos de «{}» tienen que ser un objeto JSON.", call.name))
}
