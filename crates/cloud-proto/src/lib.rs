//! Folio Cloud's shared protocol (docs/PLAN_FOLIO_CLOUD.md 6.5 and 7.5): what the server
//! (`folio-cloud`) and the sync engine (`folio-sync`) say to each other, and how a batch, a snapshot
//! or an attachment is sealed and signed.
//!
//! **Portability boundary.** This crate has no tokio, no sockets and no file I/O: only data types,
//! encoding and the crypto. It is the part a future web (wasm) or mobile client reuses as is (zstd
//! is a C library: a wasm build would switch to a pure-Rust decoder behind the same functions).
//! Everything with I/O lives outside: the server in `crates/cloud-server`, the client's transport,
//! timers and store access in `crates/sync`.
//!
//! - [`wire`]: WebSocket frames and HTTP bodies (CBOR), protocol versions, typed rejections.
//! - [`seal`]: the sealed object (header, XChaCha20-Poly1305 body, Ed25519 signature), padding tiers.
//! - [`keys`]: the notebook keys of an epoch, derived with HKDF from one notebook secret, and
//!   attachment ids.
//!
//! What the server can do with this crate: parse a header and check a signature (it holds device
//! public keys only). What it cannot: open a body (it never holds a [`keys::NotebookKeys`]).

pub mod keys;
pub mod seal;
pub mod wire;

pub use keys::NotebookKeys;
pub use seal::{DeviceSigner, Header, Kind, Parsed, SealError, SigningKeyPair};
pub use uuid::Uuid;
pub use wire::{ClientMsg, ErrorCode, Reject, ServerMsg, WireError};
