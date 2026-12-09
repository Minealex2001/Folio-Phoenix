//! Folio store: prototype of the SQLite-based notebook format ("v2").
//!
//! One SQLite file (WAL) per notebook; `folio-core` supplies the model
//! (`Block`, `PageMeta`) and the v1 reader/writer used for import/export.

pub mod order;
pub mod schema;
pub mod search;
pub mod synth;

mod store;
mod v1io;

pub use search::{SearchHit, fts_query};
pub use store::{BlockPatch, Counts, Inserted, InsertedBlock, OpRecord, Store, StoreOptions, Synchronous, file_sizes};
pub use v1io::{ExportReport, ImportReport};
