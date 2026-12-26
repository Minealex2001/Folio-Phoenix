//! HTTP bodies of the account and key routes (docs/PLAN_FOLIO_CLOUD.md 7.5,
//! docs/FOLIO_CLOUD_CRIPTO.md). All CBOR with the version byte ([`crate::wire::encode`]).
//!
//! | Route | Body | Answer |
//! |---|---|---|
//! | `POST /auth/email/start` | [`EmailStart`] | nothing (always 200) |
//! | `POST /auth/email/verify` | [`EmailVerify`] | [`SessionInfo`] |
//! | `POST /auth/logout` | – | – |
//! | `POST /auth/brief` | – | – |
//! | `POST /opaque/register/start` | [`OpaqueStart`] | [`OpaqueReply`] |
//! | `POST /opaque/register/finish` | [`OpaqueFinish`] | – |
//! | `POST /opaque/login/start` | [`OpaqueStart`] | [`OpaqueReply`] |
//! | `POST /opaque/login/finish` | [`OpaqueFinish`] | – |
//! | `PUT /account/setup` | [`AccountSetup`] | – |
//! | `POST /account/recover` | [`RecoveryProof`] | – |
//! | `GET /account/keys` | – | [`AccountKeys`] |
//! | `PUT /account/slots` | [`PutAccountSlots`] | – |
//! | `PUT /account/devices` | [`PutDeviceList`] | – |
//! | `POST /account/rotate` | [`RotateAccount`] | – (409: the keys changed meanwhile) |
//! | `GET /account/info` | – | [`AccountSpace`] |
//! | `GET /account/space` | – | [`SpaceReport`] |
//! | `POST /account/email/start` | [`ChangeEmail`] | – (409: the address has an account) |
//! | `POST /account/email/finish` | [`ChangeEmailFinish`] | – |
//! | `GET /account/export` | – | what the server knows of the account (JSON, to be saved as it comes) |
//! | `POST /account/delete` | – | [`Deleting`] (409: it owns notebooks others use) |
//! | `POST /account/keep` | – | – (an account being deleted) |
//! | `GET /devices` | – | [`Devices`] |
//! | `DELETE /devices/{id}` | – | [`DeviceRevoked`] |
//! | `GET /accounts/lookup?email=` | – | [`AccountCard`] |
//! | `POST /notebooks` | [`CreateNotebook`] | – |
//! | `GET /notebooks` | – | [`Notebooks`] |
//! | `DELETE /notebooks/{id}` | – | – |
//! | `GET /notebooks/{id}/size` | – | [`JoinSize`] |
//! | `PUT /notebooks/{id}/name` | [`PutName`] | – |
//! | `PUT /notebooks/{id}/used` | [`UsedBlobs`] | [`UsedReply`] |
//! | `POST /notebooks/{id}/clean` | [`Signed`] [`Clean`] | [`Cleaned`] |
//! | `GET /notebooks/{id}/history?after=N` | – | [`Versions`] |
//! | `PUT /notebooks/{id}/history/{version}` | [`PutVersion`] | – |
//! | `GET /notebooks/{id}/history/{version}` | – | the sealed version |
//! | `POST /notebooks/{id}/history/drop` | [`DropVersions`] | – |
//! | `GET /backups` | – | [`Backups`] |
//! | `GET /account/settings` | – | [`AccountSettings`] |
//! | `PUT /account/settings` | [`AccountSettings`], with the revision it comes after | the new revision (409: there is another) |
//! | `GET /pages` | – | [`Pages`] |
//! | `POST /pages` | [`PutPage`] | [`PageStart`] (403: the plan, or only a reader; 409: the address is taken) |
//! | `PUT /pages/{id}/file/{n}` | a file of it ([`crate::page`]) | – |
//! | `POST /pages/{id}/done` | – | – (400: not what Folio writes) |
//! | `PUT /pages/{id}/about` | [`crate::page::About::seal`] | – |
//! | `PUT /notebooks/{id}/pages` | a bool: may its editors publish? | – (only who leads it) |
//! | `DELETE /pages/{id}` | – | – |
//! | `POST /backups` | [`StartBackup`] | – |
//! | `PUT /backups/{id}/piece/{n}` | the sealed piece | – |
//! | `GET /backups/{id}/piece/{n}` | – | the sealed piece |
//! | `POST /backups/{id}/done` | – | – |
//! | `DELETE /backups/{id}` | – | – (409: it is still protected) |
//! | `POST /notebooks/{id}/prove` | – | [`MemberChallenge`] |
//! | `POST /notebooks/{id}/prove/finish` | [`MemberProof`] | – |
//! | `GET /notebooks/{id}/roster` | – | [`RosterBundle`] |
//! | `PUT /notebooks/{id}/roster` | [`PutRoster`] | – |
//! | `GET /notebooks/{id}/people` | – | [`People`] |
//! | `POST /notebooks/{id}/invites` | [`PutInvite`] | – |
//! | `PUT /notebooks/{id}/invites/{invite}/secret` | [`PutInviteSecret`] | – |
//! | `DELETE /notebooks/{id}/invites/{invite}` | – | – |
//! | `POST /notebooks/{id}/leave` | – | – |
//! | `GET /invites` | – | [`Invites`] |
//! | `GET /invites/{id}` | – | [`InviteGot`] |
//! | `POST /invites/{id}/accept` | [`AcceptInvite`] | – |
//! | `POST /invites/{id}/decline` | – | – |
//! | `GET /teams` | – | [`Teams`] |
//! | `POST /teams` | [`PutTeam`] | – (403: the plan has no teams; 409: it pays for one already) |
//! | `PUT /teams/{id}` | [`PutTeam`] | – (409: another version got in first) |
//! | `DELETE /teams/{id}` | – | – (409: it still has notebooks) |
//! | `POST /teams/{id}/leave` | – | – (409: nobody else administrates it) |
//! | `GET /teams/{id}/log` | – | [`TeamLog`] |
//! | `POST /teams/{id}/invites` | [`PutInvite`] | – |
//! | `PUT /teams/{id}/invites/{invite}/secret` | [`PutInviteSecret`] | – |
//! | `DELETE /teams/{id}/invites/{invite}` | – | – |
//! | `GET /team-invites` | – | [`TeamInvites`] |
//! | `GET /team-invites/{id}` | – | [`TeamInviteGot`] |
//! | `POST /team-invites/{id}/accept` | [`AcceptTeamInvite`] | – |
//! | `POST /team-invites/{id}/decline` | – | – |
//! | `GET /notebooks/{id}/team` | – | [`TeamBookKeys`] |
//! | `PUT /notebooks/{id}/team/names` | [`PutBookNames`] | – |
//! | `POST /notebooks/{id}/team/ask` | [`PutAsk`] | – |
//! | `GET /notebooks/{id}/keys` | – | [`MemberKeys`] |
//! | `PUT /notebooks/{id}/slots` | [`PutSlots`] | – |
//! | `POST /auth/passkey/login/start` | – | [`PasskeyOptions`] |
//! | `POST /auth/passkey/login/finish` | [`PasskeyLoginFinish`] | [`PasskeySession`] |
//! | `POST /auth/passkey/register/start` | – | [`PasskeyOptions`] |
//! | `POST /auth/passkey/register/finish` | [`PasskeyRegisterFinish`] | [`PasskeyAdded`] |
//! | `GET /account/passkeys` | – | [`PasskeyList`] |
//! | `DELETE /account/passkeys/{credential id}` | – | – |
//! | `POST /auth/desktop/start` | [`DesktopStart`] | [`DesktopStarted`] |
//! | `POST /auth/desktop/exchange` | [`DesktopExchange`] | [`DesktopResult`] |
//! | `POST /link` | – | [`LinkStarted`] |
//! | `GET /link` | – | [`LinkList`] |
//! | `GET /link/{id}?seen=N` | – | [`LinkView`] (waits up to 25 s for one newer than `seen`) |
//! | `POST /link/{id}/offer` | [`LinkOffer`] | – |
//! | `POST /link/{id}/claim` | [`LinkClaim`] | [`LinkClaimed`] |
//! | `POST /link/{id}/answer` | [`LinkAnswer`] | – |
//! | `POST /link/{id}/grant` | [`LinkGrant`] | – |
//! | `POST /link/{id}/done` | – | – |
//! | `POST /link/{id}/cancel` | – | – |
//!
//! **Sessions.** An email code gives an *unproven* session. It is proven by the encryption password (OPAQUE
//! login), the recovery key (`/account/recover`), a passkey, another device's code (`/link`), or by creating
//! the account (`/account/setup`), and never by the account key. Until then it may only do those things and
//! log out; everything else is refused with [`Reject::Unproven`](crate::wire::Reject::Unproven). The table of
//! routes and what each needs is `ROUTES` in `folio-cloud` (`http.rs`).
//!
//! **Language.** The server writes to an account in the language of its last `Accept-Language` (`es` or `en`).
//!
//! The browser page's own calls (`/auth/desktop/options`, `finish`, `cancel`) are JSON between the page
//! and the server that served it (`folio-cloud`, `desktop.rs`).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::renew::Line;
use crate::account::{CredId, IdentityPublic, SlotKind};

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

/// Move the account to another address: the code goes to that one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeEmail {
    pub email: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeEmailFinish {
    pub email: String,
    pub code: String,
}

/// When the account goes for good.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deleting {
    pub at_ms: i64,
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
    /// Login only: tries left if this one is wrong (0: the password locks for a while). The client is
    /// the one that finds the password wrong, so it is told here.
    #[serde(default)]
    pub tries_left: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpaqueFinish {
    pub scope: OpaqueScope,
    pub login: Option<Uuid>,
    #[serde(with = "serde_bytes")]
    pub message: Vec<u8>,
    /// Registering over an existing password only: the new slot, stored together with the new record, so
    /// there is never a password whose slot it does not open.
    #[serde(default)]
    pub slot: Option<Slot>,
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
    /// [`crate::recovery::RecoveryKey::proof`]: with a recovery slot, and only then.
    #[serde(default, with = "serde_bytes")]
    pub recovery_proof: Option<[u8; 32]>,
}

/// `POST /account/recover`: the session proves the account's recovery key
/// ([`crate::recovery::RecoveryKey::proof`]), before it reads the keys.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryProof {
    #[serde(with = "serde_bytes")]
    pub proof: [u8; 32],
}

/// `PUT /account/slots`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutAccountSlots {
    pub slots: Vec<Slot>,
    /// The new recovery key's proof: with a recovery slot, and only then (both are replaced together).
    #[serde(default, with = "serde_bytes")]
    pub recovery_proof: Option<[u8; 32]>,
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
    /// The server changes the account's keys ([`RotateAccount`]) and takes slots that can be renewed.
    #[serde(default)]
    pub renews: bool,
    /// The keys before these ([`crate::renew::seal_former`]).
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    pub former: Option<Vec<u8>>,
    /// The identities the account had, up to this one ([`crate::renew::Succession`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub line: Vec<serde_bytes::ByteBuf>,
    /// The account key, sealed to the device that asks ([`crate::renew::seal_box`]).
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    pub boxed: Option<Vec<u8>>,
}

/// `POST /account/rotate`: a new account key and identity, all at once or nothing. 409: the account has another
/// identity than the one the succession starts from, or a newer device list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RotateAccount {
    /// [`crate::renew::Succession`]: from the identity of now to `identity`.
    #[serde(with = "serde_bytes")]
    pub succession: Vec<u8>,
    pub identity: IdentityPublic,
    #[serde(with = "serde_bytes")]
    pub sealed_identity: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub former: Vec<u8>,
    /// All the account has from now on: any other goes away.
    pub slots: Vec<Slot>,
    /// The new key for each of the other devices.
    pub boxes: Vec<KeyBox>,
    /// Signed by the new identity, one version up.
    #[serde(with = "serde_bytes")]
    pub device_list: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyBox {
    pub device: Uuid,
    #[serde(with = "serde_bytes")]
    pub sealed: Vec<u8>,
}

/// `PUT /notebooks/{id}/slots`.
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
    /// Of the accounts in the roster that changed their identity.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<Line>,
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

/// `POST /notebooks/{id}/rekey`: the notebook, whose only member is its owner, gets a password of its own or
/// loses it. All or nothing: the roster starts a new epoch, `envelopes` (one for every epoch) take the place of
/// all there were, and `slots` those of the member key (none without a password).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RekeyNotebook {
    #[serde(with = "serde_bytes")]
    pub roster: Vec<u8>,
    pub envelopes: Vec<EnvelopePut>,
    pub slots: Vec<Slot>,
}

/// `POST /notebooks/{id}/invites`, by the owner ([`crate::invite`]). The server keeps it, writes to `email` and never
/// sees the secret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutInvite {
    /// A signed [`crate::invite::Invite`].
    #[serde(with = "serde_bytes")]
    pub invite: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub card: Vec<u8>,
    /// The secret, for the owner's other devices.
    #[serde(with = "serde_bytes")]
    pub kept: Vec<u8>,
    /// Who it is for; without one it is for whoever has the link.
    pub email: Option<String>,
    /// The secret sealed to the account of `email`, if it has one.
    #[serde(default, with = "serde_bytes")]
    pub sealed: Option<Vec<u8>>,
}

/// `PUT /notebooks/{id}/invites/{invite}/secret`: the address invited has an account now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutInviteSecret {
    pub account: Uuid,
    #[serde(with = "serde_bytes")]
    pub sealed: Vec<u8>,
}

/// An invitation as its owner sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InviteSent {
    pub id: Uuid,
    #[serde(with = "serde_bytes")]
    pub invite: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub kept: Vec<u8>,
    pub email: Option<String>,
    /// The account of `email`, when it still needs the secret sealed to it.
    pub unsealed: Option<AccountCard>,
    /// A signed [`crate::invite::Acceptance`], and the address of the account it is of.
    #[serde(default, with = "serde_bytes")]
    pub accepted: Option<Vec<u8>>,
    pub accepted_by: Option<String>,
}

/// An invitation as the person invited sees it (`GET /invites`, `GET /invites/{id}`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InviteGot {
    pub id: Uuid,
    pub notebook: Uuid,
    #[serde(with = "serde_bytes")]
    pub invite: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub card: Vec<u8>,
    /// Not there yet for an account made after the invitation, and never by link.
    #[serde(default, with = "serde_bytes")]
    pub sealed: Option<Vec<u8>>,
    pub owner: AccountCard,
    pub own_password: bool,
    pub members: u32,
    pub bytes: u64,
    /// This account said yes and the owner's Folio has not answered yet.
    pub waiting: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invites {
    pub invites: Vec<InviteGot>,
}

/// `POST /invites/{id}/accept`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptInvite {
    /// A signed [`crate::invite::Acceptance`].
    #[serde(with = "serde_bytes")]
    pub acceptance: Vec<u8>,
    /// Those of its member key, if the notebook has a password (registered before).
    pub slots: Vec<Slot>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub account: Uuid,
    pub email: String,
    /// How they want to be called ([`AccountName`]).
    #[serde(default)]
    pub name: Option<String>,
}

/// `GET /notebooks/{id}/people`: the addresses of its members (what they are is in the roster). `invites` and
/// `leaving`, for the owner only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct People {
    pub people: Vec<Person>,
    pub invites: Vec<InviteSent>,
    /// Members that left: the server serves them nothing any more, and the owner's Folio changes the keys.
    pub leaving: Vec<Uuid>,
}

// ------------------------------------------------------------------ teams

/// A signed [`crate::team::TeamDoc`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutTeam {
    #[serde(with = "serde_bytes")]
    pub doc: Vec<u8>,
}

/// A team as one of its people sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamRow {
    pub id: Uuid,
    #[serde(with = "serde_bytes")]
    pub doc: Vec<u8>,
    /// The documents where its identity changed, oldest first.
    pub handovers: Vec<serde_bytes::ByteBuf>,
    pub people: Vec<Person>,
    pub notebooks: Vec<TeamBookRow>,
    pub space: TeamSpace,
    /// Only for who administrates it.
    pub invites: Vec<InviteSent>,
    /// Who left and is still in the document.
    pub leaving: Vec<Uuid>,
    /// Of its people (and of who left) that changed their identity.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<Line>,
}

/// Its limit is `per_person` for each one who edits. The plan of `payer` says how much that is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamSpace {
    pub used_bytes: u64,
    pub quota_bytes: u64,
    pub per_person: u64,
    pub editors: u32,
    /// `None`: nobody pays for it now, so nothing more is uploaded.
    pub payer: Option<Uuid>,
    /// How many may edit; `None`: as many as there are.
    #[serde(default)]
    pub seats: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamBookRow {
    pub id: Uuid,
    pub own_password: bool,
    pub bytes: u64,
    pub changed_ms: i64,
    /// What this account is in it now (`None`: not let in yet, or not at all).
    pub role: Option<crate::wire::Role>,
    /// Sealed with the team's key, or to this account.
    #[serde(default, with = "serde_bytes")]
    pub name: Option<Vec<u8>>,
    /// This account chose its password and waits for an admin's Folio.
    pub asked: bool,
    /// Its roster is behind the team's document (only for who administrates the team).
    #[serde(default)]
    pub todo: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Teams {
    pub teams: Vec<TeamRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamInviteGot {
    pub id: Uuid,
    pub team: Uuid,
    /// A signed [`crate::team::TeamInvite`].
    #[serde(with = "serde_bytes")]
    pub invite: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub card: Vec<u8>,
    #[serde(default, with = "serde_bytes")]
    pub sealed: Option<Vec<u8>>,
    /// The team's identity.
    pub owner: AccountCard,
    pub members: u32,
    pub notebooks: u32,
    pub waiting: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamInvites {
    pub invites: Vec<TeamInviteGot>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptTeamInvite {
    /// A signed [`crate::team::TeamAcceptance`].
    #[serde(with = "serde_bytes")]
    pub acceptance: Vec<u8>,
}

/// `GET /notebooks/{id}/team`, for who administrates the team that owns it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamBookKeys {
    /// The notebook's keys, sealed to the team's identity.
    pub envelopes: Vec<EnvelopeOut>,
    /// Signed [`crate::team::Ask`]s.
    pub asks: Vec<serde_bytes::ByteBuf>,
    pub names: Vec<BookName>,
}

/// `account`: who it is sealed to; `None`: with the team's key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookName {
    pub account: Option<Uuid>,
    #[serde(with = "serde_bytes")]
    pub sealed: Vec<u8>,
}

/// These and no others. By an admin of its team, or its owner before handing it to one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutBookNames {
    pub team: Uuid,
    pub names: Vec<BookName>,
}

/// Somebody of the team registered their password for the notebook; an admin's Folio lets them in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutAsk {
    #[serde(with = "serde_bytes")]
    pub ask: Vec<u8>,
    pub slots: Vec<Slot>,
}

/// What happened in a team. Kept as text in the protocol: a client shows the ones it knows.
pub mod team_log {
    pub const CREATED: &str = "created";
    pub const RENAMED: &str = "renamed";
    pub const CAME: &str = "came";
    pub const LEFT: &str = "left";
    pub const REMOVED: &str = "removed";
    pub const ROLE: &str = "role";
    /// A notebook became the team's.
    pub const MOVED: &str = "moved";
    /// Or somebody's again.
    pub const GIVEN: &str = "given";
    /// Who enters a notebook changed.
    pub const ACCESS: &str = "access";
    /// Somebody from outside came into a notebook, or went out of it.
    pub const SHARED: &str = "shared";
    pub const UNSHARED: &str = "unshared";
    pub const DELETED: &str = "deleted";
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamLogRow {
    pub at_ms: i64,
    /// One of [`team_log`].
    pub what: String,
    pub who: Uuid,
    pub who_email: Option<String>,
    /// To whom.
    pub whom: Option<Uuid>,
    pub whom_email: Option<String>,
    pub notebook: Option<Uuid>,
    /// Its name, sealed as in [`TeamBookRow`] (also of one deleted).
    #[serde(default, with = "serde_bytes")]
    pub name: Option<Vec<u8>>,
    pub role: Option<String>,
}

/// The newest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamLog {
    pub rows: Vec<TeamLogRow>,
}

/// What was sealed with the keys of earlier epochs and is on the server again under the current one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Purge {
    pub notebook: Uuid,
    /// The notebook's epoch.
    pub epoch: u32,
    /// Batches up to this one, which the stored snapshot must cover (0: none).
    pub upto: u64,
    /// Attachments; their parts go with them.
    pub blobs: Vec<String>,
}

/// `POST /notebooks/{id}/purge`, by a device of the notebook's owner: the session alone does not delete.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedPurge {
    /// A [`Purge`].
    #[serde(with = "serde_bytes")]
    pub body: Vec<u8>,
    /// Ed25519 of the session's device, over [`PURGE_CTX`] and `body`.
    #[serde(with = "serde_bytes")]
    pub sig: Vec<u8>,
}

pub const PURGE_CTX: &[u8] = b"folio-cloud/purge/v1\0";
/// The most attachments of one [`Purge`].
pub const MAX_PURGE: usize = 4096;

// ------------------------------------------------------------------ the account's space, devices and notebooks

/// Of an account's space, the part backups leave free (one in five): notes must not stop syncing because of
/// backups nobody can delete yet. The app shows it as reserved.
pub fn kept_for_sync(quota: u64) -> u64 {
    quota / 5
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSpace {
    pub email: String,
    /// How the person wants to be called; empty: they did not say. `None`: a server from before there were names.
    #[serde(default)]
    pub name: Option<String>,
    /// What the notebooks it owns take, as stored (sealed).
    pub used_bytes: u64,
    pub quota_bytes: u64,
    /// When the recovery key's slot was put.
    pub recovery_ms: Option<i64>,
    /// From minor 10 on.
    #[serde(default)]
    pub plan: Option<PlanInfo>,
    /// The website where plans are seen and changed; `None`: nothing is for sale there.
    #[serde(default)]
    pub plans_at: Option<String>,
    /// The plan is one that is paid.
    #[serde(default)]
    pub paid: Option<PaidPlan>,
}

/// `PUT /account/name`: how the person wants to be called by those they share with. Empty: by their address.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountName {
    pub name: String,
}

/// The longest [`AccountName`], in characters.
pub const MAX_NAME: usize = 60;

/// `name` in one line and with nothing in it that is not seen; `None`: too long.
pub fn tidy_name(name: &str) -> Option<String> {
    // (what turns the text around could make one name look like another)
    let hidden = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    let clean: String = name.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !hidden(*c)).collect();
    let one = clean.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    (one.chars().count() <= MAX_NAME).then_some(one)
}

/// How the payments of a plan go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaidPlan {
    pub renews_ms: i64,
    /// It was cancelled: until when it lasts.
    pub ends_ms: Option<i64>,
    /// The last payment failed.
    pub late: bool,
}

/// What the account's plan gives, besides its space. The administrator sets it: nothing here is fixed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanInfo {
    pub id: String,
    pub name_es: String,
    pub name_en: String,
    /// How long pages' versions are kept (0: not at all).
    pub history_days: u32,
    pub backups: Option<BackupPolicy>,
    /// It may pay for a team.
    #[serde(default)]
    pub team: bool,
    /// Pages may be published (from minor 13 on).
    #[serde(default)]
    pub publish: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupPolicy {
    /// The backups kept of each notebook, not counting the older ones still protected.
    pub keep: u32,
    /// How long nobody can delete a backup.
    pub lock_days: u32,
}

/// `GET /account/space`: what takes the account's space.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceReport {
    pub quota_bytes: u64,
    pub used_bytes: u64,
    pub notebooks: Vec<NotebookSpace>,
    /// Published pages (from minor 13 on).
    #[serde(default)]
    pub published: u64,
}

/// What a notebook the account owns takes. One that is no longer in the cloud has only `backups`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotebookSpace {
    pub id: Uuid,
    /// Pages and everything else that is not below.
    pub pages: u64,
    pub files: u64,
    /// Of `files`, what no page uses any more.
    pub unused: u64,
    pub audio: u64,
    pub history: u64,
    pub backups: u64,
}

/// What `POST /notebooks/{id}/clean` deletes from the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CleanWhat {
    /// The attachments no page uses.
    Unused,
    /// The recordings of meetings.
    Audio,
    /// Pages' versions.
    History,
}

/// Signed by a device of the notebook's owner ([`Signed`], [`CLEAN_CTX`]): the session alone does not delete.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clean {
    pub notebook: Uuid,
    pub what: CleanWhat,
    /// When it was asked, in ms: an old one is refused.
    pub at_ms: i64,
}

pub const CLEAN_CTX: &[u8] = b"folio-cloud/clean/v1\0";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signed {
    #[serde(with = "serde_bytes")]
    pub body: Vec<u8>,
    /// Ed25519 of the session's device, over the context of what `body` is and `body`.
    #[serde(with = "serde_bytes")]
    pub sig: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cleaned {
    pub bytes: u64,
}

// ------------------------------------------------------------------ backups

/// `POST /backups`: a backup is about to come. Its place is kept until it is done, or a day.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartBackup {
    pub id: Uuid,
    pub notebook: Uuid,
    /// As it will be stored ([`crate::backup::sealed_len`]).
    pub bytes: u64,
    pub pieces: u32,
    /// [`crate::backup::Sealer::seal_about`].
    #[serde(with = "serde_bytes")]
    pub about: Vec<u8>,
}

/// The account's backups that are whole, newest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Backups {
    /// `None`: its plan has none. The ones there are can still be restored.
    pub policy: Option<BackupPolicy>,
    pub backups: Vec<BackupRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupRow {
    pub id: Uuid,
    pub notebook: Uuid,
    pub at_ms: i64,
    pub bytes: u64,
    pub pieces: u32,
    #[serde(with = "serde_bytes")]
    pub about: Vec<u8>,
    /// Until then nobody can delete it, the owner of the account neither.
    pub locked_until_ms: i64,
    /// The next one that comes will take its place.
    pub next_out: bool,
}

// ------------------------------------------------------------------ published pages

/// The settings the account's devices share ([`crate::settings::Doc::seal`]). Revision 0: there are none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSettings {
    pub rev: u64,
    #[serde(with = "serde_bytes")]
    pub sealed: Vec<u8>,
}

/// `POST /pages`: a page is about to come, or another version of one that is there. The files follow, and nothing
/// changes for who reads it until `POST /pages/{id}/done`. 409: the address is somebody else's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutPage {
    pub id: Uuid,
    pub notebook: Uuid,
    pub slug: String,
    /// Not sealed: anybody may read it.
    pub open: bool,
    /// Search engines may show it. Only an open one.
    pub find: bool,
    /// [`crate::page::About::seal`].
    #[serde(with = "serde_bytes")]
    pub about: Vec<u8>,
    /// Each file, as it will come. Number 0 is the manifest.
    pub files: Vec<PageFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageFile {
    pub bytes: u64,
    /// SHA-256.
    #[serde(with = "serde_bytes")]
    pub sum: Vec<u8>,
}

/// The answer to `POST /pages`: the files the server does not have from the version before.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageStart {
    pub missing: Vec<u32>,
}

/// `GET /pages`: what the account published, newest first, and what others did from the notebooks it leads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pages {
    /// Its plan lets it publish.
    pub allowed: bool,
    /// Where they are, with its slash. `None`: at the server's own address, under `/p/`.
    pub base: Option<String>,
    pub pages: Vec<PageRow>,
    /// The account's notebooks whose editors may publish; from the others, only who leads them.
    #[serde(default)]
    pub editors: Vec<Uuid>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageRow {
    pub id: Uuid,
    pub notebook: Uuid,
    pub slug: String,
    pub open: bool,
    pub find: bool,
    pub at_ms: i64,
    pub bytes: u64,
    /// Empty in one of somebody else's.
    #[serde(with = "serde_bytes")]
    pub about: Vec<u8>,
    /// The administrator took it out: nobody sees it, and it cannot be changed.
    pub withdrawn: bool,
    /// The address of who published it, if it was not this account.
    pub by: Option<String>,
}

// ------------------------------------------------------------------ pages' versions

/// The most versions of one [`Versions`] or [`DropVersions`].
pub const MAX_VERSIONS: usize = 1000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutVersion {
    /// [`crate::versions::seal_about`].
    #[serde(with = "serde_bytes")]
    pub about: Vec<u8>,
    /// [`crate::Kind::Version`].
    #[serde(with = "serde_bytes")]
    pub sealed: Vec<u8>,
}

/// What changed in the versions of a notebook after the one asked, oldest change first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    /// How long its owner's plan keeps them (0: not at all; there is nothing to send).
    pub days: u32,
    pub rows: Vec<VersionRow>,
    pub more: bool,
    /// The last change there is. Lower than one a device saw: the server was restored from a backup, and the
    /// device starts over.
    pub last: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionRow {
    /// Goes up with each change of the notebook's versions.
    pub n: u64,
    pub id: Uuid,
    pub at_ms: i64,
    pub epoch: u32,
    /// `None`: it is no longer kept.
    pub about: Option<serde_bytes::ByteBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DropVersions {
    pub ids: Vec<Uuid>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceRow {
    pub id: Uuid,
    pub label: String,
    pub added_ms: i64,
    pub last_seen_ms: Option<i64>,
    pub revoked: bool,
    /// It was on somebody else's computer and has gone: there is nothing to remove.
    #[serde(default)]
    pub left: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Devices {
    pub devices: Vec<DeviceRow>,
}

/// The device can do nothing more here. Answered again for one revoked before.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceRevoked {
    /// The highest counter stored from it, for [`crate::account::RemovedDevice`].
    pub last_counter: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotebookRow {
    pub id: Uuid,
    pub role: crate::wire::Role,
    pub own_password: bool,
    pub bytes: u64,
    /// The last batch stored (its creation, if none).
    pub changed_ms: i64,
    pub head: u64,
    /// This account's name for it (`names.rs`).
    #[serde(with = "serde_bytes")]
    pub name: Option<Vec<u8>>,
    /// The team that owns it.
    #[serde(default)]
    pub team: Option<Uuid>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notebooks {
    pub notebooks: Vec<NotebookRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutName {
    #[serde(with = "serde_bytes")]
    pub sealed: Vec<u8>,
}

/// `PUT /notebooks/{id}/used`: the attachments a device that may write and is up to date still uses. What nobody uses
/// for a month is deleted from the server. The ids are all it learns, and it has them already.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsedBlobs {
    /// The last batch the device has: the server takes no list from one that is behind.
    pub cursor: u64,
    pub ids: Vec<String>,
    /// Of `ids`, the recordings of meetings, so that the account's owner sees what they take. From minor 10 on.
    #[serde(default)]
    pub audio: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsedReply {
    /// The device was behind: nothing was taken from its list.
    pub stale: bool,
    /// Of `ids`, those the server does not have.
    pub missing: Vec<String>,
}

/// What joining a notebook downloads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinSize {
    pub snapshot_bytes: u64,
    /// The batches the snapshot does not cover.
    pub batch_bytes: u64,
}

/// Prove the member key of an own-password notebook (to replace the password it is kept under): a random
/// value sealed to its public half, which the roster lists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberChallenge {
    pub challenge: Uuid,
    #[serde(with = "serde_bytes")]
    pub sealed: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberProof {
    pub challenge: Uuid,
    #[serde(with = "serde_bytes")]
    pub value: Vec<u8>,
}

// ------------------------------------------------------------------ passkeys

/// A WebAuthn ceremony the server started. `options` is the JSON of
/// `PublicKeyCredentialCreationOptionsJSON` / `RequestOptionsJSON` inside `{"publicKey": …}`: WebAuthn defines
/// its messages in JSON, so they travel as such inside the CBOR body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasskeyOptions {
    pub challenge: Uuid,
    pub options: String,
    /// The origin the client data must name (native clients write it themselves).
    pub origin: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasskeyLoginFinish {
    pub challenge: Uuid,
    /// `AuthenticationResponseJSON`, **without** the PRF results.
    pub credential: String,
    pub device: Uuid,
    pub label: String,
    #[serde(with = "serde_bytes")]
    pub device_key: [u8; 32],
}

/// A session opened with a passkey: the sign-in is discoverable, so the client learns here whose it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasskeySession {
    pub session: SessionInfo,
    pub email: String,
    pub credential: CredId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasskeyRegisterFinish {
    pub challenge: Uuid,
    /// `RegistrationResponseJSON`, **without** the PRF results.
    pub credential: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasskeyAdded {
    pub credential: CredId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasskeyInfo {
    pub credential: CredId,
    pub label: String,
    pub created_ms: i64,
    pub last_used_ms: Option<i64>,
    /// It has a PRF slot: it opens the account key, not only the session.
    pub opens_keys: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasskeyList {
    pub passkeys: Vec<PasskeyInfo>,
}

/// What the browser page is for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DesktopPurpose {
    Login,
    /// Needs a session with a recent reauthentication; `label` names the passkey.
    Register { label: String },
}

/// The app prepares the page before opening the browser, so the address carries only the flow id
/// (as pushed authorization requests do, RFC 9126).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopStart {
    pub purpose: DesktopPurpose,
    /// PKCE `S256`: SHA-256 of the base64url verifier (RFC 7636).
    #[serde(with = "serde_bytes")]
    pub code_challenge: [u8; 32],
    /// Comes back in the redirect; the app checks it.
    pub state: String,
    /// The app listens on `127.0.0.1:<port>` (RFC 8252 7.3).
    pub port: u16,
    /// One-use X25519 key the page seals the PRF output to (`prf.rs`).
    #[serde(with = "serde_bytes")]
    pub recipient: [u8; 32],
    /// `es` or `en`.
    pub lang: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopStarted {
    pub flow: Uuid,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopExchange {
    pub flow: Uuid,
    pub code: String,
    /// PKCE verifier.
    pub verifier: String,
    pub device: Uuid,
    pub label: String,
    #[serde(with = "serde_bytes")]
    pub device_key: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopResult {
    /// `None` when the page registered a passkey (the app has its session already).
    pub session: Option<PasskeySession>,
    pub credential: CredId,
    /// The PRF output sealed by the page to `recipient`; `None`: the passkey gave none.
    #[serde(with = "serde_bytes")]
    pub sealed_prf: Option<Vec<u8>>,
}

// ------------------------------------------------------------------ a new device, helped by a signed-in one

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkStarted {
    pub link: Uuid,
    pub expires_in_ms: u64,
}

/// A new device asking for help (`GET /link`, and [`crate::wire::ServerMsg::LinkRequested`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkRequest {
    pub link: Uuid,
    pub device: Uuid,
    #[serde(with = "serde_bytes")]
    pub device_key: [u8; 32],
    pub label: String,
    pub expires_in_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkList {
    pub requests: Vec<LinkRequest>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkEnd {
    Done,
    Cancelled,
    /// Too many wrong codes.
    Exhausted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinkPhase {
    /// No device shows a code yet.
    Waiting,
    /// A device shows the code of run `run`.
    Offered { run: u32 },
    /// The new device answered run `run` (only the host sees the content).
    Answered {
        run: u32,
        #[serde(with = "serde_bytes")]
        message: Vec<u8>,
        #[serde(with = "serde_bytes")]
        confirm: Vec<u8>,
    },
    /// The host accepted (only the new device sees the content, once).
    Granted {
        run: u32,
        #[serde(with = "serde_bytes")]
        confirm: Vec<u8>,
        #[serde(with = "serde_bytes")]
        wrapped: Vec<u8>,
    },
    Ended(LinkEnd),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkView {
    /// Grows with each change.
    pub seen: u64,
    pub phase: LinkPhase,
    pub expires_in_ms: u64,
}

/// The host's run: the first one, or the next after a wrong code (`run` one more).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkOffer {
    pub run: u32,
    pub locator: String,
    #[serde(with = "serde_bytes")]
    pub message: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkClaim {
    pub locator: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkClaimed {
    pub run: u32,
    #[serde(with = "serde_bytes")]
    pub message: Vec<u8>,
    pub host: Uuid,
    #[serde(with = "serde_bytes")]
    pub host_key: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkAnswer {
    pub run: u32,
    #[serde(with = "serde_bytes")]
    pub message: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub confirm: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkGrant {
    pub run: u32,
    #[serde(with = "serde_bytes")]
    pub confirm: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub wrapped: Vec<u8>,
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
        let b = RosterBundle { roster: vec![1], handovers: vec![serde_bytes::ByteBuf::from(vec![2])], devices: vec![], head: 3, lines: vec![] };
        assert_eq!(decode::<RosterBundle>(&encode(&b)).unwrap(), b);
        let c = CredId::from_bytes(&[7; 20]).unwrap();
        for sealed_prf in [None, Some(vec![3; 80])] {
            let r = DesktopResult { session: None, credential: c.clone(), sealed_prf };
            assert_eq!(decode::<DesktopResult>(&encode(&r)).unwrap(), r);
        }
        for phase in [LinkPhase::Waiting, LinkPhase::Answered { run: 2, message: vec![1; 33], confirm: vec![2; 32] }, LinkPhase::Ended(LinkEnd::Exhausted)] {
            let v = LinkView { seen: 4, phase, expires_in_ms: 5 };
            assert_eq!(decode::<LinkView>(&encode(&v)).unwrap(), v);
        }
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
            let _ = decode::<DesktopStart>(&b);
            let _ = decode::<DesktopResult>(&b);
            let _ = decode::<PasskeyLoginFinish>(&b);
            let _ = decode::<PasskeyList>(&b);
            let _ = decode::<LinkView>(&b);
            let _ = decode::<LinkOffer>(&b);
            let _ = decode::<Teams>(&b);
            let _ = decode::<TeamInviteGot>(&b);
            let _ = decode::<TeamBookKeys>(&b);
            let _ = decode::<PutAsk>(&b);
            let _ = crate::team::TeamDoc::peek(&b[1..]);
            let _ = crate::team::TeamInvite::peek(&b);
        }
    }
}
