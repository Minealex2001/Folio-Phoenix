//! OneNote in a browser: its files are read with those of the computer (`onenote.rs`), so here nothing is one.

use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::{Limits, Progress, Tally};

pub fn is_onenote_file(_: &Path) -> bool {
    false
}

pub fn holds_notebook(_: &Path) -> bool {
    false
}

pub struct Converted {
    pub sources: Vec<PathBuf>,
    pub pages: usize,
}

pub fn convert_sources(sources: &[PathBuf], _: Option<&Path>, _: &Limits, _: &Progress, _: &mut Tally, _: &mut Tally) -> Result<Converted> {
    Ok(Converted { sources: sources.to_vec(), pages: 0 })
}
