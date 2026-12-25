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
//! - [`crypto`]: HKDF labels, key wrapping, HPKE (RFC 9180), signatures with a context.
//! - [`opaque`]: OPAQUE (RFC 9807) for the account's and notebooks' passwords.
//! - [`recovery`]: printable recovery keys (same format as the local notebooks').
//! - [`account`]: account key, slots, identity, signed device list.
//! - [`prf`]: the account-key slot a passkey opens (WebAuthn PRF), and the PRF output sealed by the
//!   server's page for the app.
//! - [`renew`]: a new account key and identity when a device is taken out.
//! - [`link`]: the account key from a signed-in device to a new one with a short code (SPAKE2).
//! - [`invite`]: inviting someone to a notebook, and accepting.
//! - [`roster`]: notebook keys per epoch, envelopes, member keys, signed roster.
//! - [`team`]: a team: its signed document, its identity and key, its invitations.
//! - [`backup`]: a notebook's backup, sealed in pieces with the account key.
//! - [`versions`]: a page's versions (its history), sealed with the notebook keys.
//! - [`page`]: a page published in the web: its files, the HTML that is taken, the private link.
//! - [`settings`]: the settings an account's devices share.
//! - [`api`]: HTTP bodies of the account and key routes.
//!
//! Formats and labels: docs/FOLIO_CLOUD_CRIPTO.md.
//!
//! What the server can do with this crate: parse a header and check a signature (it holds device
//! public keys only). What it cannot: open a body (it never holds a [`keys::NotebookKeys`], an account key or
//! a private identity key; slots and envelopes it stores are sealed to keys it does not have).

pub mod account;
pub mod api;
pub mod backup;
pub mod crypto;
pub mod ink;
pub mod invite;
pub mod presence;
pub mod keys;
pub mod link;
pub mod names;
pub mod opaque;
pub mod page;
pub mod pin;
pub mod prf;
pub mod recovery;
pub mod renew;
pub mod roster;
pub mod seal;
pub mod settings;
pub mod team;
pub mod versions;
pub mod wire;

pub use keys::NotebookKeys;
pub use seal::{DeviceSigner, Header, Kind, Parsed, SealError, SigningKeyPair};
pub use uuid::Uuid;
pub use wire::{ClientMsg, ErrorCode, Reject, ServerMsg, WireError};
