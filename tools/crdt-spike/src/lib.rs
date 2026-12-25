//! Spike C0 de Folio Cloud: el mismo modelo de página y de árbol en Loro, Automerge y Yrs.
//! Solo datos generados con semilla fija. Nada de datos reales.
pub mod automerge_impl;
pub mod data;
pub mod loro_impl;
pub mod markup;
pub mod model;
pub mod scenarios;
pub mod tree_fix;
pub mod yrs_impl;

pub use model::*;
