//! Notebooks in a browser. [`start`] once, in a dedicated worker (the only place where a browser lets files
//! be used without waiting), before anything else of this crate; from then on the store works as on a
//! computer, with one difference: a notebook is open once at a time (SQLite cannot share it there).

use std::io;

use anyhow::{Result, anyhow};
use rusqlite::Connection;
use rsqlite_vfs::VfsFilesManager;
use sqlite_wasm_vfs::sahpool::{OpfsSAHPoolCfgBuilder, OpfsSAHPoolUtil, install};

use crate::fs::web::{Bases, mount};

/// Where the files that are not databases are kept (see `fs/web.rs`).
const FILES: &str = "files.db";
/// Files that can be opened besides those there are: each notebook takes two or three.
const SPARE: usize = 12;

struct Pool(OpfsSAHPoolUtil);

fn io_err(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

impl Bases for Pool {
    fn contains(&self, name: &str) -> bool {
        self.0.contains(name).unwrap_or(false)
    }
    fn remove(&self, name: &str) -> io::Result<bool> {
        self.0.remove(name).map_err(io_err)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.0.remove(to).map_err(io_err)?;
        self.0.rename(from, to).map_err(io_err)
    }
}

/// Open this site's storage, in the folder `dir` of it. Fails if another tab has it.
pub async fn start(dir: &str) -> Result<()> {
    let cfg = OpfsSAHPoolCfgBuilder::new().directory(dir).build();
    let pool = install::<sqlite_wasm_rs::WasmOsCallback>(&cfg, true).await.map_err(|e| anyhow!("the browser's storage: {e}"))?;
    let used = pool.names().map_err(|e| anyhow!("{e}"))?.len();
    pool.ensure_capacity(used + SPARE).await.map_err(|e| anyhow!("{e}"))?;
    let db = Connection::open(FILES)?;
    db.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.pragma_update(None, "synchronous", "NORMAL")?;
    mount(db, Box::new(Pool(pool)))?;
    Ok(())
}
