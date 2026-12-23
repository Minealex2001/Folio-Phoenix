//! The files next to a notebook (keys, attachments, markers). On a computer this is `std::fs`, nothing
//! else. A browser has no files a program can open at once, so there they live in an SQLite database of
//! their own (`fs/web.rs`), with the same calls.
//!
//! Whatever the store needs on the web goes through here. Backups, old vaults, and importing or
//! exporting folders are for computers only and use `std::fs`.

use std::path::Path;

#[cfg(not(target_arch = "wasm32"))]
pub use std::fs::*;

#[cfg(any(target_arch = "wasm32", test))]
pub mod web;
#[cfg(target_arch = "wasm32")]
pub use web::*;

pub fn exists(p: &Path) -> bool {
    metadata(p).is_ok()
}

pub fn is_file(p: &Path) -> bool {
    metadata(p).is_ok_and(|m| m.is_file())
}

pub fn is_dir(p: &Path) -> bool {
    metadata(p).is_ok_and(|m| m.is_dir())
}

/// The first 16 bytes of a notebook's database, as many as there are; `None` if it is not there.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn database_head(db: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut head = Vec::new();
    File::open(db).ok()?.take(16).read_to_end(&mut head).ok()?;
    Some(head)
}

/// On the web every notebook is encrypted and SQLite holds its file: these bytes only say that it is
/// there and is not a plain database.
#[cfg(target_arch = "wasm32")]
pub(crate) fn database_head(db: &Path) -> Option<Vec<u8>> {
    is_file(db).then(|| vec![0; 16])
}
