//! Folio's updater, without any interface: signed release indexes per channel, channel rules,
//! verified downloads, the backup gate and applying an update on Windows, macOS and Linux.
//! The app (`folio-app`, Ajustes › Actualizaciones) drives it through [`Updater`].
//!
//! Nothing that has not passed the signature (index) and the size and SHA-256 (file) checks is ever
//! run or put in place of Folio.

pub mod apply;
pub mod channel;
pub mod download;
pub mod error;
#[cfg(feature = "backups")]
pub mod gate;
pub mod index;
pub mod page;
pub mod policy;
pub mod state;
pub mod store;
pub mod updater;
pub mod version;

#[cfg(test)]
mod testserver;

pub use apply::{Applied, InstallKind};
pub use channel::{Channel, Edition, Identity, identity};
pub use error::UpdateError;
#[cfg(feature = "backups")]
pub use gate::GateNotebook;
pub use index::{ReleaseIndex, SecretKey, TrustedKeys};
pub use policy::{Decision, Offer};
pub use state::{Phase, StartOutcome, Target, UpdateState};
pub use updater::{ApplyStep, Busy, Updater};
pub use version::{Version, current_version};
