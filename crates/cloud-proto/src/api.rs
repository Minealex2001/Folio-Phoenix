//! HTTP bodies of the account and key routes (docs/PLAN_FOLIO_CLOUD.md 7.5,
//! docs/FOLIO_CLOUD_CRIPTO.md). All CBOR with the version byte ([`crate::wire::encode`]).
//!
//! | Route | Body | Answer |
//! |---|---|---|
//! | `POST /auth/email/start` | [`EmailStart`] | nothing (always 200) |
//! | `POST /auth/email/verify` | [`EmailVerify`] | [`SessionInfo`] |
//! | `POST /auth/logout` | – | – |
//! | `POST /opaque/register/start` | [`OpaqueStart`] | [`OpaqueReply`] |
//! | `POST /opaque/register/finish` | [`OpaqueFinish`] | – |
//! | `POST /opaque/login/start` | [`OpaqueStart`] | [`OpaqueReply`] |
//! | `POST /opaque/login/finish` | [`OpaqueFinish`] | – |
//! | `PUT /account/setup` | [`AccountSetup`] | – |
//! | `POST /account/reauth` | [`Reauth`] | – |
//! | `GET /account/keys` | – | [`AccountKeys`] |
//! | `PUT /account/slots` | [`PutSlots`] | – |
//! | `PUT /account/devices` | [`PutDeviceList`] | – |
//! | `DELETE /devices/{id}` | – | – |
//! | `GET /accounts/lookup?email=` | – | [`AccountCard`] |
//! | `POST /notebooks` | [`CreateNotebook`] | – |
//! | `GET /notebooks/{id}/roster` | – | [`RosterBundle`] |
//! | `PUT /notebooks/{id}/roster` | [`PutRoster`] | – |
//! | `GET /notebooks/{id}/keys` | – | [`MemberKeys`] |
//! | `PUT /notebooks/{id}/slots` | [`PutSlots`] | – |

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::account::{IdentityPublic, SlotKind};

/// Longest email accepted.
pub const MAX_EMAIL: usize = 254;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailStart {
    pub email: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailVerify {
    pub email: String,
    pub code: String,
    /// The device being signed in, its label and its Ed25519 public key.
    pub device: Uuid,
    pub label: String,
    #[serde(with = "serde_bytes")]
    pub device_key: [u8; 32],
}

/// Whether the account has its keys yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccountState {
    /// Just created by the email code: the device must register the encryption password and put
    /// the keys ([`AccountSetup`]) before anything else.
    New,
    Ready,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub account: Uuid,
    pub device: Uuid,
    /// The session token (only its hash is on the server).
    pub session: String,
    pub state: AccountState,
}

/// Whose OPAQUE record: the account's encryption password, or this account's password of a notebook.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OpaqueScope {
    Account,
    Notebook(Uuid),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpaqueStart {
    pub scope: OpaqueScope,
    #[serde(with = "serde_bytes")]
    pub message: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpaqueReply {
    /// Login only: which server state to finish with.
    pub login: Option<Uuid>,
    #[serde(with = "serde_bytes")]
    pub message: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpaqueFinish {
    pub scope: OpaqueScope,
    pub login: Option<Uuid>,
    #[serde(with = "serde_bytes")]
    pub message: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub kind: SlotKind,
    #[serde(with = "serde_bytes")]
    pub wrapped: Vec<u8>,
}

/// The first device puts the account's keys (only while the account is [`AccountState::New`] and
/// after registering the encryption password).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSetup {
    pub identity: IdentityPublic,
    #[serde(with = "serde_bytes")]
    pub sealed_identity: Vec<u8>,
    pub slots: Vec<Slot>,
    /// Signed [`crate::account::DeviceList`] with this device.
    #[serde(with = "serde_bytes")]
    pub device_list: Vec<u8>,
    /// [`crate::account::AccountKey::proof`].
    #[serde(with = "serde_bytes")]
    pub ak_proof: [u8; 32],
}

/// `POST /account/reauth`: prove the account key (after opening it with the recovery key) to be
/// allowed to replace the encryption password's OPAQUE record and slot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reauth {
    #[serde(with = "serde_bytes")]
    pub ak_proof: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountKeys {
    pub account: Uuid,
    pub identity: IdentityPublic,
    #[serde(with = "serde_bytes")]
    pub sealed_identity: Vec<u8>,
    pub slots: Vec<Slot>,
    #[serde(with = "serde_bytes")]
    pub device_list: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutSlots {
    pub slots: Vec<Slot>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutDeviceList {
    #[serde(with = "serde_bytes")]
    pub signed: Vec<u8>,
}

/// Another account's public card (to add it to a notebook).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountCard {
    pub account: Uuid,
    pub identity: IdentityPublic,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvelopePut {
    pub account: Uuid,
    pub epoch: u32,
    #[serde(with = "serde_bytes")]
    pub sealed: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateNotebook {
    pub notebook: Uuid,
    /// Signed [`crate::roster::Roster`], version 1.
    #[serde(with = "serde_bytes")]
    pub roster: Vec<u8>,
    pub envelopes: Vec<EnvelopePut>,
    /// The owner's member-key slots (own-password notebooks).
    pub slots: Vec<Slot>,
}

/// A new roster version, with the envelopes of a new epoch when it starts one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutRoster {
    #[serde(with = "serde_bytes")]
    pub roster: Vec<u8>,
    pub envelopes: Vec<EnvelopePut>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedDevices {
    pub account: Uuid,
    #[serde(with = "serde_bytes")]
    pub signed: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RosterBundle {
    #[serde(with = "serde_bytes")]
    pub roster: Vec<u8>,
    /// Earlier signed rosters where the owner changed, oldest first.
    pub handovers: Vec<serde_bytes::ByteBuf>,
    /// The signed device list of every account in the roster.
    pub devices: Vec<SignedDevices>,
    /// The notebook's latest seq (where a new epoch would start: `head + 1`).
    pub head: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvelopeOut {
    pub epoch: u32,
    #[serde(with = "serde_bytes")]
    pub sealed: Vec<u8>,
}

/// What the calling account has for a notebook: its envelopes and member-key slots.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberKeys {
    pub own_password: bool,
    pub envelopes: Vec<EnvelopeOut>,
    pub slots: Vec<Slot>,
}

/// `GET /dev/last-code?email=` (servers started with `--dev` only), JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevCode {
    pub code: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{decode, encode};
    use proptest::prelude::*;

    #[test]
    fn bodies_round_trip() {
        let v = OpaqueStart { scope: OpaqueScope::Notebook(Uuid::from_bytes([1; 16])), message: vec![1, 2] };
        assert_eq!(decode::<OpaqueStart>(&encode(&v)).unwrap(), v);
        let b = RosterBundle { roster: vec![1], handovers: vec![serde_bytes::ByteBuf::from(vec![2])], devices: vec![], head: 3 };
        assert_eq!(decode::<RosterBundle>(&encode(&b)).unwrap(), b);
    }

    proptest! {
        #[test]
        fn decoders_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..1024)) {
            let mut b = vec![crate::wire::PROTO_MAJOR];
            b.extend(bytes);
            let _ = decode::<EmailVerify>(&b);
            let _ = decode::<AccountSetup>(&b);
            let _ = decode::<AccountKeys>(&b);
            let _ = decode::<CreateNotebook>(&b);
            let _ = decode::<PutRoster>(&b);
            let _ = decode::<RosterBundle>(&b);
            let _ = decode::<MemberKeys>(&b);
            let _ = decode::<OpaqueFinish>(&b);
        }
    }
}
