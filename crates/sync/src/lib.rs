//! `folio-sync`: Folio Cloud's sync engine on the device, without UI (docs/PLAN_FOLIO_CLOUD.md 5;
//! phases C2–C3c).
//!
//! - [`account`]: the account on this device (sign-in code, OPAQUE password, recovery key, account
//!   key, identity, signed device list) and the notebooks' keys (signed rosters, epochs, envelopes).
//! - [`passkey`]: a passkey through the system's dialog or the server's page; [`link`]: opening the account on a
//!   new device with the help of one that has it.
//! - [`manage`]: the account's space, devices, recovery key and list of notebooks; `removals.rs`: taking a device
//!   out, finished later if it was cut short.
//! - [`find`]: a server of one's own, in the network of the house or at a typed address.
//! - [`share`]: people in a notebook, by invitation; [`team`]: teams, which own notebooks.
//! - [`pages`]: pages published in the web, and bringing one somebody published.
//! - [`ink`]: Quill Cloud.
//! - [`space`]: what takes the account's space, and its backups.
//! - [`secrets`]: where the secrets live (the system keychain; a file only in tests).
//! - [`device`]: this device's id, Ed25519 key (keychain) and batch counter.
//! - [`transport`]: [`Transport`], with the real WebSocket + HTTP one and an in-memory one for tests.
//! - [`engine`]: the loop (outbox → sealed batches → push → ack; batches → verify → open →
//!   `Store::crdt_import_with`, all checked against the signed roster and device lists; cursor;
//!   snapshots; reconnects; status for a future status bar).
//! - [`bootstrap`]: put a local notebook in the cloud ([`bootstrap::publish`]) and build it on a new
//!   device from the server ([`bootstrap::join`]).
//! - [`dev`]: the sign-in code read from a `--dev` server (development and tests).
//!
//! **In a browser** the same crate runs in a worker, over `folio_store::web`: `rt.rs` has its clock and tasks and
//! `transport/web.rs` its network. What needs a computer is not there: the sealed mailbox, the passkey page and
//! the system's dialogs. Secrets are in memory only.
//!
//! **Keys.** Formats and labels are in docs/FOLIO_CLOUD_CRIPTO.md.

// Some of it only the mailbox uses.
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

pub mod account;
pub mod bootstrap;
pub mod dev;
pub mod device;
pub mod engine;
pub mod far;
pub mod find;
pub mod ink;
pub mod link;
#[cfg_attr(target_arch = "wasm32", path = "mailbox_web.rs")]
pub mod mailbox;
pub mod manage;
pub mod pages;
pub mod passkey;
#[cfg(not(target_arch = "wasm32"))]
mod pinned;
#[cfg(not(target_arch = "wasm32"))]
pub mod vouch;
mod removals;
mod ring;
#[doc(hidden)] // the app's own tasks go with it
pub mod rt;
pub mod secrets;
pub mod settings;
pub mod share;
pub mod space;
pub mod team;
pub mod transport;

pub use account::{Account, AccountError, CodeChecked, NewAccount, Place, SignIn, SignedIn, Unlock};
pub use device::{Device, DeviceKeyStore, FileKeyStore, SecretKeyStore};
pub use engine::{Engine, EngineConfig, NotebookAccess, NotebookStatus, NotebookSync, SyncEvent, SyncProblem, SyncState, SyncStatus};
pub use ink::InkAnswer;
pub use link::{LinkGuest, LinkHost};
pub use manage::{AccountInfo, CloudNotebook, DeviceInfo, ServerInfo};
pub use pages::{Found, Published, PublishedPages, ToPublish};
pub use ring::Ring;
pub use share::{Invitation, Pending, Settled, Sharing, SharedWith, read_link};
pub use space::CloudBackup;
pub use team::{Access, Team, TeamDid, TeamEvent, TeamInvitation, TeamNotebook, TeamPending, TeamPerson, TeamRole, read_team_link};
pub use passkey::page::Browser;
pub use passkey::{PasskeyAnswer, PasskeyError, PasskeyProvider, PasskeyRequest};
#[cfg(not(target_arch = "wasm32"))]
pub use transport::public;
pub use engine::Ticket;
pub use transport::{HttpError, MemoryHub, MemoryTransport, Rejected, Transport, Unreachable, WsTransport, http_status};
