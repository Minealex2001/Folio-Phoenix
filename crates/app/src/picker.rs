//! The system's dialogs for choosing files, and its clipboard. In a browser they are its own: what is chosen is copied into
//! Folio's files, so that whoever asked gets a path as always, and what is «saved» there is given to the browser as a
//! download when it has been written.

use std::path::{Path, PathBuf};

use futures::channel::oneshot::Receiver;
use gpui::{App, ClipboardItem, PathPromptOptions};

#[cfg(not(target_arch = "wasm32"))]
pub fn paths(cx: &App, options: PathPromptOptions) -> Receiver<anyhow::Result<Option<Vec<PathBuf>>>> {
    cx.prompt_for_paths(options)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn new_path(cx: &App, dir: &Path, name: Option<&str>) -> Receiver<anyhow::Result<Option<PathBuf>>> {
    cx.prompt_for_new_path(dir, name)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn clipboard(cx: &App) -> Option<ClipboardItem> {
    cx.read_from_clipboard()
}

#[cfg(target_arch = "wasm32")]
pub use crate::web::{clipboard, new_path, paths};
