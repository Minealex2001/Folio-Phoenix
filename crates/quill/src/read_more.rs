//! Read tools added after the first registry (owned by the «more tools» work; see docs/QUILL_ARQUITECTURA.md).
//! [`crate::read_tools::run_read`] sends here every read tool it does not know itself.

use folio_store::Store;
use serde_json::{Map, Value};

use crate::agent::ToolOutcome;
use crate::read_tools::ReadCtx;

/// This module runs the read tool `name`.
pub fn handles(_name: &str) -> bool {
    false
}

/// Run one of the tools [`handles`] says yes to.
pub fn run(_store: &Store, name: &str, _m: &Map<String, Value>, _ctx: &ReadCtx) -> Result<ToolOutcome, String> {
    Err(format!("No existe la herramienta «{name}»."))
}

/// The pages such a call reads by name (an MCP host asks before reading one outside its list).
pub fn pages_targeted(_store: &Store, _name: &str, _m: &Map<String, Value>) -> Vec<String> {
    Vec::new()
}
