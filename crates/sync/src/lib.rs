//! `folio-sync`: Folio Cloud's sync engine on the device, without UI (docs/PLAN_FOLIO_CLOUD.md 5;
//! phase C2). The app uses it only behind debug-only variables (C2b, `dev`).
//!
//! - [`device`]: this device's id, Ed25519 key and batch counter (a file in C2, the keychain in C3).
//! - [`transport`]: [`Transport`], with the real WebSocket + HTTP one and an in-memory one for tests.
//! - [`engine`]: the loop (outbox → sealed batches → push → ack; batches → verify → open →
//!   `Store::crdt_import`; cursor; snapshots; reconnects; status for a future status bar).
//! - [`bootstrap`]: put a local notebook in the cloud ([`bootstrap::publish`]) and build it on a new
//!   device from the server ([`bootstrap::join`]).
//! - [`dev`]: the app's development wiring (dev account, session cache, insecure passphrase keys).
//!
//! **Portability boundary.** The protocol and the crypto are in `folio-cloud-proto` (no tokio, no
//! files). This crate is the desktop side: tokio, sockets, SQLite through `folio-store`. A web or
//! mobile client reuses `folio-cloud-proto` and writes its own equivalent of this crate.
//!
//! **Keys.** In C2 the caller hands in each notebook's [`folio_cloud_proto::NotebookKeys`]; how the
//! notebook secret reaches each device (HPKE envelopes, OPAQUE, passkey PRF) is C3.

pub mod bootstrap;
pub mod dev;
pub mod device;
pub mod engine;
pub mod transport;

pub use device::{Device, DeviceKeyStore, FileKeyStore};
pub use engine::{Engine, EngineConfig, NotebookStatus, NotebookSync, SyncEvent, SyncState, SyncStatus};
pub use transport::{MemoryHub, MemoryTransport, Rejected, Transport, WsTransport};
