//! What travels between a device and the server (docs/PLAN_FOLIO_CLOUD.md 7.5).
//!
//! **Encoding: CBOR (RFC 8949)**, one value per WebSocket binary frame and per binary HTTP body,
//! preceded by one byte: the protocol's major version. Why CBOR and not postcard:
//! - it is an IETF standard with mature libraries for the clients to come (Kotlin's
//!   kotlinx-serialization-cbor, Swift, JavaScript), while postcard's format exists only in Rust;
//! - it is self-describing: structs travel as maps with named fields, so a minor version can add a
//!   field and an older peer ignores it (postcard is positional: any added field breaks it);
//! - it is compact where it matters: sealed objects are CBOR byte strings (`serde_bytes`), so the
//!   only overhead is the field names of a few small messages.
//!
//! **Versions.** `PROTO_MAJOR` changes only with an incompatible change; a frame with another major
//! is refused with [`WireError::UnsupportedMajor`] before anything else is read, and the server
//! answers a `hello` of another major with [`ErrorCode::UnsupportedVersion`] and closes. `minor`
//! (in `hello` and `welcome`) grows with compatible additions.
//!
//! JSON is used only for errors and the development routes, so they can be tried with `curl`.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const PROTO_MAJOR: u8 = 1;
/// 1: account messages (`LinkRequested`, `LinkEnded`, `PasskeysChanged`), sent only to clients whose `hello`
/// says at least [`MINOR_ACCOUNT`] (an unknown message does not decode).
/// 2: `Unsubscribe`, sent only to servers whose `welcome` says at least [`MINOR_UNSUBSCRIBE`].
/// 3: a session proves itself before it may do anything ([`Reject::Unproven`], [`Reject::ConfirmPassword`],
/// `POST /account/recover` in place of `POST /account/reauth`).
/// 4: suspended accounts ([`Reject::Suspended`], [`ErrorCode::Suspended`]).
/// 5: an account its owner is deleting ([`Reject::Deleting`]), the change of address and the export.
/// 6: `PUT /notebooks/{id}/used` ([`crate::api::UsedBlobs`]), sent only to servers that say at least [`MINOR_USED`].
/// 7: Quill's vectors ([`crate::Kind::Index`]) under `/blobs`, sent only to servers that say at least [`MINOR_INDEX`].
/// 8: attachments in parts ([`crate::keys::blob_part`]), sent only to servers that say at least [`MINOR_PARTS`].
/// 9: a notebook gets a password of its own, or loses it, after it was published (`POST /notebooks/{id}/rekey`,
/// `POST /notebooks/{id}/purge`), asked only of servers that say at least [`MINOR_REKEY`].
/// 10: the space by kinds, plans, backups and pages' versions ([`crate::api::SpaceReport`], `/backups`,
/// `/notebooks/{id}/history`), asked only of servers that say at least [`MINOR_PLANS`].
/// 11: invitations and who is in a notebook ([`crate::api::People`], `/invites`), asked only of servers that say at least
/// [`MINOR_SHARE`]; `InvitesChanged` and `Presence` are sent only to clients that say it.
/// 12: teams ([`crate::team`], `/teams`), asked only of servers that say at least [`MINOR_TEAMS`]. `InvitesChanged` also
/// says that something of a team changed.
/// 13: published pages ([`crate::page`], `/pages`), asked only of servers that say at least [`MINOR_PAGES`].
/// 14: the settings the account's devices share ([`crate::settings`], `/account/settings`); `SettingsChanged` is sent
/// only to clients that say at least [`MINOR_SETTINGS`].
/// 15: batches of a reader ([`crate::Kind::Talk`]), sent only to servers that say at least [`MINOR_TALK`].
pub const PROTO_MINOR: u16 = 15;
pub const MINOR_ACCOUNT: u16 = 1;
pub const MINOR_UNSUBSCRIBE: u16 = 2;
pub const MINOR_USED: u16 = 6;
pub const MINOR_INDEX: u16 = 7;
pub const MINOR_PARTS: u16 = 8;
pub const MINOR_REKEY: u16 = 9;
pub const MINOR_PLANS: u16 = 10;
pub const MINOR_SHARE: u16 = 11;
pub const MINOR_PAGES: u16 = 13;
pub const MINOR_SETTINGS: u16 = 14;
pub const MINOR_TEAMS: u16 = 12;
pub const MINOR_TALK: u16 = 15;

/// The snapshot document key that covers the whole notebook. Only a snapshot under this key lets
/// the server drop the batches it covers (see `folio-cloud`'s compaction).
pub const WHOLE_NOTEBOOK: &str = "*";

/// A notebook a connection wants, and the last `seq` the device has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sub {
    pub notebook: Uuid,
    pub cursor: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientMsg {
    /// First frame of a connection.
    Hello { minor: u16, device: Uuid, session: String, subs: Vec<Sub> },
    /// More notebooks on the same connection.
    Subscribe { subs: Vec<Sub> },
    /// Nothing more of these on this connection.
    Unsubscribe { notebooks: Vec<Uuid> },
    /// A sealed batch (kind `Batch`) for a notebook.
    Push {
        notebook: Uuid,
        #[serde(with = "serde_bytes")]
        batch: Vec<u8>,
    },
    /// Where this device is ([`crate::presence`]), for whoever is subscribed now.
    Presence {
        notebook: Uuid,
        #[serde(with = "serde_bytes")]
        sealed: Vec<u8>,
    },
    Ping { nonce: u64 },
    Pong { nonce: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerMsg {
    Welcome { minor: u16, account: Uuid, server_time_ms: i64, limits: Limits },
    /// A push stored as `seq`.
    Ack { notebook: Uuid, counter: u64, seq: u64 },
    /// A push refused; nothing was stored.
    Rejected { notebook: Uuid, counter: u64, reason: Reject },
    /// A batch of another device (live or catching up from the cursor).
    Batch {
        notebook: Uuid,
        seq: u64,
        #[serde(with = "serde_bytes")]
        batch: Vec<u8>,
    },
    /// Everything up to `seq` was sent; what follows is live.
    CaughtUp { notebook: Uuid, seq: u64 },
    /// The batches after the cursor were compacted away: get the snapshot under
    /// [`WHOLE_NOTEBOOK`] (it covers up to `snapshot_upto`) and subscribe again from there.
    CursorTooOld { notebook: Uuid, snapshot_upto: u64 },
    /// Please upload a snapshot of `doc_key` covering up to at least `upto`.
    NeedSnapshot { notebook: Uuid, doc_key: String, upto: u64 },
    /// A subscription refused (not a member, unknown notebook).
    SubscribeRefused { notebook: Uuid, reason: Reject },
    /// Where another device is; empty: it is gone.
    Presence {
        notebook: Uuid,
        from: Uuid,
        #[serde(with = "serde_bytes")]
        sealed: Vec<u8>,
    },
    /// The notebook's keys moved to a new epoch: fetch the roster and the envelopes again.
    KeysChanged { notebook: Uuid, epoch: u32 },
    /// The roster changed (a member or a device was added or removed): fetch it again.
    MemberChanged { notebook: Uuid },
    /// Another device signed in to this account and asks for its keys (also sent after `welcome`
    /// for each request still open).
    LinkRequested(crate::api::LinkRequest),
    /// That request is over (done, cancelled, too many wrong codes, or expired).
    LinkEnded { link: Uuid },
    /// A passkey of the account was added or removed.
    PasskeysChanged,
    /// An invitation this account made or received changed: ask again.
    InvitesChanged,
    /// The settings the account's devices share have another revision.
    SettingsChanged { rev: u64 },
    Ping { nonce: u64 },
    Pong { nonce: u64 },
    /// Fatal for the connection: the server closes after it.
    Error { code: ErrorCode, message: String },
}

/// Why a push, subscription or upload was refused. The client can explain each one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reject {
    /// The sealed object is larger than the limit.
    TooLarge { max: u64 },
    /// Too many batches per second for this account.
    RateLimited { retry_after_ms: u64 },
    /// The account's storage quota is used up.
    QuotaExceeded { quota: u64, used: u64 },
    /// The account is not a member of the notebook.
    NotMember,
    /// The member may only read.
    ReadOnly,
    UnknownNotebook,
    /// The header does not parse, or does not match the request (kind, notebook, aux).
    BadHeader { detail: String },
    BadSignature,
    /// The header's device is not the connection's device.
    WrongDevice,
    WrongEpoch { expected: u32 },
    /// The device's counter did not go up.
    CounterReplay { last: u64 },
    /// The snapshot covers less than the one already stored.
    StaleSnapshot { stored_upto: u64 },
    /// The session has only an email code behind it: it must prove itself first (password, recovery key,
    /// passkey, or another device).
    Unproven,
    /// The password (or the recovery key) must be proved again: it was not in the last minutes.
    ConfirmPassword,
    /// The server's administrator suspended the account. Nothing is lost; it works again when resumed.
    Suspended,
    /// Its owner asked for the account to be deleted: until then `POST /account/keep` (with a session that
    /// proved itself) keeps it.
    Deleting { at_ms: i64 },
    Internal,
}

impl std::fmt::Display for Reject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Reject::TooLarge { max } => write!(f, "larger than the limit of {max} bytes"),
            Reject::RateLimited { retry_after_ms } => write!(f, "too many batches; retry in {retry_after_ms} ms"),
            Reject::QuotaExceeded { quota, used } => write!(f, "storage quota used up ({used} of {quota} bytes)"),
            Reject::NotMember => f.write_str("not a member of this notebook"),
            Reject::ReadOnly => f.write_str("this member may only read"),
            Reject::UnknownNotebook => f.write_str("unknown notebook"),
            Reject::BadHeader { detail } => write!(f, "bad header: {detail}"),
            Reject::BadSignature => f.write_str("device signature does not verify"),
            Reject::WrongDevice => f.write_str("sealed by another device"),
            Reject::WrongEpoch { expected } => write!(f, "wrong key epoch (expected {expected})"),
            Reject::CounterReplay { last } => write!(f, "device counter did not go up (last {last})"),
            Reject::StaleSnapshot { stored_upto } => write!(f, "a newer snapshot is stored (up to {stored_upto})"),
            Reject::Unproven => f.write_str("this session has not proved itself yet"),
            Reject::ConfirmPassword => f.write_str("the password must be confirmed first"),
            Reject::Suspended => f.write_str("the account is suspended"),
            Reject::Deleting { .. } => f.write_str("the account is being deleted"),
            Reject::Internal => f.write_str("server error"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorCode {
    UnsupportedVersion { supported_major: u8 },
    /// No or unknown session, or a revoked device.
    Unauthorized,
    /// A frame that does not decode, or a message out of order.
    BadMessage,
    /// See [`Reject::Suspended`].
    Suspended,
}

/// The account's limits, sent in `welcome`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    pub max_batch_bytes: u64,
    pub max_snapshot_bytes: u64,
    pub max_blob_bytes: u64,
    pub batches_per_sec: u32,
    pub quota_bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Editor,
    Reader,
}

impl Role {
    pub fn may_write(self) -> bool {
        matches!(self, Role::Owner | Role::Editor)
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Editor => "editor",
            Role::Reader => "reader",
        }
    }
    pub fn parse(s: &str) -> Option<Role> {
        match s {
            "owner" => Some(Role::Owner),
            "editor" => Some(Role::Editor),
            "reader" => Some(Role::Reader),
            _ => None,
        }
    }
}

/// One stored batch (`GET /notebooks/{id}/batches?after=N`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredBatch {
    pub seq: u64,
    #[serde(with = "serde_bytes")]
    pub sealed: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchPage {
    pub batches: Vec<StoredBatch>,
    /// The notebook's latest seq.
    pub head: u64,
    /// Batches up to this seq were deleted after a snapshot (0: none).
    pub compacted_upto: u64,
}

/// The JSON body of an HTTP error.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    /// Set when the refusal is one of the typed ones.
    pub reject: Option<Reject>,
    pub message: String,
    /// With 426: the request was of another major version of the protocol; this is the server's. Every version
    /// keeps this field and `GET /status` as they are, so that an old app can say what happens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proto_major: Option<u8>,
}

/// `GET /status`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub service: String,
    pub version: String,
    pub proto_major: u8,
    pub proto_minor: u16,
    pub dev: bool,
    /// Passkeys work here (the server has a public address).
    #[serde(default)]
    pub passkeys: bool,
    /// SHA-256 (base64url) of the certificates of the Android apps that may use its passkeys.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub android: Vec<String>,
    /// The domain its passkeys are of (their relying party).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passkeys_at: Option<String>,
    /// What whoever runs it called it, on a server of one's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub connections: u64,
    /// Resident memory of the server process, when the system tells.
    pub rss_bytes: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WireError {
    Empty,
    UnsupportedMajor { got: u8, supported: u8 },
    Decode(String),
}

impl std::fmt::Display for WireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WireError::Empty => f.write_str("empty frame"),
            WireError::UnsupportedMajor { got, supported } => {
                write!(f, "protocol major version {got} is not supported (this build speaks {supported})")
            }
            WireError::Decode(e) => write!(f, "frame does not decode: {e}"),
        }
    }
}

impl std::error::Error for WireError {}

/// Version byte + CBOR of `v`.
pub fn encode<T: Serialize>(v: &T) -> Vec<u8> {
    let mut out = vec![PROTO_MAJOR];
    ciborium::into_writer(v, &mut out).expect("CBOR into a Vec cannot fail");
    out
}

/// Check the version byte, then decode the CBOR.
pub fn decode<T: DeserializeOwned>(b: &[u8]) -> Result<T, WireError> {
    let (&major, rest) = b.split_first().ok_or(WireError::Empty)?;
    if major != PROTO_MAJOR {
        return Err(WireError::UnsupportedMajor { got: major, supported: PROTO_MAJOR });
    }
    ciborium::from_reader(rest).map_err(|e| WireError::Decode(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip() {
        let nb = Uuid::from_bytes([1; 16]);
        let msgs = vec![
            ClientMsg::Hello { minor: PROTO_MINOR, device: Uuid::from_bytes([2; 16]), session: "tok".into(), subs: vec![Sub { notebook: nb, cursor: 9 }] },
            ClientMsg::Push { notebook: nb, batch: vec![1, 2, 3] },
            ClientMsg::Ping { nonce: 4 },
        ];
        for m in msgs {
            assert_eq!(decode::<ClientMsg>(&encode(&m)).unwrap(), m);
        }
        let s = ServerMsg::Rejected { notebook: nb, counter: 3, reason: Reject::QuotaExceeded { quota: 10, used: 11 } };
        assert_eq!(decode::<ServerMsg>(&encode(&s)).unwrap(), s);
    }

    #[test]
    fn bytes_are_byte_strings() {
        // 1,000 bytes of payload cost about 1,000 bytes on the wire, not one CBOR integer each.
        let m = ClientMsg::Push { notebook: Uuid::nil(), batch: vec![200u8; 1000] };
        assert!(encode(&m).len() < 1100, "{}", encode(&m).len());
    }

    #[test]
    fn other_major_is_refused() {
        let mut b = encode(&ClientMsg::Ping { nonce: 1 });
        b[0] = 2;
        assert_eq!(decode::<ClientMsg>(&b), Err(WireError::UnsupportedMajor { got: 2, supported: 1 }));
        assert_eq!(decode::<ClientMsg>(&[]), Err(WireError::Empty));
        assert!(matches!(decode::<ClientMsg>(&[1, 0xff, 0x00]), Err(WireError::Decode(_))));
    }

    #[test]
    fn unknown_fields_are_ignored() {
        // A newer minor adds a field: an older peer still reads the message.
        #[derive(Serialize)]
        struct Newer {
            max_batch_bytes: u64,
            max_snapshot_bytes: u64,
            max_blob_bytes: u64,
            batches_per_sec: u32,
            quota_bytes: u64,
            something_new: String,
        }
        let b = encode(&Newer { max_batch_bytes: 1, max_snapshot_bytes: 2, max_blob_bytes: 3, batches_per_sec: 4, quota_bytes: 5, something_new: "x".into() });
        let l: Limits = decode(&b).unwrap();
        assert_eq!(l.batches_per_sec, 4);
    }
}
