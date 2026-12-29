//! The sync loop: one connection per device, several notebooks on it.
//!
//! For each notebook ([`NotebookSync`]):
//! - **Up.** Every tick, if the outbox has changes and the oldest is at least `batch_delay` old
//!   (100 ms: the app already gathers the typing), the attachments they point at are uploaded, then the
//!   changes are sealed with a fresh device counter and pushed. One batch is in flight at a time;
//!   the outbox is marked sent only after the server's `ack` (a batch not acknowledged is pushed
//!   again, sealed the same, after a reconnection: the server recognises the counter). A change too
//!   big for one batch goes in parts (`folio_store`, `crdt/sync.rs`).
//! - **Attachments.** What was uploaded is written in the store (kv `local.sync.blob.<hash>`); all of them are
//!   looked over once after every attach, not only when there are changes to send, so one left behind
//!   (refused, then Folio closed; or a notebook published with images) goes up.
//! - **Down.** Each batch is checked against the **signed** roster and device lists (the device is
//!   in the signed list of an account that could write in the batch's key epoch, the batch's seq is
//!   inside that epoch's window, the signature, the counter above the last one of that device, the
//!   envelope's sender is the device's account), opened with that epoch's key and given to
//!   `Store::crdt_import_with`, which checks the authors against the writers of that epoch, the
//!   clock and the conflicts. The cursor (the last contiguous seq handled) is kept in the store's
//!   kv `local.sync.cursor`. A batch that could not be looked at (the roster cannot be read, the store
//!   fails) is never counted as handled: the notebook stops listening (`Nb::hold_off`) and asks again
//!   from its cursor later. A batch with a hole before it is not imported either (Loro would keep it
//!   waiting only in memory).
//! - **Keys.** The roster is verified with the owner pinned on first sight (kv `local.sync.owner`)
//!   and each member's device list with that member's identity key (versions pinned in
//!   `local.sync.devices.<account>`, so the server cannot roll them back). Each epoch's notebook key
//!   comes from this account's envelope, opened with [`NotebookAccess`] and checked against the
//!   roster's commitment; keys stay in memory.
//! - **Snapshots.** On `need_snapshot`, a writer uploads the whole notebook sealed with the snapshot
//!   key, covering up to its cursor. On `cursor_too_old` the device takes that snapshot and goes on
//!   from there.
//! - Reconnects with exponential backoff and jitter, then resumes from the cursors. Only the line or the
//!   session failing drops the connection, which every notebook shares; anything else is that
//!   notebook's problem alone.
//! - **Letting go.** Commands are handled one at a time, between two steps of the work. Detaching,
//!   stopping and going offline do not wait for the network: while one of them is waiting, every
//!   network call (`Gate`) ends at once with `Interrupted`, the step under way unwinds without
//!   having changed anything (a message half handled is handled again, whole) and the command
//!   runs. What the store is doing is always finished: it is never dropped half way.
//! - **Tickets.** Every attach has a [`Ticket`], later ones higher: one that arrives late never replaces nor
//!   detaches a newer one.
//! - **Events.** [`Engine::events`]: which pages of which notebook other devices' changes touched
//!   ([`SyncEvent`]), so a UI can read them again; and the account's own notices (a new device asks for
//!   help, passkeys changed). For these the engine stays connected without any notebook too.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use folio_cloud_proto::seal::{self, Counters};
use std::collections::{HashMap, HashSet};

use folio_cloud_proto::account::DeviceList;
use folio_cloud_proto::api::{CreateNotebook, DropVersions, EnvelopeOut, LinkRequest, MAX_PURGE, MemberKeys, PURGE_CTX, Purge, PutRoster, PutVersion, RosterBundle, SignedPurge, UsedBlobs, UsedReply, Versions};
use folio_cloud_proto::crypto::{KeyError, X25519Pair};
use folio_cloud_proto::keys;
use folio_cloud_proto::renew::Lines;
use folio_cloud_proto::roster::{self, NotebookKey, OwnerPin, Recipient, Roster};
use folio_cloud_proto::wire::{self, BatchPage, ClientMsg, Limits, Reject, Role, ServerMsg, Sub, WHOLE_NOTEBOOK};
use folio_cloud_proto::{Kind, NotebookKeys, Uuid};
use folio_store::{ImportAuth, RosterEntry, Store};
use sha2::Digest as _;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use web_time::Instant;

use crate::account::AccountError;
use crate::device::Device;
use crate::ring::{Keys, Ring};
use crate::rt;
use crate::transport::{Channels, Rejected, Transport, Unreachable, http_status};

pub(crate) const KV_NOTEBOOK: &str = "local.sync.notebook";
const KV_CURSOR: &str = "local.sync.cursor";
const KV_COUNTERS: &str = "local.sync.counters";
pub(crate) const KV_BLOB_UP: &str = "local.sync.blob.";
/// Before the hash of a big attachment that did not finish going up: the epoch, the size of its parts and how many went.
const KV_BLOB_PARTS: &str = "local.sync.parts.";
/// Before a calendar shown to the others, among those that failed.
const JOINT: &str = "joint:";
/// Before the hash of a picture of this account's conversations with Quill, where attachments are listed: it goes to the
/// server sealed for this account too, and with another id.
const OWN: &str = "own/";
/// When this device last said which attachments the notebook uses (ms).
const KV_USED_AT: &str = "local.sync.used_at";
/// The owner this device pinned for each notebook the engine has seen, for what is asked without the notebook's file at
/// hand ([`crate::Account::settle_sharing`]): a server cannot answer it with a roster from before.
pub(crate) type Owners = Arc<Mutex<HashMap<Uuid, OwnerPin>>>;

pub(crate) const KV_OWNER: &str = "local.sync.owner";
const KV_DEVICES: &str = "local.sync.devices.";
/// The roster bundle and this account's envelopes as the server last gave them, for when it cannot be asked
/// ([`crate::mailbox`]). They are verified again every time.
pub(crate) const KV_BUNDLE: &str = "local.sync.bundle";
pub(crate) const KV_ENVELOPES: &str = "local.sync.envelopes";
/// `1`: the notebook has its own password; `0`: it does not (so a notebook opens with no connection).
pub(crate) const KV_OWN_PASSWORD: &str = "local.sync.own_password";

/// Everything the notebook has on the server goes up again under the current key, and what was there is deleted
/// ([`crate::Account::set_own_password`]): [`Reseal`].
pub(crate) const KV_RESEAL: &str = "local.sync.reseal";

/// Largest content opened from a batch, a snapshot or an attachment.
const MAX_BATCH_PLAIN: usize = 256 * 1024 * 1024;
const MAX_SNAPSHOT_PLAIN: usize = 2 * 1024 * 1024 * 1024 - 1;
/// Bytes of documents that go in at a time in a notebook being made.
// (in the browser it shares the thread with the screen, and a phone is slow)
const JOIN_PART: usize = if cfg!(target_arch = "wasm32") { 32 * 1024 } else { 128 * 1024 };
/// Bytes of what a reader says that go at a time (`crates/cloud-server`, `MAX_TALK`).
const TALK_PART: usize = 64 * 1024;
const MAX_BLOB_PLAIN: usize = 512 * 1024 * 1024;

/// How long attachments go up before changes and the other notebooks have their turn.
const BLOB_TURN: Duration = Duration::from_millis(500);
/// How many times in a row a notebook asks for a batch the server jumps over before it says so.
const HOLE_TRIES: u32 = 3;

/// How long [`Engine::post`] waits for the server's answer.
const POST_WAIT: Duration = Duration::from_secs(120);
/// How often a notebook nobody is writing in ([`Engine::set_open`]) is looked at for changes to send.
const CLOSED_EVERY: Duration = Duration::from_secs(2);

/// What opens this account's envelopes of a notebook: the account identity's X25519 key (notebook
/// without its own password) or the member key of that notebook (own password).
#[derive(Clone)]
pub struct NotebookAccess {
    pub account: Uuid,
    pub recipient: Arc<X25519Pair>,
    pub kind: Recipient,
    /// This account's identity signing key: if the roster says this account owns the notebook, the
    /// owner's key must be this one (no first-sight trust needed).
    pub identity_ed25519: [u8; 32],
}

impl NotebookAccess {
    /// Open one of this account's envelopes. Those from before its keys changed are sealed to the identity it had.
    pub(crate) fn open(&self, own: Option<&Keys>, notebook: Uuid, e: &EnvelopeOut, check: &[u8; 32]) -> Result<NotebookKey, KeyError> {
        let open = |p: &X25519Pair| roster::open_envelope(&e.sealed, p, notebook, e.epoch, self.account, self.kind, check);
        let first = match open(&self.recipient) {
            Ok(k) => return Ok(k),
            Err(e) => e,
        };
        let own = own.filter(|_| self.kind == Recipient::Identity);
        own.into_iter().flat_map(Keys::pairs).find_map(|p| open(p).ok()).ok_or(first)
    }
}

impl std::fmt::Debug for NotebookAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotebookAccess").field("account", &self.account).field("kind", &self.kind).finish_non_exhaustive()
    }
}

/// A notebook to keep in sync: its id on the server, how to get its keys, and its store.
pub struct NotebookSync {
    pub notebook: Uuid,
    pub access: NotebookAccess,
    pub store: Arc<Mutex<Store>>,
}

/// The roster and device lists, verified.
pub(crate) struct Verified {
    pub roster: Roster,
    /// Account → its verified devices, the removed ones too.
    devices: HashMap<Uuid, HashMap<Uuid, KnownDevice>>,
    /// The notebook's last seq, as the server said with this roster.
    pub(crate) head: u64,
}

#[derive(Clone, Copy)]
struct KnownDevice {
    ed25519: [u8; 32],
    /// Removed from its account: batches with a higher counter are not its own.
    last_counter: Option<u64>,
}

impl Verified {
    fn device(&self, device: &Uuid) -> Option<(Uuid, KnownDevice)> {
        self.devices.iter().find_map(|(acc, ds)| ds.get(device).map(|k| (*acc, *k)))
    }
}

/// What the server sent does not verify: asking again would not help.
#[derive(Debug)]
struct Untrusted(String);

impl std::fmt::Display for Untrusted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Untrusted {}

fn untrusted(why: impl std::fmt::Display) -> anyhow::Error {
    Untrusted(why.to_string()).into()
}

/// The server does not accept this device's session.
#[derive(Debug)]
pub(crate) struct SessionOver;

impl std::fmt::Display for SessionOver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the server no longer accepts this device's session")
    }
}

impl std::error::Error for SessionOver {}

fn session_over(e: &anyhow::Error) -> bool {
    e.is::<SessionOver>() || http_status(e) == Some(401)
}

/// Someone waits for the engine to let go (see the module comment): the call was given up, not refused.
#[derive(Debug)]
struct Interrupted;

impl std::fmt::Display for Interrupted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("interrupted")
    }
}

impl std::error::Error for Interrupted {}

/// The WebSocket is over.
#[derive(Debug)]
struct Closed;

impl std::fmt::Display for Closed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("connection closed")
    }
}

impl std::error::Error for Closed {}

/// The server answered, and said no to the whole connection.
#[derive(Debug)]
struct Refused(String, SyncProblem);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// Context of what failed while reading the roster.
#[derive(Debug)]
struct RosterTrouble;

impl std::fmt::Display for RosterTrouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the roster could not be read")
    }
}

/// The line, the session or the engine itself: nothing to do with the notebook at hand.
fn of_connection(e: &anyhow::Error) -> bool {
    session_over(e) || e.is::<Unreachable>() || e.is::<Closed>() || e.is::<Interrupted>()
}

/// Why a notebook, or the whole engine, is not syncing: what the interface shows and offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncProblem {
    /// The notebook owner's space is full. Nothing local is lost; it is tried again every so often.
    NoSpace { used: u64, quota: u64 },
    /// One change or attachment is over the server's size limit.
    TooLarge { max: u64 },
    /// The notebook was deleted from the server. This copy stays; it is not tried again.
    Deleted,
    /// This account is no longer a member of the notebook.
    Removed,
    /// [`AccountError::OpensAnotherWay`]: attach it again.
    OpensAnotherWay,
    /// The server no longer accepts this device: sign in again. Not tried again.
    SessionEnded,
    /// The server's administrator suspended the account. It is tried again every so often.
    Suspended,
    /// The server speaks a newer protocol: this Folio has to be updated. It is tried again every so often.
    AppTooOld,
    /// The server speaks an older one. It is tried again every so often.
    ServerTooOld,
    Other,
}

impl SyncProblem {
    fn of_code(c: &wire::ErrorCode) -> SyncProblem {
        match c {
            wire::ErrorCode::Suspended => SyncProblem::Suspended,
            wire::ErrorCode::UnsupportedVersion { supported_major } => SyncProblem::of_account(&AccountError::version(*supported_major)),
            _ => SyncProblem::Other,
        }
    }

    fn of_account(e: &AccountError) -> SyncProblem {
        match e {
            AccountError::AppTooOld => SyncProblem::AppTooOld,
            AccountError::ServerTooOld => SyncProblem::ServerTooOld,
            AccountError::OpensAnotherWay => SyncProblem::OpensAnotherWay,
            _ => SyncProblem::Other,
        }
    }

    fn of_reject(r: &Reject) -> SyncProblem {
        match r {
            Reject::QuotaExceeded { quota, used } => SyncProblem::NoSpace { used: *used, quota: *quota },
            Reject::TooLarge { max } => SyncProblem::TooLarge { max: *max },
            Reject::UnknownNotebook => SyncProblem::Deleted,
            Reject::NotMember => SyncProblem::Removed,
            Reject::Suspended => SyncProblem::Suspended,
            _ => SyncProblem::Other,
        }
    }

    fn of(e: &anyhow::Error) -> SyncProblem {
        if let Some(a) = e.downcast_ref::<AccountError>() {
            return SyncProblem::of_account(a);
        }
        e.downcast_ref::<Rejected>().map_or(SyncProblem::Other, |r| SyncProblem::of_reject(&r.0))
    }
}

/// Where a notebook's problem came from, so the same step going well clears it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Roster,
    Push,
    Catchup,
}

#[derive(Clone, Debug)]
struct Trouble {
    step: Step,
    problem: SyncProblem,
    text: String,
}

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub account: Uuid,
    pub session: String,
    /// Changes wait this long for more before they go out as one batch.
    pub batch_delay: Duration,
    pub tick: Duration,
    /// Changes per batch (before sealing).
    pub max_change_bytes: usize,
    pub backoff_min: Duration,
    pub backoff_max: Duration,
    /// How often the engine builds unbuilt documents and retries missing attachments.
    pub maintenance_every: Duration,
    /// How long after a refusal (no space, say) the same thing is sent again.
    pub retry_refused: Duration,
    /// How often the server is told which attachments a notebook uses.
    pub used_every: Duration,
    /// A bigger attachment goes in parts of this size.
    pub part_bytes: u64,
    /// How often the pages of Quill's index are looked over, and how long one is left unchanged before its vectors go.
    pub index_every: Duration,
    pub index_quiet: Duration,
    /// How often the list of the pages' versions is asked for while other devices write.
    pub versions_every: Duration,
    /// What this device is called on the versions it takes.
    pub device_name: String,
    /// The account's keys: what a notebook keeps only for this account (Quill's conversations and memory) is sealed with
    /// others made from them. Without them those are passed on unread.
    pub own: Option<Arc<Ring>>,
    /// Keeps this device in the account's signed list.
    pub(crate) keeper: Option<Arc<crate::account::Keeper>>,
    pub(crate) owners: Owners,
}

impl EngineConfig {
    pub fn new(account: Uuid, session: &str) -> EngineConfig {
        EngineConfig {
            account,
            session: session.to_string(),
            batch_delay: Duration::from_millis(100),
            tick: Duration::from_millis(100),
            max_change_bytes: 1024 * 1024,
            backoff_min: Duration::from_millis(250),
            backoff_max: Duration::from_secs(15),
            maintenance_every: Duration::from_secs(2),
            retry_refused: Duration::from_secs(30),
            used_every: Duration::from_secs(24 * 3600),
            part_bytes: 32 << 20,
            index_every: Duration::from_secs(30),
            index_quiet: Duration::from_secs(600),
            versions_every: Duration::from_secs(120),
            device_name: String::new(),
            own: None,
            keeper: None,
            owners: Default::default(),
        }
    }
}

/// What a future status bar shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncState {
    /// Connecting, or catching up after connecting.
    Connecting,
    UpToDate,
    Uploading { changes: usize },
    Offline { since_ms: i64 },
    Error { reason: String, problem: SyncProblem },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotebookStatus {
    pub cursor: u64,
    pub pending_changes: usize,
    pub caught_up: bool,
    pub conflicts: usize,
    pub error: Option<String>,
    /// What `error` is about.
    pub problem: Option<SyncProblem>,
    /// What this account may do in it, by the last roster checked; `None`: not known yet, or it is out.
    pub role: Option<Role>,
    /// How many people are in it.
    pub members: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncStatus {
    pub state: SyncState,
    pub conflicts: usize,
    pub notebooks: BTreeMap<Uuid, NotebookStatus>,
}

/// What changed because of other devices, in a store or in the account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncEvent {
    /// Remote changes (a batch, or the snapshot taken to catch up) were written into the notebook's
    /// store. `pages`: pages whose rows changed (all pages after a snapshot); `tree`: the page tree
    /// changed (a page added, deleted, moved, renamed…; always after a snapshot).
    Applied {
        notebook: Uuid,
        pages: BTreeSet<String>,
        tree: bool,
        /// The own calendars or their events, or this account's calendar accounts or subscriptions, changed.
        calendar: bool,
        /// This account's settings of the notebook changed.
        settings: bool,
        /// This account's conversations with Quill that changed, came or went.
        chats: BTreeSet<String>,
        /// Quill's memory of this account changed.
        memory: bool,
        /// This account's known voices, or the speakers of its meetings, changed.
        voices: bool,
        /// Somebody said something: a comment or the chat.
        talk: bool,
        /// Calendar accounts deleted on another device: their id, and where this one kept their password or token.
        accounts_gone: BTreeSet<(String, String)>,
    },
    /// Attachments the notebook was missing are now in its store. They often come after the blocks that show them.
    Attachments { notebook: Uuid },
    /// The list of the pages' versions in the cloud changed.
    Versions { notebook: Uuid },
    /// A new device of the account asks for the keys: offer to show it a code
    /// ([`crate::Account::show_link_code`]). It may come again after a reconnection.
    LinkRequested(LinkRequest),
    /// That request is over, however it ended.
    LinkEnded { link: Uuid },
    /// A passkey was added to the account or removed: read the list again.
    PasskeysChanged,
    /// An invitation this account made or received changed: read them again and, for the notebooks it owns,
    /// [`crate::Account::settle_sharing`]. Also after connecting.
    InvitesChanged,
    /// The settings the account's devices share may have changed: [`crate::settings`]. Also after connecting.
    SettingsChanged { rev: Option<u64> },
    /// Where another device is in a notebook (another person's, or this account's own); `None`: no longer there.
    Presence { notebook: Uuid, account: Uuid, device: Uuid, here: Option<folio_cloud_proto::presence::Here> },
    /// The server no longer accepts this device's session (removed, or expired): sign in again. Once; the
    /// engine then stops trying (its status says [`SyncProblem::SessionEnded`]).
    SessionEnded,
}

/// How many events wait for a slow receiver before it is told it lagged (`RecvError::Lagged`: it
/// should then read everything again).
const EVENTS_BUFFER: usize = 256;

/// Names one attachment of a notebook to an engine. Later tickets are higher.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ticket(u64);

enum Cmd {
    Attach(NotebookSync, Ticket, oneshot::Sender<Result<()>>),
    /// The attachment with that ticket (`only`), or whatever is there. Attaches up to that ticket still to
    /// come are refused.
    Detach { notebook: Uuid, ticket: Ticket, only: bool, done: oneshot::Sender<()> },
    Nudge,
    SetOnline(bool),
    SetOpen(Option<Uuid>),
    Here(Uuid, Option<folio_cloud_proto::presence::Here>),
    Refresh,
    Version { notebook: Uuid, version: Uuid, reply: oneshot::Sender<Result<Option<i64>>> },
    /// A batch sealed before, of a notebook that is not attached.
    Post { notebook: Uuid, counter: u64, batch: Vec<u8>, reply: oneshot::Sender<Result<u64>> },
    Stop,
}

impl Cmd {
    /// Must not wait for the network (counted in [`Engine::urgent`] until it was handled).
    fn urgent(&self) -> bool {
        matches!(self, Cmd::Detach { .. } | Cmd::Stop | Cmd::SetOnline(false))
    }
}

/// The running engine. Dropping it stops it.
pub struct Engine {
    cmd: mpsc::UnboundedSender<Cmd>,
    /// Urgent commands not handled yet.
    urgent: Arc<watch::Sender<u32>>,
    tickets: AtomicU64,
    status: watch::Receiver<SyncStatus>,
    events: broadcast::Sender<SyncEvent>,
    /// Listening since before it began, until [`Engine::first_events`] takes it.
    first: Mutex<Option<broadcast::Receiver<SyncEvent>>>,
    /// For the work on a notebook that needs no connection ([`crate::mailbox`]).
    pub(crate) device: Arc<Device>,
    pub(crate) cfg: Arc<EngineConfig>,
}

impl Engine {
    pub fn start<T: Transport>(transport: T, device: Arc<Device>, cfg: EngineConfig) -> Engine {
        let (cmd, rx) = mpsc::unbounded_channel();
        let (status_tx, status) = watch::channel(SyncStatus { state: SyncState::Connecting, conflicts: 0, notebooks: BTreeMap::new() });
        let (events, first) = broadcast::channel(EVENTS_BUFFER);
        let (urgent, waiting) = watch::channel(0);
        let urgent = Arc::new(urgent);
        let (device2, cfg2) = (device.clone(), Arc::new(cfg.clone()));
        let core = Core {
            t: Arc::new(Gate { t: transport, waiting }),
            urgent: urgent.clone(),
            device,
            cfg,
            nbs: Vec::new(),
            released: HashMap::new(),
            limits: None,
            online: true,
            open: None,
            connected: false,
            welcomed: false,
            offline_since: None,
            error: None,
            problem: SyncProblem::Other,
            refused: false,
            status_tx,
            events: events.clone(),
            stopping: false,
            server_minor: 0,
            ended: false,
            listed: false,
            posts: HashMap::new(),
        };
        rt::spawn(core.run(rx));
        Engine { cmd, urgent, tickets: AtomicU64::new(0), status, events, first: Mutex::new(Some(first)), device: device2, cfg: cfg2 }
    }

    fn send(&self, c: Cmd) -> Result<()> {
        // Counted first: the network lets go, then the engine waits for the command.
        if c.urgent() {
            self.urgent.send_modify(|n| *n += 1);
        }
        self.cmd.send(c).map_err(|_| anyhow!("the sync engine stopped"))
    }

    /// The ticket of an attach that begins now. Take it before opening the notebook's file.
    pub fn ticket(&self) -> Ticket {
        Ticket(self.tickets.fetch_add(1, Ordering::SeqCst) + 1)
    }

    /// Start syncing a notebook (published or joined before, see `bootstrap`). One attached before is
    /// replaced: the engine lets go of its store.
    pub async fn attach(&self, nb: NotebookSync) -> Result<()> {
        self.attach_as(self.ticket(), nb).await
    }

    /// [`Engine::attach`] with a ticket taken before. Refused if a newer one was attached or let go meanwhile.
    pub async fn attach_as(&self, ticket: Ticket, nb: NotebookSync) -> Result<()> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::Attach(nb, ticket, tx))?;
        rx.await.map_err(|_| anyhow!("the sync engine stopped"))?
    }

    /// Stop syncing a notebook and let go of its store. When this returns the engine holds no connection
    /// to its file. It does not wait for the network. Not attached: nothing to do.
    pub async fn detach(&self, notebook: Uuid) -> Result<()> {
        self.let_go(notebook, Ticket(self.tickets.load(Ordering::SeqCst)), false).await
    }

    /// [`Engine::detach`] only for the attachment with this ticket, or for it when it comes, if it did not
    /// yet. A newer one stays.
    pub async fn detach_as(&self, notebook: Uuid, ticket: Ticket) -> Result<()> {
        self.let_go(notebook, ticket, true).await
    }

    async fn let_go(&self, notebook: Uuid, ticket: Ticket, only: bool) -> Result<()> {
        let (done, rx) = oneshot::channel();
        self.send(Cmd::Detach { notebook, ticket, only, done })?;
        rx.await.map_err(|_| anyhow!("the sync engine stopped"))
    }

    pub fn status(&self) -> watch::Receiver<SyncStatus> {
        self.status.clone()
    }

    /// Events since the engine began, for whoever started it: it may be connected, and have said so, before anyone
    /// listens. Only once; then, [`Engine::events`].
    pub fn first_events(&self) -> broadcast::Receiver<SyncEvent> {
        let first = self.first.lock().unwrap_or_else(|e| e.into_inner()).take();
        first.unwrap_or_else(|| self.events())
    }

    /// Events from now on. The receiver ends (`RecvError::Closed`) when the engine stops; it does
    /// not need a tokio runtime to wait on.
    pub fn events(&self) -> broadcast::Receiver<SyncEvent> {
        self.events.subscribe()
    }

    /// Local changes were just written: look at the outbox now instead of at the next tick.
    pub fn nudge(&self) {
        let _ = self.send(Cmd::Nudge);
    }

    /// Tell whoever has the notebook open now where this device is in it; `None`: stop telling. It is not told to
    /// anybody until this is called.
    pub fn set_here(&self, notebook: Uuid, here: Option<folio_cloud_proto::presence::Here>) {
        let _ = self.send(Cmd::Here(notebook, here));
    }

    /// Which notebook someone has open, if any. The others keep getting changes at once, but what there is to send of
    /// them is looked at less often. Until this is called all are taken as open.
    pub fn set_open(&self, notebook: Option<Uuid>) {
        let _ = self.send(Cmd::SetOpen(notebook));
    }

    /// Someone is about to look at the pages' versions or at what takes the space: ask for the list of versions, and
    /// say which attachments are in use, now instead of when it is due.
    pub fn refresh(&self) {
        let _ = self.send(Cmd::Refresh);
    }

    /// Fetch a version that is only in the cloud ([`folio_store::Store::cloud_version_of`]) into the page's history.
    /// Its id there; `None`: the cloud no longer has it. [`Unreachable`]: there is no connection.
    pub async fn fetch_version(&self, notebook: Uuid, version: Uuid) -> Result<Option<i64>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::Version { notebook, version, reply })?;
        rx.await.map_err(|_| Unreachable("the connection was lost before the server answered".into()))?
    }

    /// Go offline (drop the connection, do not reconnect) or back online.
    pub fn set_online(&self, online: bool) {
        let _ = self.send(Cmd::SetOnline(online));
    }

    /// Send a batch sealed before, of a notebook that is not attached, and wait until the server has it: where it
    /// stored it. [`Rejected`]: it does not want it. Sending the same one twice stores it once.
    pub(crate) async fn post(&self, notebook: Uuid, counter: u64, batch: Vec<u8>) -> Result<u64> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::Post { notebook, counter, batch, reply })?;
        let lost = || Unreachable("the connection was lost before the server answered".into());
        rt::timeout(POST_WAIT, rx).await.map_err(|_| lost())?.map_err(|_| lost())?
    }

    /// Where this engine's [`SyncEvent`]s go.
    pub(crate) fn event_sender(&self) -> &broadcast::Sender<SyncEvent> {
        &self.events
    }

    pub async fn stop(self) {
        self.shutdown().await;
    }

    /// Stop it although others still hold it. When this returns it holds no store. It does not wait for the
    /// network.
    pub async fn shutdown(&self) {
        let _ = self.send(Cmd::Stop);
        // `Core::run` lets go of everything before its end of the channel.
        self.cmd.closed().await;
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.send(Cmd::Stop);
    }
}

/// The engine's transport: its calls end at once with [`Interrupted`] while an urgent command waits.
/// Whatever the call was doing may still reach the server; every one can be repeated. (`connect` is not
/// cut here: [`Core::serve`] listens to the commands meanwhile.)
mod presence;
mod versions;

struct Gate<T> {
    t: T,
    waiting: watch::Receiver<u32>,
}

impl<T: Transport> Gate<T> {
    async fn run<R>(&self, f: impl Future<Output = Result<R>> + Send) -> Result<R> {
        tokio::select! {
            biased;
            _ = self.interrupted() => Err(Interrupted.into()),
            r = f => r,
        }
    }
}

impl<T: Transport> Transport for Gate<T> {
    async fn connect(&self) -> Result<Channels> {
        self.t.connect().await
    }

    async fn create_notebook(&self, req: CreateNotebook) -> Result<()> {
        self.run(self.t.create_notebook(req)).await
    }

    async fn roster(&self, notebook: Uuid) -> Result<RosterBundle> {
        self.run(self.t.roster(notebook)).await
    }

    async fn put_roster(&self, notebook: Uuid, req: PutRoster) -> Result<()> {
        self.run(self.t.put_roster(notebook, req)).await
    }

    async fn member_keys(&self, notebook: Uuid) -> Result<MemberKeys> {
        self.run(self.t.member_keys(notebook)).await
    }

    async fn batches_after(&self, notebook: Uuid, after: u64) -> Result<BatchPage> {
        self.run(self.t.batches_after(notebook, after)).await
    }

    async fn get_snapshot(&self, notebook: Uuid, doc_key: &str) -> Result<Option<Vec<u8>>> {
        self.run(self.t.get_snapshot(notebook, doc_key)).await
    }

    async fn get_snapshot_with(&self, notebook: Uuid, doc_key: &str, got: Arc<dyn Fn(u64) + Send + Sync>) -> Result<Option<Vec<u8>>> {
        self.run(self.t.get_snapshot_with(notebook, doc_key, got)).await
    }

    async fn put_snapshot(&self, notebook: Uuid, doc_key: &str, sealed: Vec<u8>) -> Result<()> {
        self.run(self.t.put_snapshot(notebook, doc_key, sealed)).await
    }

    async fn delete_notebook(&self, notebook: Uuid) -> Result<()> {
        self.run(self.t.delete_notebook(notebook)).await
    }

    async fn get_blob(&self, notebook: Uuid, blob: &str) -> Result<Option<Vec<u8>>> {
        self.run(self.t.get_blob(notebook, blob)).await
    }

    async fn put_blob(&self, notebook: Uuid, blob: &str, sealed: Vec<u8>) -> Result<()> {
        self.run(self.t.put_blob(notebook, blob, sealed)).await
    }

    async fn purge(&self, notebook: Uuid, purge: SignedPurge) -> Result<()> {
        self.run(self.t.purge(notebook, purge)).await
    }

    async fn versions(&self, notebook: Uuid, after: u64) -> Result<Versions> {
        self.run(self.t.versions(notebook, after)).await
    }

    async fn put_version(&self, notebook: Uuid, version: Uuid, req: PutVersion) -> Result<()> {
        self.run(self.t.put_version(notebook, version, req)).await
    }

    async fn get_version(&self, notebook: Uuid, version: Uuid) -> Result<Option<Vec<u8>>> {
        self.run(self.t.get_version(notebook, version)).await
    }

    async fn drop_versions(&self, notebook: Uuid, req: DropVersions) -> Result<()> {
        self.run(self.t.drop_versions(notebook, req)).await
    }

    async fn put_used(&self, notebook: Uuid, used: UsedBlobs) -> Result<UsedReply> {
        self.run(self.t.put_used(notebook, used)).await
    }

    async fn interrupted(&self) {
        let mut w = self.waiting.clone();
        let gone = w.wait_for(|n| *n > 0).await.is_err();
        if gone {
            std::future::pending::<()>().await;
        }
    }
}

/// What notebook-level work needs from the engine.
pub(crate) struct Ctx<'a, T> {
    pub t: &'a T,
    pub device: &'a Arc<Device>,
    pub account: Uuid,
    pub cfg: &'a EngineConfig,
    /// Where [`SyncEvent`]s go (`None`: bootstrap, nobody listens yet).
    pub events: Option<&'a broadcast::Sender<SyncEvent>>,
    /// Told the bytes of a snapshot as they arrive (joining).
    pub got: Option<Arc<dyn Fn(u64) + Send + Sync>>,
    /// The connected server's protocol minor (0: not connected).
    pub server_minor: u16,
}

impl<T> Ctx<'_, T> {
    fn emit(&self, ev: SyncEvent) {
        if let Some(tx) = self.events {
            // No receiver is not an error.
            let _ = tx.send(ev);
        }
    }
}

impl<T: Transport> Ctx<'_, T> {
    /// Work that holds nothing of the notebook, given up like a network call.
    async fn unless_interrupted<R>(&self, f: impl Future<Output = Result<R>> + Send) -> Result<R> {
        tokio::select! {
            biased;
            _ = self.t.interrupted() => Err(Interrupted.into()),
            r = f => r,
        }
    }

    pub(crate) async fn seal(&self, kind: Kind, keys: Arc<NotebookKeys>, counter: u64, aux: Vec<u8>, plain: Vec<u8>) -> Result<Vec<u8>> {
        self.unless_interrupted(seal_blocking(kind, keys, self.device.clone(), counter, aux, plain)).await
    }

    async fn send(&self, tx: &mpsc::Sender<ClientMsg>, m: ClientMsg) -> Result<()> {
        self.unless_interrupted(async { tx.send(m).await.map_err(|_| Closed.into()) }).await
    }
}

/// Run `f` on the store, on a blocking thread. Never dropped before it ends inside the engine.
pub(crate) async fn blocking<R: Send + 'static>(store: &Arc<Mutex<Store>>, f: impl FnOnce(&mut Store) -> Result<R> + Send + 'static) -> Result<R> {
    let s = store.clone();
    rt::spawn_blocking(move || {
        let mut g = s.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut g)
    })
    .await
    .context("store task")?
}

/// Write a value down if it changed.
async fn keep(store: &Arc<Mutex<Store>>, key: &'static str, value: Vec<u8>) -> Result<()> {
    blocking(store, move |s| if s.kv_get(key)?.as_deref() == Some(&value[..]) { Ok(()) } else { s.kv_set(key, &value) }).await
}

async fn seal_blocking(kind: Kind, keys: Arc<NotebookKeys>, device: Arc<Device>, counter: u64, aux: Vec<u8>, plain: Vec<u8>) -> Result<Vec<u8>> {
    rt::spawn_blocking(move || seal::seal(kind, &keys, device.signer(), counter, &aux, &plain).map_err(|e| anyhow!("sealing: {e}")))
        .await
        .context("seal task")?
}

fn store_role(r: Role) -> folio_store::Role {
    match r {
        Role::Owner => folio_store::Role::Owner,
        Role::Editor => folio_store::Role::Editor,
        Role::Reader => folio_store::Role::Reader,
    }
}

/// What this device keeps with the server: the notebook's attachments and, after [`OWN`], this account's own pictures.
fn attachments(s: &Store) -> Result<Vec<String>> {
    let mut v = s.sync_attachments_referenced()?;
    v.extend(s.sync_own_pictures()?.into_iter().map(|p| format!("{OWN}{}", p.0)));
    Ok(v)
}

/// Where the content of an attachment too big for one object is: `size` bytes in parts of `part`, each its own
/// object ([`keys::blob_part`]) with nothing but the bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InParts {
    size: u64,
    part: u64,
}

impl InParts {
    fn count(&self) -> u64 {
        self.size.div_ceil(self.part)
    }

    fn len(&self, n: u64) -> usize {
        self.part.min(self.size - n * self.part) as usize
    }
}

/// An attachment's plaintext: `meta_len (u16 BE) || meta JSON {name, mime} || content`. A big one has no content,
/// and `size` and `part` in its meta.
pub(crate) fn encode_attachment(name: Option<&str>, mime: &str, content: &[u8], parts: Option<InParts>) -> Vec<u8> {
    let mut meta = serde_json::json!({ "name": name, "mime": mime });
    if let Some(p) = parts {
        meta["size"] = p.size.into();
        meta["part"] = p.part.into();
    }
    let meta = serde_json::to_vec(&meta).expect("json");
    let mut out = Vec::with_capacity(2 + meta.len() + content.len());
    out.extend_from_slice(&(meta.len() as u16).to_be_bytes());
    out.extend_from_slice(&meta);
    out.extend_from_slice(content);
    out
}

pub(crate) struct Decoded<'a> {
    name: Option<String>,
    mime: Option<String>,
    content: &'a [u8],
    parts: Option<InParts>,
}

pub(crate) fn decode_attachment(b: &[u8]) -> Result<Decoded<'_>> {
    if b.len() < 2 {
        bail!("attachment too short");
    }
    let n = u16::from_be_bytes([b[0], b[1]]) as usize;
    let meta: serde_json::Value = serde_json::from_slice(b.get(2..2 + n).context("attachment meta truncated")?)?;
    let s = |k: &str| meta.get(k).and_then(|v| v.as_str()).map(str::to_string);
    let u = |k: &str| meta.get(k).and_then(|v| v.as_u64());
    let parts = match (u("size"), u("part")) {
        (Some(size), Some(part)) => {
            if part == 0 || part > MAX_BLOB_PLAIN as u64 || !(1..=keys::MAX_PARTS).contains(&size.div_ceil(part)) {
                bail!("attachment in impossible parts");
            }
            Some(InParts { size, part })
        }
        _ => None,
    };
    Ok(Decoded { name: s("name"), mime: s("mime"), content: &b[2 + n..], parts })
}

fn sha256_of_hex(h: &str) -> Option<[u8; 32]> {
    if h.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(h.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

struct InFlight {
    counter: u64,
    upto_seq: i64,
    /// Only a part of that entry ([`folio_store::OutboxBatch::part`]).
    part: Option<Vec<u8>>,
    /// What a reader says ([`folio_store::Store::talk_out`]).
    talk: bool,
    sealed: Vec<u8>,
    sent: bool,
}

/// The attachments being looked over: what is left to send, and what was refused so far.
#[derive(Default)]
struct Sweep {
    todo: VecDeque<String>,
    /// Of the first of them, a big one: the epoch its parts are going up with, and how many did.
    parts: Option<(u32, u64)>,
    refused: Option<Trouble>,
    /// Changes went out meanwhile: they may point at others.
    again: bool,
}

/// The attachments being fetched: what is left, and the big one under way.
#[derive(Default)]
struct Fetch {
    todo: VecDeque<String>,
    /// Of the first of them.
    big: Option<Big>,
    /// Some were not on the server.
    still: bool,
}

struct Big {
    blob: String,
    name: Option<String>,
    mime: Option<String>,
    parts: InParts,
    next: u64,
}

enum Next {
    More(Big),
    /// Whether it was stored.
    Done(bool),
    /// Not all of it is on the server.
    Later,
}

/// How far the new sealing of everything is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reseal {
    /// To begin, once the epoch is this one.
    Start(u32),
    /// The text went up with this epoch's key; the attachments are on their way.
    Files(u32),
}

impl Reseal {
    fn parse(v: &str) -> Option<Reseal> {
        let (k, e) = v.split_once(' ')?;
        let e = e.parse().ok()?;
        match k {
            "start" => Some(Reseal::Start(e)),
            "files" => Some(Reseal::Files(e)),
            _ => None,
        }
    }
}

/// A checked and opened sealed object.
pub(crate) enum Opened {
    /// One of this device's own batches (it already has the changes).
    Own,
    Plain { device: Uuid, counter: u64, epoch: u32, plain: Vec<u8> },
}

fn member_ids(s: HashSet<Uuid>) -> HashSet<String> {
    s.into_iter().map(|a| a.to_string()).collect()
}

/// One notebook's sync state.
pub(crate) struct Nb {
    pub id: Uuid,
    ticket: Ticket,
    access: NotebookAccess,
    /// Epoch → keys (only the epochs this account has an envelope for).
    keyring: BTreeMap<u32, Arc<NotebookKeys>>,
    pub store: Arc<Mutex<Store>>,
    pub cursor: u64,
    seen: BTreeSet<u64>,
    counters: Counters,
    pub(crate) verified: Option<Verified>,
    in_flight: Option<InFlight>,
    subscribed: bool,
    present: presence::Present,
    caught_up: bool,
    pending: usize,
    conflicts: usize,
    /// A new file: what this same device sent from another one (unlinked, deleted) is not in it.
    pub(crate) joining: bool,
    trouble: Option<Trouble>,
    blocked_until: Option<Instant>,
    /// Attachments the server refused (no space, too large) and when to send them again.
    blob_trouble: Option<Trouble>,
    blob_retry: Option<Instant>,
    blob_wait: Duration,
    sweep: Option<Sweep>,
    /// Every attachment was looked over since the notebook was attached.
    swept: bool,
    /// The last local change there was when the attachments to send were last looked for.
    swept_seq: i64,
    /// What there is to send was looked at since the notebook was attached: before that it is not said to be up
    /// to date.
    looked: bool,
    looked_at: Option<Instant>,
    /// Times in a row the server jumped over the batch after the cursor.
    holes: u32,
    last_maint: Option<Instant>,
    /// When to look again at whether the server is due the list of attachments in use.
    used_check: Option<Instant>,
    /// Someone wants to see what takes the space.
    used_now: bool,
    versions: versions::Sharing,
    want_blobs: bool,
    /// Those that were not on the server: when to ask again, and how long was waited last.
    want_again: Option<Instant>,
    want_wait: Duration,
    fetch: Option<Fetch>,
    fetch_due: bool,
    /// Whether the recordings of meetings were among them the last time.
    recordings: Option<bool>,
    /// Quill's index: when to look it over again, when to send again, and until when its indexer was told to wait.
    index_at: Option<Instant>,
    /// When the calendars are looked at again ([`Nb::calendars`]), and those that failed: until when.
    events_at: Option<Instant>,
    events_failed: BTreeMap<String, Instant>,
    index_send_at: Option<Instant>,
    index_hold: Option<Instant>,
    dirty: bool,
    reseal: Option<Reseal>,
}

impl Nb {
    /// Load the sync state kept in the store. `expect_id`: the store must belong to this notebook.
    pub(crate) async fn load(ns: NotebookSync, fresh: bool) -> Result<Nb> {
        let id = ns.notebook;
        let (kv_nb, cursor, counters, conflicts, reseal) = blocking(&ns.store, |s| {
            let get = |k: &str| -> Result<Option<String>> { Ok(s.kv_get(k)?.and_then(|v| String::from_utf8(v).ok())) };
            Ok((get(KV_NOTEBOOK)?, get(KV_CURSOR)?.and_then(|c| c.parse::<u64>().ok()).unwrap_or(0), get(KV_COUNTERS)?.unwrap_or_default(), s.crdt_conflicts()?.len(), get(KV_RESEAL)?.and_then(|v| Reseal::parse(&v))))
        })
        .await?;
        match kv_nb {
            Some(n) if n == id.to_string() => {}
            Some(_) => bail!("this notebook file is synced with another cloud notebook"),
            None if fresh => {}
            None => bail!("this notebook was never published or joined"),
        }
        Ok(Nb {
            id,
            ticket: Ticket(0),
            access: ns.access,
            keyring: BTreeMap::new(),
            store: ns.store,
            cursor,
            seen: BTreeSet::new(),
            counters: Counters::decode(&counters),
            verified: None,
            in_flight: None,
            subscribed: false,
            caught_up: false,
            pending: 0,
            conflicts,
            trouble: None,
            blocked_until: None,
            blob_trouble: None,
            blob_retry: None,
            blob_wait: Duration::ZERO,
            sweep: None,
            swept: false,
            swept_seq: 0,
            looked: false,
            looked_at: None,
            holes: 0,
            last_maint: None,
            used_check: None,
            used_now: false,
            versions: Default::default(),
            present: Default::default(),
            want_blobs: true,
            want_again: None,
            want_wait: Duration::ZERO,
            fetch: None,
            fetch_due: false,
            recordings: None,
            index_at: None,
            events_at: None,
            events_failed: BTreeMap::new(),
            index_send_at: None,
            index_hold: None,
            dirty: false,
            reseal,
            joining: false,
        })
    }

    /// The keys new batches are sealed with (the roster's current epoch), if this account has them.
    pub(crate) fn current_keys(&self) -> Option<Arc<NotebookKeys>> {
        let r = &self.verified.as_ref()?.roster;
        self.keyring.get(&r.epoch()).cloned()
    }

    pub(crate) fn may_write(&self, account: Uuid) -> bool {
        let Some(v) = &self.verified else { return false };
        v.roster.member(&account).and_then(|m| m.role_now(&v.roster)).is_some_and(Role::may_write) && self.current_keys().is_some()
    }

    pub(crate) async fn persist(&mut self) -> Result<()> {
        if !self.dirty {
            return Ok(());
        }
        let (id, cursor, counters) = (self.id.to_string(), self.cursor.to_string(), self.counters.encode());
        blocking(&self.store, move |s| {
            s.kv_set(KV_NOTEBOOK, id.as_bytes())?;
            s.kv_set(KV_CURSOR, cursor.as_bytes())?;
            s.kv_set(KV_COUNTERS, counters.as_bytes())
        })
        .await?;
        self.dirty = false;
        Ok(())
    }

    fn fail(&mut self, step: Step, problem: SyncProblem, text: String) {
        if matches!(problem, SyncProblem::Deleted | SyncProblem::Removed) {
            self.subscribed = false;
            self.in_flight = None;
            self.pending = 0;
        }
        self.trouble = Some(Trouble { step, problem, text });
    }

    fn went_well(&mut self, step: Step) {
        if self.trouble.as_ref().is_some_and(|t| t.step == step) {
            self.trouble = None;
        }
    }

    /// Deleted, or this account is out of it.
    fn gone(&self) -> bool {
        self.trouble.as_ref().is_some_and(|t| matches!(t.problem, SyncProblem::Deleted | SyncProblem::Removed))
    }

    fn deleted(&self) -> bool {
        self.trouble.as_ref().is_some_and(|t| t.problem == SyncProblem::Deleted)
    }

    /// Read the roster again and keep what is wrong with it as the notebook's problem. `Err`: the
    /// connection or the session is what failed.
    async fn update_roster<T: Transport>(&mut self, ctx: &Ctx<'_, T>) -> Result<bool> {
        match self.refresh_roster(ctx).await {
            Ok(()) => {
                self.went_well(Step::Roster);
                Ok(true)
            }
            Err(e) if of_connection(&e) => Err(e),
            Err(e) => {
                folio_log::warn("sync: roster not usable", &[("notebook", folio_log::text(self.id.to_string())), ("error", folio_log::err(&e))]);
                self.fail(Step::Roster, SyncProblem::of(&e), format!("roster: {e}"));
                self.blocked_until = Some(Instant::now() + ctx.cfg.retry_refused);
                Ok(false)
            }
        }
    }

    /// Something about this notebook went wrong and its batches cannot be handled now: it stops listening
    /// and asks again from its cursor after a while, so nothing is skipped. The other notebooks go on. `Err`:
    /// the connection or the session is what failed.
    async fn hold_off<T: Transport>(&mut self, ctx: &Ctx<'_, T>, tx: &mpsc::Sender<ClientMsg>, can_unsubscribe: bool, step: Step, e: anyhow::Error) -> Result<()> {
        if of_connection(&e) {
            return Err(e);
        }
        folio_log::warn("sync: notebook held off", &[("notebook", folio_log::text(self.id.to_string())), ("cursor", (self.cursor as i64).into()), ("error", folio_log::err(&e))]);
        self.fail(step, SyncProblem::of(&e), format!("{e:#}"));
        self.blocked_until = Some(Instant::now() + ctx.cfg.retry_refused);
        self.caught_up = false;
        if std::mem::take(&mut self.subscribed) && can_unsubscribe {
            // An older server goes on sending; what comes meanwhile is ignored.
            ctx.send(tx, ClientMsg::Unsubscribe { notebooks: vec![self.id] }).await?;
        }
        Ok(())
    }

    /// Ask for everything after the cursor.
    async fn subscribe<T: Transport>(&mut self, ctx: &Ctx<'_, T>, tx: &mpsc::Sender<ClientMsg>) -> Result<()> {
        ctx.send(tx, ClientMsg::Subscribe { subs: vec![Sub { notebook: self.id, cursor: self.cursor }] }).await?;
        self.subscribed = true;
        self.caught_up = false;
        Ok(())
    }

    /// Batches before `seq` did not come. (This device's own batch may be stored and its ack still to come.)
    fn hole_before(&self, seq: u64) -> bool {
        let known = self.seen.range(..seq).count() as u64;
        let missing = seq.saturating_sub(self.cursor + 1).saturating_sub(known);
        missing > u64::from(self.in_flight.as_ref().is_some_and(|f| f.sent))
    }

    fn mark_seen(&mut self, seq: u64) {
        if seq <= self.cursor {
            return;
        }
        self.seen.insert(seq);
        while self.seen.remove(&(self.cursor + 1)) {
            self.cursor += 1;
            self.holes = 0;
        }
        self.dirty = true;
    }

    /// Fetch the roster, the device lists and this account's envelopes; verify them; make the
    /// store's members list follow the roster.
    pub(crate) async fn refresh_roster<T: Transport>(&mut self, ctx: &Ctx<'_, T>) -> Result<()> {
        let bundle = ctx.t.roster(self.id).await?;
        let (id, me) = (self.id, self.access.account);
        let pinned: Option<OwnerPin> = blocking(&self.store, |s| Ok(s.kv_get(KV_OWNER)?.and_then(|v| serde_json::from_slice(&v).ok()))).await?;
        let handovers: Vec<Vec<u8>> = bundle.handovers.iter().map(|h| h.to_vec()).collect();
        let lines = Lines::open(&bundle.lines).map_err(|e| untrusted(format!("the identities of the members: {e}")))?;
        // Another device changed the keys of this account: the notebook's next ones are sealed to those.
        if let (Some(own), Some(k)) = (&ctx.cfg.own, &ctx.cfg.keeper) {
            if own.keys().behind(&me, &lines) {
                k.catch_up().await?;
            }
        }
        let own = ctx.cfg.own.as_ref().map(|o| o.keys());
        let mine = |ed: &[u8; 32]| *ed == self.access.identity_ed25519 || own.as_ref().is_some_and(|o| o.knows(ed));
        let (r, pin) = Roster::verify_along(&bundle.roster, id, pinned.as_ref(), &handovers, &lines).map_err(untrusted)?;
        if r.owner == me && !mine(&pin.ed25519) {
            return Err(untrusted("the roster claims this account owns the notebook with another identity key"));
        }
        if r.member(&me).is_some_and(|m| !mine(&m.identity.ed25519)) {
            return Err(untrusted("the roster lists this account with another identity key"));
        }
        let fits = |m: &roster::RosterMember| match self.access.kind {
            Recipient::Identity => !r.own_password,
            Recipient::Member => r.own_password && m.member_key == Some(self.access.recipient.public()),
        };
        if r.member(&me).is_some_and(|m| m.role_now(&r).is_some() && !fits(m)) {
            // Its password was put, taken away or both on another device: what opens it is found out again.
            blocking(&self.store, |s| s.kv_delete(KV_OWN_PASSWORD)).await?;
            return Err(AccountError::OpensAnotherWay.into());
        }
        // Device lists, each signed by its account's identity, never older than one seen.
        let accounts: Vec<Uuid> = r.members.iter().map(|m| m.account).collect();
        let seen: HashMap<Uuid, u64> = blocking(&self.store, move |s| {
            let mut m = HashMap::new();
            for a in accounts {
                if let Some(v) = s.kv_get(&format!("{KV_DEVICES}{a}"))?.and_then(|v| String::from_utf8(v).ok()).and_then(|v| v.parse().ok()) {
                    m.insert(a, v);
                }
            }
            Ok(m)
        })
        .await?;
        let mut devices = HashMap::new();
        let mut versions = Vec::new();
        for m in &r.members {
            let Some(sd) = bundle.devices.iter().find(|d| d.account == m.account) else { continue };
            let list = DeviceList::verify(&sd.signed, m.account, &lines.now(&m.account, &m.identity).ed25519).map_err(|e| untrusted(format!("device list of {}: {e}", m.account)))?;
            if let Some(v) = seen.get(&m.account) {
                if list.version < *v {
                    return Err(untrusted(format!("device list of {} rolled back (version {} after {v})", m.account, list.version)));
                }
            }
            versions.push((m.account, list.version));
            let known = list.devices.iter().map(|d| (d.id, KnownDevice { ed25519: d.ed25519, last_counter: None }));
            let gone = list.removed.iter().map(|d| (d.id, KnownDevice { ed25519: d.ed25519, last_counter: Some(d.last_counter) }));
            devices.insert(m.account, known.chain(gone).collect::<HashMap<_, _>>());
        }
        // Keys this account does not hold yet: the epochs it was a member in and, for a member added
        // later, the earlier ones the owner sealed to it (the history).
        let want: Vec<u32> = if r.member(&me).is_some() { r.epochs.iter().map(|e| e.epoch).filter(|e| !self.keyring.contains_key(e)).collect() } else { Vec::new() };
        if !want.is_empty() {
            let mk = ctx.t.member_keys(id).await?;
            keep(&self.store, KV_ENVELOPES, wire::encode(&mk)).await?;
            for env in mk.envelopes.iter().filter(|e| want.contains(&e.epoch)) {
                let check = r.epoch_info(env.epoch).ok_or_else(|| untrusted("envelope of an unknown epoch"))?.key_check;
                let nk = self.access.open(own.as_deref(), id, env, &check).map_err(|e| untrusted(format!("envelope of epoch {}: {e}", env.epoch)))?;
                self.keyring.insert(env.epoch, Arc::new(nk.keys(id, env.epoch)));
            }
        }
        let entries: Vec<RosterEntry> = r.current_members().filter_map(|m| Some(RosterEntry { member: m.account.to_string(), role: store_role(m.role_now(&r)?) })).collect();
        let me_s = me.to_string();
        let pin_json = serde_json::to_vec(&pin)?;
        ctx.cfg.owners.lock().unwrap().insert(id, pin);
        let member = blocking(&self.store, move |s| {
            s.kv_set(KV_OWNER, &pin_json)?;
            for (a, v) in versions {
                s.kv_set(&format!("{KV_DEVICES}{a}"), v.to_string().as_bytes())?;
            }
            if entries.iter().any(|e| e.member == me_s) {
                s.sync_apply_roster(&me_s, &entries)?;
            }
            Ok(s.actor().member)
        })
        .await?;
        if member != me.to_string() && r.member(&me).and_then(|m| m.role_now(&r)).is_some() {
            bail!("the notebook store writes as another member; open it as the account");
        }
        keep(&self.store, KV_BUNDLE, wire::encode(&bundle)).await?;
        self.verified = Some(Verified { roster: r, devices, head: bundle.head });
        // Before anything is applied: what this account keeps in the notebook can be read from now on.
        if let Some(o) = &own {
            let (key, before) = (o.ak.own_key(me, id), o.ak.former_own_keys(me, id));
            let rep = blocking(&self.store, move |s| s.sync_own_after(*key, before)).await?;
            self.events_at = None;
            if rep.memory || rep.calendar || rep.voices || !rep.chats.is_empty() {
                ctx.emit(SyncEvent::Applied { notebook: id, pages: BTreeSet::new(), tree: false, calendar: rep.calendar, settings: false, chats: rep.chats, memory: rep.memory, voices: rep.voices, talk: rep.talk, accounts_gone: rep.accounts_gone });
            }
        }
        Ok(())
    }

    /// Check a sealed object against the signed roster and device lists, and open it. `seq`: where a
    /// batch is stored (its epoch's window is checked). The outer `Err`: it could not be checked now (the
    /// roster could not be fetched, or is not to be trusted); the inner one: it is refused for good.
    pub(crate) async fn check_and_open<T: Transport>(&mut self, ctx: &Ctx<'_, T>, sealed: &[u8], kind: Kind, seq: Option<u64>, max: usize) -> Result<Result<Opened, String>> {
        if let Some(fresh) = self.needs_roster(sealed) {
            if fresh {
                self.refresh_roster(ctx).await.map_err(|e| e.context(RosterTrouble))?;
            }
        }
        Ok(self.open_checked(ctx, sealed, kind, seq, max))
    }

    /// Whether the object names a device or an epoch added since the roster was fetched, or covers more than
    /// there was then. (An epoch the
    /// roster already lists without a key for this account will not get one by fetching again.)
    pub(crate) fn needs_roster(&self, sealed: &[u8]) -> Option<bool> {
        let h = seal::parse(sealed).ok()?.header.clone();
        Some(match &self.verified {
            None => true,
            Some(v) => {
                let late = v.device(&h.device).is_some_and(|(_, d)| d.last_counter.is_some_and(|l| h.kind.is_batch() && h.counter > l));
                let ahead = h.kind == Kind::Snapshot && h.counter > v.head;
                v.device(&h.device).is_none() || late || ahead || (!self.keyring.contains_key(&h.epoch) && h.epoch > v.roster.epoch())
            }
        })
    }

    fn open_checked<T: Transport>(&self, ctx: &Ctx<'_, T>, sealed: &[u8], kind: Kind, seq: Option<u64>, max: usize) -> Result<Opened, String> {
        let p = seal::parse(sealed).map_err(|e| e.to_string())?;
        let h = p.header.clone();
        if h.kind != kind || h.notebook != self.id {
            return Err("sealed for another kind or notebook".into());
        }
        if kind.is_batch() && h.device == ctx.device.id() && !self.joining {
            return Ok(Opened::Own);
        }
        let v = self.verified.as_ref().ok_or("no verified roster")?;
        let Some((account, device)) = v.device(&h.device) else { return Err("sealed by a device that is not in a member's signed device list".into()) };
        if kind.is_batch() && device.last_counter.is_some_and(|l| h.counter > l) {
            return Err("sealed by a device after it was removed from its account".into());
        }
        let r = &v.roster;
        let role = r.member(&account).and_then(|m| m.role_at(h.epoch));
        match kind {
            Kind::Attachment if role.is_none() => return Err("sealed by an account that was not a member in that epoch".into()),
            Kind::Attachment => {}
            Kind::Presence | Kind::Talk if role.is_some() => {}
            _ if !role.is_some_and(Role::may_write) => return Err("sealed by an account that could not write in that epoch".into()),
            _ => {}
        }
        if let Some(seq) = seq {
            if !r.in_window(h.epoch, seq) {
                return Err(format!("a batch of epoch {} stored after that epoch ended", h.epoch));
            }
        }
        if kind == Kind::Snapshot {
            // Its counter is the last seq it covers, and the cursor will jump there: never past the last batch
            // of the epoch it is sealed in (a new epoch's snapshot may well end before that epoch began),
            // nor past what the server holds.
            //
            // What is left: a snapshot of a removed device is accepted, because it may be the only one that
            // covers the batches already compacted. Its counter is a seq, so the device's last counter says
            // nothing about it. That device, with help from the server (which refuses its uploads), could
            // give a new snapshot sealed with the keys it had: whoever takes it gets content of
            // someone who could write in that epoch, and skips at most the rest of that epoch.
            if !r.in_window(h.epoch, h.counter) {
                return Err(format!("a snapshot of epoch {} that covers batches after that epoch ended", h.epoch));
            }
            if h.counter > v.head {
                return Err(format!("a snapshot that covers up to {} of {} batches", h.counter, v.head));
            }
        }
        let keys = self.keyring.get(&h.epoch).cloned().ok_or_else(|| format!("no key for epoch {}", h.epoch))?;
        p.verify(&device.ed25519).map_err(|e| e.to_string())?;
        let plain = p.open(&keys, max).map_err(|e| e.to_string())?;
        if !matches!(kind, Kind::Attachment | Kind::Index | Kind::Version | Kind::Presence) {
            match folio_store::crdt_envelope_sender(&plain) {
                Ok((member, _)) if member == account.to_string() => {}
                Ok(_) => return Err("the changes claim another sender than the signing device's account".into()),
                Err(e) => return Err(format!("changes do not parse: {e}")),
            }
        }
        Ok(Opened::Plain { device: h.device, counter: h.counter, epoch: h.epoch, plain })
    }

    /// Handle batch `seq`: verify, open, import (or refuse), and advance the cursor. An `Err` is a
    /// local failure (the store): the batch is not counted as handled and comes again.
    pub(crate) async fn apply_batch<T: Transport>(&mut self, ctx: &Ctx<'_, T>, seq: u64, sealed: impl AsRef<[u8]> + Send) -> Result<()> {
        let sealed = sealed.as_ref();
        if seq <= self.cursor || self.seen.contains(&seq) {
            return Ok(());
        }
        let kind = seal::parse(sealed).ok().map(|p| p.header.kind).filter(|k| k.is_batch()).unwrap_or(Kind::Batch);
        match self.check_and_open(ctx, sealed, kind, Some(seq), MAX_BATCH_PLAIN).await? {
            Ok(Opened::Own) => {}
            Ok(Opened::Plain { device, counter, epoch, plain }) => match self.counters.check(device, counter) {
                Err(r) => folio_log::warn("sync: batch refused", &[("seq", (seq as i64).into()), ("reason", folio_log::text(r.to_string()))]),
                Ok(()) => {
                    let n = plain.len();
                    let writers = member_ids(self.verified.as_ref().map(|v| v.roster.writers_at(epoch)).unwrap_or_default());
                    let sender = self.verified.as_ref().and_then(|v| v.device(&device)).map(|(a, _)| a.to_string()).unwrap_or_default();
                    let rep = blocking(&self.store, move |s| {
                        let speakers = HashSet::from([sender.clone()]);
                        s.crdt_import_with(&plain, if kind == Kind::Talk { ImportAuth::Talk(&sender) } else { ImportAuth::Shared { writers: &writers, speakers: &speakers } })
                    })
                    .await?;
                    if !rep.rejected.is_empty() {
                        folio_log::warn("sync: documents refused by the store", &[("seq", (seq as i64).into()), ("docs", rep.rejected.len().into())]);
                    }
                    if rep.pending {
                        folio_log::warn("sync: changes waiting for earlier ones", &[("seq", (seq as i64).into())]);
                    }
                    self.conflicts = rep.conflicts;
                    self.want_blobs = true;
                    if rep.calendar {
                        self.events_at = None;
                    }
                    self.versions.hear();
                    if rep.talk || rep.tree || rep.calendar || rep.settings || rep.memory || rep.voices || !rep.chats.is_empty() || !rep.pages.is_empty() {
                        ctx.emit(SyncEvent::Applied { notebook: self.id, pages: rep.pages.clone(), tree: rep.tree, calendar: rep.calendar, settings: rep.settings, chats: rep.chats, memory: rep.memory, voices: rep.voices, talk: rep.talk, accounts_gone: rep.accounts_gone });
                    }
                    folio_log::debug("sync: batch applied", &[("seq", (seq as i64).into()), ("bytes", n.into()), ("rows", rep.rows_changed.into())]);
                }
            },
            Err(reason) => folio_log::warn("sync: batch refused", &[("seq", (seq as i64).into()), ("reason", folio_log::text(reason))]),
        }
        self.mark_seen(seq);
        Ok(())
    }

    /// Take the whole-notebook snapshot from the server and go on from what it covers.
    pub(crate) async fn resync_from_snapshot<T: Transport>(&mut self, ctx: &Ctx<'_, T>) -> Result<bool> {
        let got = match &ctx.got {
            Some(g) => ctx.t.get_snapshot_with(self.id, WHOLE_NOTEBOOK, g.clone()).await?,
            None => ctx.t.get_snapshot(self.id, WHOLE_NOTEBOOK).await?,
        };
        let Some(sealed) = got else { return Ok(false) };
        let upto = seal::parse(&sealed).map_err(|e| anyhow!("snapshot: {e}"))?.header.counter;
        match self.check_and_open(ctx, &sealed, Kind::Snapshot, None, MAX_SNAPSHOT_PLAIN).await? {
            Ok(Opened::Plain { plain, epoch, .. }) => {
                let writers = member_ids(self.verified.as_ref().map(|v| v.roster.writers_up_to(epoch)).unwrap_or_default());
                let speakers = member_ids(self.verified.as_ref().map(|v| v.roster.members_up_to(epoch)).unwrap_or_default());
                let mut parts = vec![plain];
                if self.joining {
                    // A browser has one thread for this and for what is on the screen. What is made here is thrown
                    // away if it does not get to the end, so it need not come in at once.
                    let whole = parts.remove(0);
                    parts = rt::spawn_blocking(move || folio_store::crdt_envelope_parts(&whole, JOIN_PART)).await.context("snapshot task")??;
                }
                let last = parts.pop().unwrap_or_default();
                let mut docs = 0;
                // What goes in is told as what came down, of the same size.
                let (whole, size) = (parts.iter().map(Vec::len).sum::<usize>() + last.len(), sealed.len());
                let got = ctx.got.clone().filter(|_| self.joining);
                let (mut gone, mut told) = (0, 0);
                let mut tell = |n: usize| {
                    gone += n;
                    let now = (size as u128 * gone as u128 / whole.max(1) as u128) as u64;
                    if let Some(g) = &got {
                        g(now - std::mem::replace(&mut told, now));
                    }
                };
                for part in parts {
                    tell(part.len());
                    let (w, sp) = (writers.clone(), speakers.clone());
                    docs += blocking(&self.store, move |s| s.crdt_import_with(&part, ImportAuth::Shared { writers: &w, speakers: &sp })).await?.docs;
                }
                tell(last.len());
                let joining = self.joining;
                let (rep, mut pages) = blocking(&self.store, move |s| {
                    let rep = s.crdt_import_with(&last, ImportAuth::Shared { writers: &writers, speakers: &speakers })?;
                    if joining {
                        s.talk_mark_all_read()?;
                    }
                    let all: BTreeSet<String> = s.page_tree()?.into_iter().map(|e| e.meta.id).collect();
                    Ok((rep, all))
                })
                .await?;
                pages.extend(rep.pages.iter().cloned());
                ctx.emit(SyncEvent::Applied { notebook: self.id, pages, tree: true, calendar: rep.calendar, settings: rep.settings, chats: rep.chats, memory: rep.memory, voices: rep.voices, talk: rep.talk, accounts_gone: rep.accounts_gone });
                self.conflicts = rep.conflicts;
                self.want_blobs = true;
                self.events_at = None;
                if upto > self.cursor {
                    self.cursor = upto;
                    self.seen.retain(|s| *s > upto);
                    while self.seen.remove(&(self.cursor + 1)) {
                        self.cursor += 1;
                    }
                }
                self.dirty = true;
                folio_log::info("sync: snapshot applied", &[("notebook", folio_log::text(self.id.to_string())), ("upto", (upto as i64).into()), ("docs", (docs + rep.docs).into())]);
                Ok(true)
            }
            Ok(Opened::Own) => Ok(false),
            Err(reason) => bail!("the snapshot was refused: {reason}"),
        }
    }

    /// Seal and upload a whole-notebook snapshot covering up to the cursor.
    pub(crate) async fn upload_snapshot<T: Transport>(&mut self, ctx: &Ctx<'_, T>) -> Result<()> {
        let upto = self.cursor;
        let keys = self.current_keys().context("no key for the current epoch")?;
        let (env, _) = blocking(&self.store, |s| s.sync_snapshot()).await?;
        let sealed = ctx.seal(Kind::Snapshot, keys, upto, WHOLE_NOTEBOOK.as_bytes().to_vec(), env).await?;
        let n = sealed.len();
        match ctx.t.put_snapshot(self.id, WHOLE_NOTEBOOK, sealed).await {
            Ok(()) => folio_log::info("sync: snapshot uploaded", &[("notebook", folio_log::text(self.id.to_string())), ("upto", (upto as i64).into()), ("bytes", n.into())]),
            Err(e) if e.downcast_ref::<Rejected>().is_some_and(|r| matches!(r.0, Reject::StaleSnapshot { .. })) => {}
            Err(e) => return Err(e),
        }
        Ok(())
    }

    async fn purge<T: Transport>(&self, ctx: &Ctx<'_, T>, upto: u64, blobs: Vec<String>) -> Result<()> {
        let epoch = self.verified.as_ref().context("no verified roster")?.roster.epoch();
        let mut upto = upto;
        let mut chunks = blobs.chunks(MAX_PURGE);
        loop {
            let chunk = chunks.next();
            if chunk.is_none() && upto == 0 {
                return Ok(());
            }
            let body = wire::encode(&Purge { notebook: self.id, epoch, upto: std::mem::take(&mut upto), blobs: chunk.unwrap_or_default().to_vec() });
            let sig = ctx.device.signer().sign(&[PURGE_CTX, &body].concat()).to_vec();
            ctx.t.purge(self.id, SignedPurge { body, sig }).await?;
        }
    }

    /// The next step of the new sealing of everything ([`KV_RESEAL`]), with nothing waiting to be sent. Nothing is
    /// deleted before what takes its place is there, but for what this device can make again at once: cut
    /// short, it goes on or starts over.
    async fn reseal_step<T: Transport>(&mut self, ctx: &Ctx<'_, T>, step: Reseal) -> Result<()> {
        let epoch = self.verified.as_ref().context("no verified roster")?.roster.epoch();
        match step {
            Reseal::Start(e) if epoch < e => return Ok(()),
            Reseal::Files(e) if e == epoch => {
                if self.swept && self.sweep.is_none() && self.blob_trouble.is_none() && self.fetch.is_none() && !self.want_blobs {
                    blocking(&self.store, |s| s.kv_delete(KV_RESEAL)).await?;
                    self.reseal = None;
                    folio_log::info("sync: everything sealed again", &[("notebook", folio_log::text(self.id.to_string())), ("epoch", (epoch as i64).into())]);
                }
                return Ok(());
            }
            _ => {}
        }
        self.upload_snapshot(ctx).await?;
        // The pictures of the conversations and the calendars keep their id whatever the key: they go before they are sent again.
        let (own, index) = blocking(&self.store, move |s| {
            let mut own = Vec::new();
            for (h, id) in s.sync_own_pictures()? {
                if s.attachment_info(&h)?.is_some() {
                    own.push(id);
                }
            }
            let (events, files): (Vec<_>, Vec<_>) = s.sync_events_used()?.into_iter().unzip();
            own.extend(files);
            s.sync_events_gone(&events)?;
            let index = s.sync_index_used()?;
            for h in attachments(s)? {
                s.kv_delete(&format!("{KV_BLOB_UP}{h}"))?;
            }
            s.sync_index_gone(&index)?;
            Ok((own, index))
        })
        .await?;
        let old = |sha: &[u8; 32]| self.earlier_ids(epoch, sha);
        let ids: Vec<String> = own.into_iter().chain(index.iter().flat_map(|p| old(&p.digest))).collect();
        self.purge(ctx, self.cursor, ids).await?;
        blocking(&self.store, move |s| s.kv_set(KV_RESEAL, format!("files {epoch}").as_bytes())).await?;
        self.reseal = Some(Reseal::Files(epoch));
        (self.sweep, self.swept) = (None, false);
        (self.blob_trouble, self.blob_retry) = (None, None);
        Ok(())
    }

    /// The ids something had under the keys of the epochs before `epoch`.
    fn earlier_ids(&self, epoch: u32, sha: &[u8; 32]) -> Vec<String> {
        self.keyring.range(..epoch).map(|(_, k)| k.blob_id(sha)).collect()
    }

    /// Upload the attachments the notebook points at that the server does not have from here, for a while
    /// ([`BLOB_TURN`]); the next call goes on. One that cannot go up now (refused, unreadable here) does not
    /// stop the others, nor the text: it is sent again later. `Err`: the connection.
    async fn upload_attachments<T: Transport>(&mut self, ctx: &Ctx<'_, T>) -> Result<()> {
        if self.sweep.is_none() {
            let (todo, seq) = blocking(&self.store, |s| {
                let seq = s.sync_outbox_pending()?.max_seq;
                let mut v = VecDeque::new();
                for h in attachments(s)? {
                    if s.attachment_info(h.trim_start_matches(OWN))?.is_some() && s.kv_get(&format!("{KV_BLOB_UP}{h}"))?.is_none() {
                        v.push_back(h);
                    }
                }
                Ok((v, seq))
            })
            .await?;
            self.sweep = Some(Sweep { todo, ..Default::default() });
            self.swept_seq = seq;
        }
        let started = Instant::now();
        while let Some(h) = self.sweep.as_ref().and_then(|s| s.todo.front().cloned()) {
            if started.elapsed() >= BLOB_TURN {
                return Ok(());
            }
            let Some(keys) = self.current_keys() else { return Ok(()) };
            let epoch = self.verified.as_ref().map(|v| v.roster.epoch());
            let refused = match self.upload_attachment(ctx, keys, &h).await {
                Ok(true) => None,
                // A part of a big one: the next, when its turn comes.
                Ok(false) => continue,
                Err(e) if of_connection(&e) => return Err(e),
                Err(e) => {
                    if matches!(e.downcast_ref::<Rejected>(), Some(Rejected(Reject::WrongEpoch { .. }))) {
                        // The keys moved on: again with the new ones.
                        if !self.update_roster(ctx).await? || self.verified.as_ref().map(|v| v.roster.epoch()) != epoch {
                            return Ok(());
                        }
                    }
                    folio_log::warn("sync: attachment not uploaded", &[("error", folio_log::err(&e))]);
                    let text = e.downcast_ref::<Rejected>().map_or_else(|| format!("{e:#}"), |r| r.0.to_string());
                    Some(Trouble { step: Step::Push, problem: SyncProblem::of(&e), text })
                }
            };
            let s = self.sweep.as_mut().expect("a sweep under way");
            s.todo.pop_front();
            s.parts = None;
            s.refused = refused.or(s.refused.take());
        }
        let s = self.sweep.take().unwrap_or_default();
        self.swept = true;
        if s.refused.is_some() {
            // Sending an attachment only to be refused is expensive: wait longer each time.
            self.blob_wait = if self.blob_wait.is_zero() { ctx.cfg.retry_refused } else { (self.blob_wait * 2).min(ctx.cfg.retry_refused * 20) };
            self.blob_retry = Some(Instant::now() + self.blob_wait);
        } else {
            self.blob_wait = Duration::ZERO;
            self.blob_retry = None;
            self.swept = !s.again;
        }
        self.blob_trouble = s.refused;
        Ok(())
    }

    /// Send one, or the next part of a big one. `false`: there is more of it to send. The object that says how it is
    /// cut goes last: whoever finds it finds the parts.
    async fn upload_attachment<T: Transport>(&mut self, ctx: &Ctx<'_, T>, keys: Arc<NotebookKeys>, h: &str) -> Result<bool> {
        let own = h.starts_with(OWN);
        let h2 = h.trim_start_matches(OWN).to_string();
        let Some(sha) = sha256_of_hex(&h2) else { return Ok(true) };
        let blob = if own { self.own_id(&h2).await?.context("the conversation is gone")? } else { keys.blob_id(&sha) };
        let id = blob.clone();
        let part = ctx.cfg.part_bytes;
        let h3 = h2.clone();
        let size = blocking(&self.store, move |s| Ok(s.attachment_info(&h3)?.context("attachment vanished")?.size)).await?;
        let parts = (!own && size > part && ctx.server_minor >= wire::MINOR_PARTS).then_some(InParts { size, part });
        if let Some(p) = parts {
            if p.count() > keys::MAX_PARTS {
                bail!("an attachment of {size} bytes is too large");
            }
            let epoch = self.verified.as_ref().map_or(0, |v| v.roster.epoch());
            let done = self.sweep.as_ref().and_then(|s| s.parts).filter(|(e, _)| *e == epoch).map(|(_, n)| n);
            let key = format!("{KV_BLOB_PARTS}{h2}");
            let n = match done {
                Some(n) => n,
                None => {
                    let k = key.clone();
                    let v = blocking(&self.store, move |s| s.kv_get(&k)).await?.and_then(|v| String::from_utf8(v).ok()).unwrap_or_default();
                    // Cut the same way and with the same keys, or from the start.
                    v.strip_prefix(&format!("{epoch} {part} ")).and_then(|n| n.parse().ok()).unwrap_or(0)
                }
            };
            if n < p.count() {
                let bytes = blocking(&self.store, move |s| s.sync_attachment_part(&h2, n, p.part, p.len(n))).await?;
                let id = keys::blob_part(&blob, n);
                let sealed = ctx.seal(Kind::Attachment, keys, 0, id.as_bytes().to_vec(), bytes).await?;
                ctx.t.put_blob(self.id, &id, sealed).await?;
                let v = format!("{epoch} {part} {}", n + 1);
                blocking(&self.store, move |s| s.kv_set(&key, v.as_bytes())).await?;
                if let Some(s) = &mut self.sweep {
                    s.parts = Some((epoch, n + 1));
                }
                folio_log::debug("sync: part of an attachment uploaded", &[("part", (n as i64).into()), ("of", (p.count() as i64).into())]);
                return Ok(false);
            }
        }
        let sealed = self.seal_attachment(ctx, keys, h2, id, own, parts).await?;
        let n = sealed.len();
        ctx.t.put_blob(self.id, &blob, sealed).await?;
        if let (Some(Reseal::Files(e)), false) = (self.reseal, own) {
            self.purge(ctx, 0, self.earlier_ids(e, &sha)).await?;
        }
        let key = format!("{KV_BLOB_UP}{h}");
        let parts_key = format!("{KV_BLOB_PARTS}{h}");
        blocking(&self.store, move |s| {
            s.kv_set(&key, b"1")?;
            s.kv_delete(&parts_key)
        })
        .await?;
        folio_log::debug("sync: attachment uploaded", &[("bytes", n.into())]);
        Ok(true)
    }

    async fn seal_attachment<T: Transport>(&self, ctx: &Ctx<'_, T>, keys: Arc<NotebookKeys>, hash: String, id: String, own: bool, parts: Option<InParts>) -> Result<Vec<u8>> {
        let aux = id.as_bytes().to_vec();
        let plain = blocking(&self.store, move |s| {
            let info = s.attachment_info(&hash)?.context("attachment vanished")?;
            let bytes = if parts.is_some() { Vec::new() } else { s.read_attachment(&hash)? };
            let plain = encode_attachment(info.original_name.as_deref(), &info.mime, &bytes, parts);
            if own { s.sync_seal_own(&id, &plain) } else { Ok(plain) }
        })
        .await?;
        ctx.seal(Kind::Attachment, keys, 0, aux, plain).await
    }

    /// The attachments still to send that fit whole in one object, with their size. The names are for
    /// [`Nb::seal_whole`] and, after [`KV_BLOB_UP`], for saying they went.
    pub(crate) async fn unsent_attachments(&self, max: u64) -> Result<Vec<(String, u64)>> {
        blocking(&self.store, move |s| {
            let mut v = Vec::new();
            for h in attachments(s)? {
                if let Some(i) = s.attachment_info(h.trim_start_matches(OWN))?
                    && i.size <= max
                    && s.kv_get(&format!("{KV_BLOB_UP}{h}"))?.is_none()
                {
                    v.push((h, i.size));
                }
            }
            Ok(v)
        })
        .await
    }

    /// One of those, sealed, and its id on the server.
    pub(crate) async fn seal_whole<T: Transport>(&self, ctx: &Ctx<'_, T>, h: &str) -> Result<Option<(String, Vec<u8>)>> {
        let (own, hash) = (h.starts_with(OWN), h.trim_start_matches(OWN).to_string());
        let (Some(keys), Some(sha)) = (self.current_keys(), sha256_of_hex(&hash)) else { return Ok(None) };
        let id = if own { self.own_id(&hash).await? } else { Some(keys.blob_id(&sha)) };
        let Some(id) = id else { return Ok(None) };
        let sealed = self.seal_attachment(ctx, keys, hash, id.clone(), own, None).await?;
        Ok(Some((id, sealed)))
    }

    /// The id on the server of a picture of this account's conversations.
    async fn own_id(&self, hash: &str) -> Result<Option<String>> {
        let h = hash.to_string();
        blocking(&self.store, move |s| Ok(s.sync_own_pictures()?.into_iter().find(|p| p.0 == h).map(|p| p.1))).await
    }

    /// Tell the server which attachments the notebook uses, once a day ([`EngineConfig::used_every`]): it deletes
    /// those nobody uses for a month. One it no longer has and is used again here goes up again.
    async fn tell_used<T: Transport>(&mut self, ctx: &Ctx<'_, T>) -> Result<()> {
        if ctx.server_minor < wire::MINOR_USED || self.used_check.is_some_and(|t| Instant::now() < t) {
            return Ok(());
        }
        let every = ctx.cfg.used_every;
        self.used_check = Some(Instant::now() + every.min(Duration::from_secs(600)));
        let now = std::mem::take(&mut self.used_now);
        let (due, hashes, recordings, own, others, index, (events, joint)) = blocking(&self.store, move |s| {
            let last = s.kv_get(KV_USED_AT)?.and_then(|v| String::from_utf8(v).ok()?.parse::<i64>().ok()).unwrap_or(0);
            // A clock put back does not leave it for later.
            let due = now || !(0..every.as_millis() as i64).contains(&(folio_log::now_ms() - last));
            Ok(if due { (due, s.sync_attachments_used()?, s.sync_attachments_recordings()?, s.sync_own_pictures()?, s.sync_own_files()?, s.sync_index_used()?, (s.sync_events_used()?, s.sync_joint_used()?)) } else { Default::default() })
        })
        .await?;
        if !due {
            return Ok(());
        }
        // Each under the key of every epoch: it went up with one of them.
        let mut used: Vec<(String, Vec<String>)> =
            hashes.into_iter().filter_map(|h| sha256_of_hex(&h).map(|sha| (h, self.keyring.values().map(|k| k.blob_id(&sha)).collect()))).collect();
        let audio = recordings.iter().filter_map(|h| sha256_of_hex(h)).flat_map(|sha| self.keyring.values().map(move |k| k.blob_id(&sha))).collect();
        used.extend(own.into_iter().map(|(h, id)| (format!("{OWN}{h}"), vec![id])));
        let index: Vec<(folio_store::IndexPage, Vec<String>)> = index.into_iter().map(|p| (p.clone(), self.index_ids(&p))).collect();
        // Other members' too: this device cannot open them, but they are in use.
        let ids: Vec<String> = used.iter().flat_map(|(_, ids)| ids.iter().cloned()).chain(index.iter().flat_map(|(_, ids)| ids.iter().cloned())).chain(others).chain(events.iter().map(|e| e.1.clone())).chain(joint.iter().flat_map(|j| self.joint_ids(&j.digest))).collect();
        let n = used.len();
        let r = match ctx.t.put_used(self.id, UsedBlobs { cursor: self.cursor, ids, audio }).await {
            Ok(r) => r,
            Err(e) if of_connection(&e) => return Err(e),
            Err(e) => {
                folio_log::warn("sync: the attachments in use could not be told", &[("error", folio_log::err(&e))]);
                return Ok(());
            }
        };
        if r.stale {
            // Something arrived meanwhile: again in a moment.
            self.used_check = Some(Instant::now() + ctx.cfg.retry_refused);
            return Ok(());
        }
        let missing: BTreeSet<String> = r.missing.into_iter().collect();
        let gone: Vec<String> = used.into_iter().filter(|(_, ids)| ids.iter().all(|i| missing.contains(i))).map(|(h, _)| h).collect();
        let index: Vec<_> = index.into_iter().filter(|(_, ids)| ids.iter().all(|i| missing.contains(i))).map(|(p, _)| p).collect();
        let events: Vec<String> = events.into_iter().filter(|(_, id)| missing.contains(id)).map(|(s, _)| s).collect();
        let joint: Vec<String> = joint.into_iter().filter(|j| self.joint_ids(&j.digest).iter().all(|i| missing.contains(i))).map(|j| j.source).collect();
        let again = blocking(&self.store, move |s| {
            let mut again = 0;
            if !joint.is_empty() && s.may(folio_store::Action::Edit) {
                s.sync_joint_gone(&joint)?;
            }
            s.sync_index_gone(&index)?;
            s.sync_events_gone(&events)?;
            for h in gone {
                again += usize::from(s.kv_delete(&format!("{KV_BLOB_UP}{h}"))?);
            }
            s.kv_set(KV_USED_AT, folio_log::now_ms().to_string().as_bytes())?;
            Ok(again)
        })
        .await?;
        if again > 0 {
            self.swept = false;
        }
        folio_log::debug("sync: attachments in use told", &[("used", n.into()), ("again", again.into())]);
        Ok(())
    }

    /// What the calendars of this person's accounts and subscriptions brought (`calendar/shared.rs` in the store): show
    /// what another device read, and send what was read here. `Err`: the connection.
    async fn calendars<T: Transport>(&mut self, ctx: &Ctx<'_, T>, writes: bool) -> Result<()> {
        if !self.caught_up || self.events_at.is_some_and(|t| Instant::now() < t) {
            return Ok(());
        }
        let started = Instant::now();
        self.events_at = Some(started + ctx.cfg.index_every);
        self.events_failed.retain(|_, until| *until > started);
        let mut skip: std::collections::HashSet<String> = self.events_failed.keys().cloned().collect();
        let mut took = 0;
        let r = loop {
            if started.elapsed() >= BLOB_TURN {
                self.events_at = None;
                break Ok(());
            }
            let k = skip.clone();
            let Some((e, have)) = blocking(&self.store, move |s| s.sync_events_want(&k)).await? else { break Ok(()) };
            // Once each turn, whatever happens.
            skip.insert(e.source.clone());
            let source = e.source.clone();
            let got = if have { Ok(None) } else { self.fetch_events(ctx, &e).await.map(Some) };
            let done = match got {
                Ok(content) => blocking(&self.store, move |s| s.sync_events_take(&e, content.as_deref())).await,
                Err(e) => Err(e),
            };
            match done {
                Ok(()) => took += 1,
                Err(e) if of_connection(&e) => break Err(e),
                Err(e) => {
                    folio_log::warn("sync: the events of a calendar did not come", &[("source", folio_log::text(&source)), ("error", folio_log::err(&e))]);
                    self.events_failed.insert(source, Instant::now() + ctx.cfg.retry_refused * 20);
                }
            }
        };
        if took > 0 {
            folio_log::debug("sync: calendars read by another device", &[("calendars", took.into()), ("ms", folio_log::since(started))]);
            ctx.emit(SyncEvent::Applied { notebook: self.id, pages: BTreeSet::new(), tree: false, calendar: true, settings: false, chats: BTreeSet::new(), memory: false, voices: false, talk: false, accounts_gone: BTreeSet::new() });
        }
        r?;
        self.joint(ctx, writes, started).await?;
        while writes && started.elapsed() < BLOB_TURN {
            let k = skip.clone();
            let Some((e, content)) = blocking(&self.store, move |s| s.sync_events_send(&k)).await? else { return Ok(()) };
            skip.insert(e.source.clone());
            let (source, n) = (e.source.clone(), content.len());
            match self.send_events(ctx, e, content).await {
                Ok(()) => folio_log::debug("sync: events of a calendar sent", &[("source", folio_log::text(&source)), ("bytes", n.into())]),
                Err(e) if of_connection(&e) => return Err(e),
                Err(e) => {
                    folio_log::warn("sync: the events of a calendar were not sent", &[("source", folio_log::text(&source)), ("error", folio_log::err(&e))]);
                    self.events_failed.insert(source, Instant::now() + ctx.cfg.retry_refused * 20);
                }
            }
        }
        Ok(())
    }

    /// The calendars people show to the others here (`calendar/joint.rs` in the store). `Err`: the connection.
    async fn joint<T: Transport>(&mut self, ctx: &Ctx<'_, T>, writes: bool, started: Instant) -> Result<()> {
        let mut changed = blocking(&self.store, |s| s.sync_joint_settle()).await?;
        let mut skip: std::collections::HashSet<String> = self.events_failed.keys().filter_map(|k| k.strip_prefix(JOINT)).map(str::to_string).collect();
        let mut lost = Ok(());
        while started.elapsed() < BLOB_TURN {
            let k = skip.clone();
            let Some(e) = blocking(&self.store, move |s| s.sync_joint_want(&k)).await? else { break };
            skip.insert(e.source.clone());
            let source = e.source.clone();
            let done = match self.fetch_joint(ctx, &e).await {
                Ok(content) => blocking(&self.store, move |s| s.sync_joint_take(&e, &content)).await,
                Err(e) => Err(e),
            };
            match done {
                Ok(()) => changed = true,
                Err(e) if of_connection(&e) => {
                    lost = Err(e);
                    break;
                }
                Err(e) => self.joint_failed(ctx, source, "did not come", &e),
            }
        }
        if changed {
            ctx.emit(SyncEvent::Applied { notebook: self.id, pages: BTreeSet::new(), tree: false, calendar: true, settings: false, chats: BTreeSet::new(), memory: false, voices: false, talk: false, accounts_gone: BTreeSet::new() });
        }
        lost?;
        while writes && started.elapsed() < BLOB_TURN {
            let k = skip.clone();
            let Some((e, content)) = blocking(&self.store, move |s| s.sync_joint_send(&k)).await? else { break };
            skip.insert(e.source.clone());
            let source = e.source.clone();
            match self.send_joint(ctx, e, content).await {
                Ok(()) => {}
                Err(e) if of_connection(&e) => return Err(e),
                Err(e) => self.joint_failed(ctx, source, "was not sent", &e),
            }
        }
        Ok(())
    }

    fn joint_failed<T: Transport>(&mut self, ctx: &Ctx<'_, T>, source: String, what: &'static str, e: &anyhow::Error) {
        folio_log::warn("sync: a calendar shown to the others", &[("what", what.into()), ("source", folio_log::text(&source)), ("error", folio_log::err(e))]);
        self.events_failed.insert(format!("{JOINT}{source}"), Instant::now() + ctx.cfg.retry_refused * 20);
    }

    /// The ids a file of `digest` may have on the server, the newest epoch first.
    fn joint_ids(&self, digest: &str) -> Vec<String> {
        sha256_of_hex(digest).map(|sha| self.keyring.values().rev().map(|k| k.blob_id(&sha)).collect()).unwrap_or_default()
    }

    async fn fetch_joint<T: Transport>(&mut self, ctx: &Ctx<'_, T>, e: &folio_store::JointEvents) -> Result<Vec<u8>> {
        for id in self.joint_ids(&e.digest) {
            let Some(sealed) = ctx.t.get_blob(self.id, &id).await? else { continue };
            return match self.check_and_open(ctx, &sealed, Kind::Attachment, None, MAX_BLOB_PLAIN).await? {
                Ok(Opened::Plain { plain, .. }) => folio_cloud_proto::seal::unpack(&plain, folio_store::EVENTS_MAX).context("unpacking"),
                Ok(Opened::Own) => bail!("it cannot be opened yet"),
                Err(reason) => bail!("refused: {reason}"),
            };
        }
        bail!("the server does not have it")
    }

    async fn send_joint<T: Transport>(&mut self, ctx: &Ctx<'_, T>, e: folio_store::JointEvents, content: Vec<u8>) -> Result<()> {
        let keys = self.current_keys().context("no key")?;
        let id = keys.blob_id(&sha256_of_hex(&e.digest).context("a digest")?);
        let sealed = ctx.seal(Kind::Attachment, keys, 0, id.as_bytes().to_vec(), folio_cloud_proto::seal::pack(&content)?).await?;
        ctx.t.put_blob(self.id, &id, sealed).await?;
        folio_log::debug("sync: a calendar shown to the others sent", &[("source", folio_log::text(&e.source)), ("bytes", content.len().into())]);
        blocking(&self.store, move |s| s.sync_joint_sent(&e)).await
    }

    async fn fetch_events<T: Transport>(&mut self, ctx: &Ctx<'_, T>, e: &folio_store::SharedEvents) -> Result<Vec<u8>> {
        let sealed = ctx.t.get_blob(self.id, &e.file).await?.context("the server does not have it")?;
        let sealed = match self.check_and_open(ctx, &sealed, Kind::Attachment, None, MAX_BLOB_PLAIN).await? {
            Ok(Opened::Plain { plain, .. }) => plain,
            Ok(Opened::Own) => bail!("it cannot be opened yet"),
            Err(reason) => bail!("refused: {reason}"),
        };
        let id = e.file.clone();
        let packed = blocking(&self.store, move |s| s.sync_open_own(&id, &sealed)).await?.context("it does not open")?;
        folio_cloud_proto::seal::unpack(&packed, folio_store::EVENTS_MAX).context("unpacking")
    }

    async fn send_events<T: Transport>(&mut self, ctx: &Ctx<'_, T>, e: folio_store::SharedEvents, content: Vec<u8>) -> Result<()> {
        let keys = self.current_keys().context("no key")?;
        let id = e.file.clone();
        let sealed = blocking(&self.store, move |s| s.sync_seal_own(&id, &folio_cloud_proto::seal::pack(&content)?)).await?;
        let sealed = ctx.seal(Kind::Attachment, keys, 0, e.file.as_bytes().to_vec(), sealed).await?;
        ctx.t.put_blob(self.id, &e.file, sealed).await?;
        blocking(&self.store, move |s| s.sync_events_sent(&e)).await
    }

    /// The ids a page's vectors may have on the server, the newest epoch first.
    fn index_ids(&self, p: &folio_store::IndexPage) -> Vec<String> {
        self.keyring.values().rev().map(|k| k.blob_id(&p.digest)).collect()
    }

    /// Quill's vectors: ask for those of the pages that have none here, so that a new device does not make them all
    /// again, and send those of the pages that stopped changing (`quill_share.rs` in the store). For a while each time
    /// ([`BLOB_TURN`]). What fails only means that this device makes its own. `Err`: the connection.
    async fn quill_index<T: Transport>(&mut self, ctx: &Ctx<'_, T>, writes: bool) -> Result<()> {
        if ctx.server_minor < wire::MINOR_INDEX || self.index_at.is_some_and(|t| Instant::now() < t) {
            return Ok(());
        }
        let started = Instant::now();
        // The pages still coming are asked for when they are all here.
        let (ask, busy) = blocking(&self.store, |s| Ok((s.sync_index_ask(64)?, s.sync_index_busy()?))).await?;
        let waiting = !self.caught_up || busy || !ask.is_empty();
        if waiting && self.index_hold.is_none_or(|t| t.elapsed() > Duration::from_millis(folio_store::INDEX_HOLD_MS as u64 / 2)) {
            blocking(&self.store, |s| s.sync_index_hold(folio_log::now_ms() + folio_store::INDEX_HOLD_MS)).await?;
            self.index_hold = Some(Instant::now());
        }
        if !self.caught_up || (busy && ask.is_empty()) {
            self.index_at = Some(started + ctx.cfg.maintenance_every);
            return Ok(());
        }
        let (mut asked, mut took) = (0usize, 0usize);
        for p in &ask {
            if started.elapsed() >= BLOB_TURN {
                break;
            }
            let content = self.fetch_index(ctx, p).await?;
            let p = p.clone();
            let ok = blocking(&self.store, move |s| match s.sync_index_asked(&p, content.as_deref()) {
                Ok(ok) => Ok(ok),
                Err(e) => {
                    folio_log::warn("sync: vectors of a page refused", &[("error", folio_log::err(&e))]);
                    s.sync_index_asked(&p, None)
                }
            })
            .await?;
            asked += 1;
            took += usize::from(ok);
        }
        if asked > 0 {
            folio_log::debug("sync: vectors asked for", &[("pages", asked.into()), ("there", took.into()), ("ms", folio_log::since(started))]);
            // The rest right away.
            self.index_at = None;
            return Ok(());
        }
        if self.index_hold.take().is_some() {
            blocking(&self.store, |s| s.sync_index_hold(0)).await?;
        }
        self.index_at = Some(started + ctx.cfg.index_every);
        if !writes || self.index_send_at.is_some_and(|t| Instant::now() < t) {
            return Ok(());
        }
        let quiet = ctx.cfg.index_quiet.as_millis() as i64;
        let send = blocking(&self.store, move |s| s.sync_index_send(folio_log::now_ms(), quiet, 64)).await?;
        let (mut sent, mut bytes) = (0usize, 0usize);
        for p in send {
            if started.elapsed() >= BLOB_TURN {
                self.index_at = None;
                break;
            }
            match self.send_index(ctx, &p).await {
                Ok(n) => {
                    sent += usize::from(n > 0);
                    bytes += n;
                }
                Err(e) if of_connection(&e) => return Err(e),
                Err(e) => {
                    // No space, say: it can be made again, so it is not worth telling anyone.
                    folio_log::warn("sync: vectors of a page not sent", &[("error", folio_log::err(&e))]);
                    self.index_send_at = Some(Instant::now() + ctx.cfg.retry_refused * 20);
                    break;
                }
            }
        }
        if sent > 0 {
            folio_log::debug("sync: vectors sent", &[("pages", sent.into()), ("bytes", bytes.into()), ("ms", folio_log::since(started))]);
        }
        Ok(())
    }

    async fn fetch_index<T: Transport>(&mut self, ctx: &Ctx<'_, T>, p: &folio_store::IndexPage) -> Result<Option<Vec<u8>>> {
        for id in self.index_ids(p) {
            let sealed = match ctx.t.get_blob(self.id, &id).await {
                Ok(Some(b)) => b,
                Ok(None) => continue,
                Err(e) if of_connection(&e) => return Err(e),
                Err(e) => {
                    folio_log::warn("sync: vectors not downloaded", &[("error", folio_log::err(&e))]);
                    continue;
                }
            };
            match self.check_and_open(ctx, &sealed, Kind::Index, None, MAX_BLOB_PLAIN).await? {
                Ok(Opened::Plain { plain, .. }) => return Ok(Some(plain)),
                Ok(Opened::Own) => {}
                Err(reason) => folio_log::warn("sync: vectors refused", &[("reason", folio_log::text(reason))]),
            }
        }
        Ok(None)
    }

    /// Bytes sent; 0: the page changed meanwhile.
    async fn send_index<T: Transport>(&mut self, ctx: &Ctx<'_, T>, p: &folio_store::IndexPage) -> Result<usize> {
        let Some(keys) = self.current_keys() else { return Ok(0) };
        let q = p.clone();
        let Some(plain) = blocking(&self.store, move |s| s.sync_index_content(&q)).await? else { return Ok(0) };
        let id = keys.blob_id(&p.digest);
        let sealed = ctx.seal(Kind::Index, keys, 0, id.as_bytes().to_vec(), plain).await?;
        let n = sealed.len();
        ctx.t.put_blob(self.id, &id, sealed).await?;
        let q = p.clone();
        blocking(&self.store, move |s| s.sync_index_sent(&q)).await?;
        Ok(n)
    }

    /// Fetch attachments the blocks point at and this device does not have.
    async fn download_attachments<T: Transport>(&mut self, ctx: &Ctx<'_, T>) -> Result<()> {
        let mut untold = 0;
        let r = self.download_missing(ctx, &mut untold).await;
        if untold > 0 {
            ctx.emit(SyncEvent::Attachments { notebook: self.id });
        }
        r
    }

    /// `untold`: how many were stored since the last [`SyncEvent::Attachments`] (one a second while many come).
    async fn download_missing<T: Transport>(&mut self, ctx: &Ctx<'_, T>, untold: &mut usize) -> Result<()> {
        let mut told: Option<Instant> = None;
        if self.fetch.is_none() {
            let todo = blocking(&self.store, |s| {
                let mut v = VecDeque::new();
                for h in attachments(s)? {
                    if s.attachment_info(h.trim_start_matches(OWN))?.is_none() {
                        v.push_back(h);
                    }
                }
                Ok(v)
            })
            .await?;
            // What arrives from now on is looked for the next time.
            self.want_blobs = false;
            self.fetch = Some(Fetch { todo, ..Default::default() });
        }
        let started = Instant::now();
        while let Some(h) = self.fetch.as_ref().and_then(|f| f.todo.front().cloned()) {
            if started.elapsed() >= BLOB_TURN {
                return Ok(());
            }
            let f = self.fetch.as_mut().expect("under way");
            if let Some(big) = f.big.take() {
                let next = self.fetch_part(ctx, &h, big).await?;
                let f = self.fetch.as_mut().expect("under way");
                match next {
                    Next::More(big) => f.big = Some(big),
                    Next::Done(stored) => {
                        f.todo.pop_front();
                        *untold += usize::from(stored);
                    }
                    Next::Later => {
                        f.still = true;
                        f.todo.pop_front();
                    }
                }
                continue;
            }
            f.todo.pop_front();
            let own = h.starts_with(OWN);
            let Some(sha) = sha256_of_hex(h.trim_start_matches(OWN)) else { continue };
            // Uploaded under the key of some epoch: newest first.
            let ids: Vec<String> = if own {
                self.own_id(h.trim_start_matches(OWN)).await?.into_iter().collect()
            } else {
                self.keyring.values().rev().map(|k| k.blob_id(&sha)).collect()
            };
            let own_id = ids.first().filter(|_| own).cloned();
            let mut found = None;
            let mut under = String::new();
            for blob in ids {
                match ctx.t.get_blob(self.id, &blob).await {
                    Ok(Some(b)) => {
                        found = Some(b);
                        under = blob;
                        break;
                    }
                    Ok(None) => {}
                    Err(e) if of_connection(&e) => return Err(e),
                    Err(e) => folio_log::warn("sync: attachment not downloaded", &[("error", folio_log::err(&e))]),
                }
            }
            let Some(sealed) = found else {
                if let Some(f) = &mut self.fetch {
                    f.still = true;
                }
                continue;
            };
            let plain = match self.check_and_open(ctx, &sealed, Kind::Attachment, None, MAX_BLOB_PLAIN).await? {
                Ok(Opened::Plain { plain, .. }) => plain,
                Ok(Opened::Own) => continue,
                Err(reason) => {
                    folio_log::warn("sync: attachment refused", &[("reason", folio_log::text(reason))]);
                    continue;
                }
            };
            let plain = match own_id {
                Some(id) => match blocking(&self.store, move |s| s.sync_open_own(&id, &plain)).await? {
                    Some(p) => p.to_vec(),
                    None => {
                        folio_log::warn("sync: a picture of a conversation does not open", &[]);
                        continue;
                    }
                },
                None => plain,
            };
            let Decoded { name, mime, content, parts } = match decode_attachment(&plain) {
                Ok(d) => d,
                Err(e) => {
                    folio_log::warn("sync: attachment refused", &[("error", folio_log::err(&e))]);
                    continue;
                }
            };
            if let (Some(parts), false) = (parts, own) {
                let f = self.fetch.as_mut().expect("under way");
                f.big = Some(Big { blob: under, name, mime, parts, next: 0 });
                f.todo.push_front(h);
                continue;
            }
            if sha2::Sha256::digest(content).as_slice() != sha {
                folio_log::warn("sync: attachment content does not match its hash", &[]);
                continue;
            }
            let content = content.to_vec();
            let n = content.len();
            blocking(&self.store, move |s| s.sync_put_attachment(&content, name.as_deref(), mime.as_deref())).await?;
            self.is_there(&h).await?;
            folio_log::debug("sync: attachment downloaded", &[("bytes", n.into())]);
            *untold += 1;
            if told.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
                told = Some(Instant::now());
                *untold = 0;
                ctx.emit(SyncEvent::Attachments { notebook: self.id });
            }
        }
        let f = self.fetch.take().unwrap_or_default();
        if f.still {
            self.look_later(ctx);
        } else {
            self.want_wait = Duration::ZERO;
            self.want_again = None;
        }
        Ok(())
    }

    /// This attachment came from the server: it is not sent, unless everything is being sealed again.
    async fn is_there(&mut self, h: &str) -> Result<()> {
        if self.reseal.is_some() {
            self.swept = false;
            if let Some(s) = &mut self.sweep {
                s.again = true;
            }
            return Ok(());
        }
        let key = format!("{KV_BLOB_UP}{h}");
        blocking(&self.store, move |s| s.kv_set(&key, b"1")).await
    }

    /// Not there yet, and maybe never: ask for them less and less often, until something new arrives.
    fn look_later<T>(&mut self, ctx: &Ctx<'_, T>) {
        self.want_wait = if self.want_wait.is_zero() { ctx.cfg.maintenance_every } else { (self.want_wait * 2).min(ctx.cfg.maintenance_every * 60) };
        self.want_again = Some(Instant::now() + self.want_wait);
    }

    /// The next part of a big attachment, or, with all of them here, the attachment.
    async fn fetch_part<T: Transport>(&mut self, ctx: &Ctx<'_, T>, h: &str, mut big: Big) -> Result<Next> {
        let (hash, n) = (h.to_string(), big.next);
        if n < big.parts.count() {
            let has = blocking(&self.store, move |s| s.sync_has_part(&hash, n)).await?;
            if !has {
                let id = keys::blob_part(&big.blob, n);
                let Some(sealed) = ctx.t.get_blob(self.id, &id).await? else {
                    folio_log::warn("sync: a part of an attachment is missing", &[("part", (n as i64).into())]);
                    return Ok(Next::Later);
                };
                let plain = match self.check_and_open(ctx, &sealed, Kind::Attachment, None, MAX_BLOB_PLAIN).await? {
                    Ok(Opened::Plain { plain, .. }) if plain.len() == big.parts.len(n) => plain,
                    Ok(_) => return Ok(Next::Done(false)),
                    Err(reason) => {
                        folio_log::warn("sync: attachment refused", &[("reason", folio_log::text(reason))]);
                        return Ok(Next::Done(false));
                    }
                };
                let hash = h.to_string();
                blocking(&self.store, move |s| s.sync_put_part(&hash, n, &plain)).await?;
            }
            big.next += 1;
            return Ok(Next::More(big));
        }
        let ok = blocking(&self.store, move |s| s.sync_join_parts(&hash, big.parts.count(), big.name.as_deref(), big.mime.as_deref())).await?;
        if !ok {
            folio_log::warn("sync: attachment content does not match its hash", &[]);
            return Ok(Next::Done(false));
        }
        self.is_there(h).await?;
        folio_log::debug("sync: attachment downloaded", &[("bytes", big.parts.size.into())]);
        Ok(Next::Done(true))
    }

    /// Fetch the attachments missing here, and push the next batch if one is due.
    async fn maybe_push<T: Transport>(&mut self, ctx: &Ctx<'_, T>, tx: &mpsc::Sender<ClientMsg>, limits: &Limits) -> Result<()> {
        if !self.subscribed {
            return Ok(());
        }
        if let Some(b) = self.blocked_until {
            if Instant::now() < b {
                return Ok(());
            }
            self.blocked_until = None;
            if self.trouble.as_ref().is_some_and(|t| t.step == Step::Roster) && !self.update_roster(ctx).await? {
                return Ok(());
            }
        }
        if let Some(f) = &mut self.in_flight {
            if !f.sent {
                ctx.send(tx, ClientMsg::Push { notebook: self.id, batch: f.sealed.clone() }).await?;
                f.sent = true;
            }
            return Ok(());
        }
        if self.conflicts > 0 {
            // One settled here is no longer counted (what arrives is counted as it is applied).
            self.conflicts = blocking(&self.store, |s| Ok(s.crdt_conflicts()?.len())).await?;
        }
        let writes = self.may_write(ctx.account);
        if self.last_maint.is_none_or(|t| t.elapsed() >= ctx.cfg.maintenance_every) {
            self.last_maint = Some(Instant::now());
            if writes {
                blocking(&self.store, |s| s.sync_build_missing()).await?;
            }
            let recordings = blocking(&self.store, |s| s.sync_meeting_audio()).await?;
            if self.recordings.replace(recordings).is_some_and(|was| was != recordings) {
                // «Subir el audio de las reuniones» changed: look over what there is to send and to fetch.
                (self.sweep, self.swept) = (None, false);
                (self.fetch, self.want_blobs) = (None, true);
            }
            if self.want_blobs || self.want_again.is_some_and(|t| Instant::now() >= t) {
                self.fetch_due = true;
            }
        }
        // Fetching goes on with every tick once it began: a while each time, as sending does.
        if self.fetch.is_some() || std::mem::take(&mut self.fetch_due) {
            if let Err(e) = self.download_attachments(ctx).await {
                self.fetch = None;
                if e.is::<Interrupted>() {
                    self.want_blobs = true;
                    return Err(e);
                }
                self.look_later(ctx);
                folio_log::warn("sync: attachment download failed", &[("error", folio_log::err(&e))]);
            }
        }
        self.calendars(ctx, writes).await?;
        self.quill_index(ctx, writes).await?;
        self.list_versions(ctx).await?;
        // A reader's device takes the attachments (above) and sends only what its person says.
        if !writes {
            return self.push_talk(ctx, tx, limits).await;
        }
        let sweep = self.sweep.is_some() || self.blob_retry.map_or(!self.swept, |t| Instant::now() >= t);
        if sweep {
            self.upload_attachments(ctx).await?;
        }
        let p = blocking(&self.store, |s| s.sync_outbox_pending()).await?;
        self.pending = p.entries;
        if p.entries == 0 {
            self.went_well(Step::Push);
            if let (Some(step), true) = (self.reseal, self.caught_up) {
                return self.reseal_step(ctx, step).await;
            }
            if self.caught_up && self.sweep.is_none() && self.swept {
                self.tell_used(ctx).await?;
                self.send_versions(ctx).await?;
            }
            return Ok(());
        }
        if let Some(o) = p.oldest_ms {
            if folio_log::now_ms() - o < ctx.cfg.batch_delay.as_millis() as i64 {
                return Ok(());
            }
        }
        if !sweep && self.blob_retry.is_none() {
            self.upload_attachments(ctx).await?;
        }
        let max = ctx.cfg.max_change_bytes.min((limits.max_batch_bytes / 2) as usize).max(1);
        let Some(b) = blocking(&self.store, move |s| s.sync_outbox_batch(max)).await? else { return Ok(()) };
        let Some(keys) = self.current_keys() else { return Ok(()) };
        let counter = ctx.device.next_counter()?;
        let sealed = ctx.seal(Kind::Batch, keys, counter, Vec::new(), b.envelope).await?;
        if sealed.len() as u64 > limits.max_batch_bytes {
            // One operation this big (the store cuts everything else, see `crdt/sync.rs`).
            self.fail(Step::Push, SyncProblem::TooLarge { max: limits.max_batch_bytes }, format!("a change of {} bytes is larger than the server's batch limit", sealed.len()));
            self.blocked_until = Some(Instant::now() + Duration::from_secs(60));
            return Ok(());
        }
        if let Some(s) = &mut self.sweep {
            s.again = true;
        } else if b.upto_seq > self.swept_seq {
            // Written while the others were being sent: its attachments are still to be looked for.
            self.swept = false;
        }
        ctx.send(tx, ClientMsg::Push { notebook: self.id, batch: sealed.clone() }).await?;
        folio_log::debug("sync: batch pushed", &[("entries", b.entries.into()), ("bytes", sealed.len().into()), ("counter", (counter as i64).into()), ("part", b.part.is_some().into())]);
        self.in_flight = Some(InFlight { counter, upto_seq: b.upto_seq, part: b.part, talk: false, sealed, sent: true });
        Ok(())
    }

    async fn push_talk<T: Transport>(&mut self, ctx: &Ctx<'_, T>, tx: &mpsc::Sender<ClientMsg>, limits: &Limits) -> Result<()> {
        let member = self.verified.as_ref().is_some_and(|v| v.roster.member(&ctx.account).is_some_and(|m| m.role_now(&v.roster).is_some()));
        if ctx.server_minor < wire::MINOR_TALK || !member {
            return Ok(());
        }
        let Some((env, upto_seq)) = blocking(&self.store, |s| s.talk_out(TALK_PART)).await? else {
            self.went_well(Step::Push);
            return Ok(());
        };
        let Some(keys) = self.current_keys() else { return Ok(()) };
        let counter = ctx.device.next_counter()?;
        let sealed = ctx.seal(Kind::Talk, keys, counter, Vec::new(), env).await?;
        if sealed.len() as u64 > limits.max_batch_bytes {
            return Ok(());
        }
        ctx.send(tx, ClientMsg::Push { notebook: self.id, batch: sealed.clone() }).await?;
        folio_log::debug("sync: talk pushed", &[("bytes", sealed.len().into())]);
        self.in_flight = Some(InFlight { counter, upto_seq, part: None, talk: true, sealed, sent: true });
        Ok(())
    }

    /// [`Nb::maybe_push`]; what fails here only stops this notebook's sending for a while. `Err`: the connection.
    async fn push_or_wait<T: Transport>(&mut self, ctx: &Ctx<'_, T>, tx: &mpsc::Sender<ClientMsg>, limits: &Limits) -> Result<()> {
        let mut r = self.maybe_push(ctx, tx, limits).await;
        if r.is_ok() {
            r = self.persist().await;
        }
        match r {
            Err(e) if !of_connection(&e) => {
                self.push_failed(ctx, e);
                Ok(())
            }
            r => {
                self.looked |= r.is_ok() && self.subscribed;
                r
            }
        }
    }

    /// Nothing of it is under way.
    fn at_rest(&self) -> bool {
        self.looked && !self.dirty && self.pending == 0 && self.in_flight.is_none() && self.sweep.is_none() && self.fetch.is_none() && self.index_hold.is_none() && self.reseal.is_none()
    }

    fn push_failed<T>(&mut self, ctx: &Ctx<'_, T>, e: anyhow::Error) {
        folio_log::warn("sync: could not send", &[("notebook", folio_log::text(self.id.to_string())), ("error", folio_log::err(&e))]);
        self.fail(Step::Push, SyncProblem::of(&e), format!("{e:#}"));
        self.blocked_until = Some(Instant::now() + ctx.cfg.retry_refused);
    }

    fn status(&self, account: Uuid) -> NotebookStatus {
        let trouble = self.trouble.as_ref().or(self.blob_trouble.as_ref());
        let role = self.verified.as_ref().filter(|_| !self.gone()).and_then(|v| v.roster.member(&account).and_then(|m| m.role_now(&v.roster)));
        NotebookStatus {
            cursor: self.cursor,
            // (a reader's own settings stay here: nothing of theirs is on its way)
            pending_changes: if role == Some(Role::Reader) { 0 } else { self.pending.max(usize::from(self.in_flight.is_some())) + self.sweep.as_ref().map_or(0, |s| s.todo.len()) },
            caught_up: self.caught_up && self.looked,
            conflicts: self.conflicts,
            error: trouble.map(|t| t.text.clone()),
            problem: trouble.map(|t| t.problem.clone()),
            role,
            members: self.verified.as_ref().filter(|_| !self.gone()).map_or(0, |v| v.roster.current_members().count()),
        }
    }
}

struct Core<T: Transport> {
    t: Arc<Gate<T>>,
    /// Urgent commands not handled yet ([`Engine::send`] counts them).
    urgent: Arc<watch::Sender<u32>>,
    device: Arc<Device>,
    cfg: EngineConfig,
    nbs: Vec<Nb>,
    /// Attaches of a notebook up to this ticket come too late.
    released: HashMap<Uuid, Ticket>,
    limits: Option<Limits>,
    online: bool,
    /// [`Engine::set_open`], once it was called.
    open: Option<Option<Uuid>>,
    connected: bool,
    /// The last connection got as far as the server's welcome.
    welcomed: bool,
    offline_since: Option<i64>,
    error: Option<String>,
    /// What `error` is.
    problem: SyncProblem,
    /// `error` is the server's answer, not the lack of one.
    refused: bool,
    status_tx: watch::Sender<SyncStatus>,
    events: broadcast::Sender<SyncEvent>,
    stopping: bool,
    /// The connected server's protocol minor.
    server_minor: u16,
    /// The server refused the session: nothing more is tried.
    ended: bool,
    /// This device was seen in the account's signed list.
    listed: bool,
    /// Sent with [`Engine::post`] on this connection, by notebook and counter, and not answered yet.
    posts: HashMap<(Uuid, u64), oneshot::Sender<Result<u64>>>,
}

fn jitter(d: Duration) -> Duration {
    let mut b = [0u8; 2];
    let _ = getrandom::fill(&mut b);
    let f = 0.5 + (u16::from_le_bytes(b) as f64 / u16::MAX as f64);
    d.mul_f64(f)
}

impl<T: Transport> Core<T> {
    async fn run(mut self, mut cmds: mpsc::UnboundedReceiver<Cmd>) {
        let mut backoff = self.cfg.backoff_min;
        loop {
            if self.stopping {
                break;
            }
            if !self.online || self.ended {
                self.publish();
                match cmds.recv().await {
                    Some(c) => self.command(c, None).await,
                    None => break,
                }
                continue;
            }
            self.welcomed = false;
            let r = self.serve(&mut cmds).await;
            let refused = r.as_ref().is_err_and(|e| e.is::<Refused>());
            if self.welcomed && !refused {
                backoff = self.cfg.backoff_min;
            }
            match r {
                Ok(()) => {}
                Err(e) if session_over(&e) => {
                    folio_log::warn("sync: the server ended this device's session", &[("error", folio_log::err(&e))]);
                    self.ended = true;
                    let _ = self.events.send(SyncEvent::SessionEnded);
                }
                Err(e) => {
                    folio_log::info("sync: connection lost", &[("error", folio_log::err(&e))]);
                    self.error = Some(e.to_string());
                    self.problem = e.downcast_ref::<Refused>().map_or_else(|| SyncProblem::of(&e), |r| r.1.clone());
                    self.refused = refused;
                }
            }
            self.connected = false;
            self.posts.clear();
            let ctx = Ctx { t: &*self.t, device: &self.device, account: self.cfg.account, cfg: &self.cfg, events: Some(&self.events), got: None, server_minor: self.server_minor };
            for nb in &mut self.nbs {
                nb.lose_presence(&ctx);
                nb.subscribed = false;
                nb.caught_up = false;
                nb.blob_retry = nb.blob_retry.map(|_| Instant::now());
                if nb.sweep.take().is_some() {
                    nb.swept = false;
                }
                if let Some(f) = &mut nb.in_flight {
                    f.sent = false;
                }
            }
            if self.offline_since.is_none() {
                self.offline_since = Some(folio_log::now_ms());
            }
            self.publish();
            if self.stopping || !self.online || self.ended {
                continue;
            }
            let wait = jitter(backoff);
            backoff = (backoff * 2).min(self.cfg.backoff_max);
            let sleep = rt::sleep(wait);
            tokio::pin!(sleep);
            loop {
                tokio::select! {
                    _ = &mut sleep => break,
                    c = cmds.recv() => match c {
                        Some(c) => self.command(c, None).await,
                        None => { self.stopping = true; break; }
                    },
                }
                if self.stopping || !self.online {
                    break;
                }
            }
        }
        for nb in &mut self.nbs {
            let _ = nb.persist().await;
        }
        // Everything is let go of before the channel, which is what `Engine::shutdown` waits for.
        drop(self);
        drop(cmds);
    }

    fn ctx(&self) -> Ctx<'_, Gate<T>> {
        Ctx { t: &*self.t, device: &self.device, account: self.cfg.account, cfg: &self.cfg, events: Some(&self.events), got: None, server_minor: self.server_minor }
    }

    /// Handle the urgent commands waiting, if any, and those before them.
    async fn settle(&mut self, cmds: &mut mpsc::UnboundedReceiver<Cmd>, tx: Option<&mpsc::Sender<ClientMsg>>) {
        while !self.stopping && *self.urgent.borrow() > 0 {
            match cmds.recv().await {
                Some(c) => self.command(c, tx).await,
                None => self.stopping = true,
            }
        }
    }

    async fn command(&mut self, c: Cmd, tx: Option<&mpsc::Sender<ClientMsg>>) {
        let urgent = c.urgent();
        match c {
            Cmd::Attach(ns, ticket, reply) => {
                let r = self.attach(ns, ticket, tx).await;
                let _ = reply.send(r);
            }
            Cmd::Detach { notebook, ticket, only, done } => {
                let r = self.released.entry(notebook).or_insert(ticket);
                *r = (*r).max(ticket);
                if let Some(i) = self.nbs.iter().position(|n| n.id == notebook && (!only || n.ticket == ticket)) {
                    let mut nb = self.nbs.remove(i);
                    if let Some(tx) = tx.filter(|_| self.server_minor >= wire::MINOR_UNSUBSCRIBE) {
                        // An older server, or one not listening, goes on sending; what comes for it is ignored.
                        let _ = tx.try_send(ClientMsg::Unsubscribe { notebooks: vec![notebook] });
                    }
                    if let Err(e) = nb.persist().await {
                        folio_log::warn("sync: could not write the cursor of a notebook being closed", &[("error", folio_log::err(&e))]);
                    }
                    drop(nb);
                    self.publish();
                }
                let _ = done.send(());
            }
            Cmd::Nudge => self.nbs.iter_mut().for_each(|n| n.looked_at = None),
            Cmd::SetOpen(id) => self.open = Some(id),
            Cmd::Here(id, here) => {
                if let Some(nb) = self.nbs.iter_mut().find(|n| n.id == id) {
                    nb.present.set(here);
                }
            }
            Cmd::Refresh => self.nbs.iter_mut().for_each(|n| {
                n.versions.ask_again();
                (n.used_check, n.used_now) = (None, true);
                n.looked_at = None;
            }),
            Cmd::Version { notebook, version, reply } => {
                let ctx = Ctx { t: &*self.t, device: &self.device, account: self.cfg.account, cfg: &self.cfg, events: Some(&self.events), got: None, server_minor: self.server_minor };
                let r = match self.nbs.iter_mut().find(|n| n.id == notebook) {
                    Some(nb) if self.connected => nb.fetch_version(&ctx, version).await,
                    _ => Err(Unreachable("not connected".into()).into()),
                };
                let _ = reply.send(r);
            }
            Cmd::Post { notebook, counter, batch, reply } => match tx.filter(|_| self.connected) {
                Some(_) if self.nbs.iter().any(|n| n.id == notebook) => {
                    let _ = reply.send(Err(anyhow!("the notebook is attached")));
                }
                Some(tx) => {
                    if tx.try_send(ClientMsg::Push { notebook, batch }).is_ok() {
                        self.posts.insert((notebook, counter), reply);
                    }
                }
                None => {
                    let _ = reply.send(Err(Unreachable("not connected".into()).into()));
                }
            },
            Cmd::SetOnline(o) => self.online = o,
            Cmd::Stop => self.stopping = true,
        }
        if urgent {
            self.urgent.send_modify(|n| *n = n.saturating_sub(1));
        }
    }

    async fn attach(&mut self, ns: NotebookSync, ticket: Ticket, tx: Option<&mpsc::Sender<ClientMsg>>) -> Result<()> {
        let id = ns.notebook;
        if self.released.get(&id).is_some_and(|r| *r >= ticket) {
            bail!("the notebook was let go of before it was attached");
        }
        let old = self.nbs.iter().position(|n| n.id == id);
        if let Some(old) = old.map(|i| &mut self.nbs[i]) {
            if old.ticket >= ticket {
                bail!("the notebook was attached again meanwhile");
            }
            old.persist().await?;
        }
        let mut nb = Nb::load(ns, false).await?;
        nb.ticket = ticket;
        if let Some(i) = old {
            // It holds a store opened before this one.
            self.nbs.remove(i);
            folio_log::info("sync: notebook attached again; the earlier store is let go of", &[("notebook", folio_log::text(id.to_string()))]);
        }
        if let Some(tx) = tx {
            // It is attached whatever happens: its status says what is wrong. If it could not subscribe now
            // (no connection after all, someone waiting), `push_all` does.
            let ctx = self.ctx();
            if matches!(nb.update_roster(&ctx).await, Ok(true)) && !nb.gone() {
                let _ = nb.subscribe(&ctx, tx).await;
            }
        }
        self.nbs.push(nb);
        self.publish();
        Ok(())
    }

    /// Before saying hello: this device in the account's list, and every notebook's roster read. Returns the
    /// notebooks to subscribe to.
    async fn prepare(&mut self) -> Result<Vec<(Ticket, Sub)>> {
        let ctx = Ctx { t: &*self.t, device: &self.device, account: self.cfg.account, cfg: &self.cfg, events: Some(&self.events), got: None, server_minor: self.server_minor };
        if let (false, Some(k)) = (self.listed, &self.cfg.keeper) {
            match ctx.unless_interrupted(k.ensure_listed()).await {
                Ok(()) => self.listed = true,
                Err(e) if session_over(&e) || e.is::<Interrupted>() => return Err(e),
                Err(e) => folio_log::warn("sync: could not check the account's device list", &[("error", folio_log::err(&e))]),
            }
        }
        let mut subs = Vec::new();
        for nb in self.nbs.iter_mut().filter(|n| !n.deleted()) {
            if nb.update_roster(&ctx).await? && !nb.gone() {
                subs.push((nb.ticket, Sub { notebook: nb.id, cursor: nb.cursor }));
            }
        }
        Ok(subs)
    }

    fn over(&self) -> bool {
        self.stopping || !self.online
    }

    /// One connection, until it drops (`Err`), the engine stops or goes offline (`Ok`).
    async fn serve(&mut self, cmds: &mut mpsc::UnboundedReceiver<Cmd>) -> Result<()> {
        self.publish();
        let t = self.t.clone();
        let connecting = t.connect();
        tokio::pin!(connecting);
        let Channels { tx, mut rx } = loop {
            tokio::select! {
                c = &mut connecting => break c?,
                // Attaching must not wait for a server that does not answer.
                c = cmds.recv() => match c {
                    Some(c) => self.command(c, None).await,
                    None => self.stopping = true,
                },
            }
            if self.over() {
                return Ok(());
            }
            self.publish();
        };
        let subs = loop {
            self.settle(cmds, None).await;
            if self.over() {
                return Ok(());
            }
            match self.prepare().await {
                Err(e) if e.is::<Interrupted>() => {}
                r => break r?,
            }
        };
        let hello = ClientMsg::Hello { minor: wire::PROTO_MINOR, device: self.device.id(), session: self.cfg.session.clone(), subs: subs.iter().map(|(_, s)| s.clone()).collect() };
        tx.try_send(hello).map_err(|_| Closed)?;
        let late = rt::sleep(Duration::from_secs(15));
        tokio::pin!(late);
        let welcome = loop {
            tokio::select! {
                m = rx.recv() => break m,
                _ = &mut late => bail!("no welcome from the server"),
                c = cmds.recv() => match c {
                    Some(c) => self.command(c, None).await,
                    None => self.stopping = true,
                },
            }
            if self.over() {
                return Ok(());
            }
        };
        match welcome {
            Some(ServerMsg::Welcome { limits, minor, .. }) => {
                self.limits = Some(limits);
                self.server_minor = minor;
            }
            Some(ServerMsg::Error { code: wire::ErrorCode::Unauthorized, .. }) => return Err(SessionOver.into()),
            Some(ServerMsg::Error { code, message }) => return Err(Refused(format!("server refused the connection: {code:?}: {message}"), SyncProblem::of_code(&code)).into()),
            Some(_) => bail!("the server did not start with welcome"),
            None => bail!("connection closed before welcome"),
        }
        self.welcomed = true;
        if self.server_minor >= wire::MINOR_SHARE {
            // What changed while there was no connection.
            let _ = self.events.send(SyncEvent::InvitesChanged);
        }
        if self.server_minor >= wire::MINOR_SETTINGS {
            let _ = self.events.send(SyncEvent::SettingsChanged { rev: None });
        }
        self.connected = true;
        self.offline_since = None;
        self.error = None;
        self.refused = false;
        let mut left = Vec::new();
        for (ticket, s) in subs {
            match self.nbs.iter_mut().find(|n| n.id == s.notebook) {
                Some(nb) if nb.ticket == ticket => nb.subscribed = !nb.gone(),
                // Attached again meanwhile: `push_all` subscribes it.
                Some(_) => {}
                None => left.push(s.notebook),
            }
        }
        if !left.is_empty() && self.server_minor >= wire::MINOR_UNSUBSCRIBE {
            let _ = tx.try_send(ClientMsg::Unsubscribe { notebooks: left });
        }
        folio_log::info("sync: connected", &[("notebooks", self.nbs.len().into())]);
        self.publish();
        let mut tick = rt::interval(self.cfg.tick);
        tick.set_missed_tick_behavior(rt::MissedTickBehavior::Delay);
        // A message whose handling was interrupted: handled again after the commands.
        let mut held: Option<ServerMsg> = None;
        loop {
            self.settle(cmds, Some(&tx)).await;
            if self.over() {
                return Ok(());
            }
            let r = if let Some(m) = held.take() {
                let r = self.on_msg(&m, &tx).await;
                held = r.as_ref().is_err_and(|e| e.is::<Interrupted>()).then_some(m);
                r
            } else {
                tokio::select! {
                    m = rx.recv() => {
                        held = Some(m.ok_or(Closed)?);
                        continue;
                    }
                    c = cmds.recv() => {
                        match c {
                            Some(c) => self.command(c, Some(&tx)).await,
                            None => self.stopping = true,
                        }
                        if self.over() {
                            return Ok(());
                        }
                        self.push_all(&tx).await
                    }
                    _ = tick.tick() => self.push_all(&tx).await,
                }
            };
            match r {
                Err(e) if !e.is::<Interrupted>() => return Err(e),
                _ => {}
            }
            self.publish();
        }
    }

    async fn push_all(&mut self, tx: &mpsc::Sender<ClientMsg>) -> Result<()> {
        let limits = self.limits.clone().unwrap_or(Limits { max_batch_bytes: 4 << 20, max_snapshot_bytes: 512 << 20, max_blob_bytes: 64 << 20, batches_per_sec: 50, quota_bytes: u64::MAX });
        let ctx = Ctx { t: &*self.t, device: &self.device, account: self.cfg.account, cfg: &self.cfg, events: Some(&self.events), got: None, server_minor: self.server_minor };
        for nb in &mut self.nbs {
            if !nb.subscribed && !nb.gone() && nb.blocked_until.is_none_or(|t| Instant::now() >= t) && nb.update_roster(&ctx).await? {
                // Attached when the server could not be asked, refused, or held off.
                nb.subscribe(&ctx, tx).await?;
            }
            nb.say_presence(&ctx, tx).await?;
            let closed = self.open.is_some_and(|o| o != Some(nb.id));
            if closed && nb.at_rest() && nb.looked_at.is_some_and(|t| t.elapsed() < CLOSED_EVERY) {
                continue;
            }
            nb.looked_at = Some(Instant::now());
            nb.push_or_wait(&ctx, tx, &limits).await?;
        }
        Ok(())
    }

    /// Handle one message. Interrupted, it is handled again whole: every arm can be repeated.
    async fn on_msg(&mut self, m: &ServerMsg, tx: &mpsc::Sender<ClientMsg>) -> Result<()> {
        let answer = match m {
            ServerMsg::Ack { notebook, counter, seq } => Some((*notebook, *counter, Ok(*seq))),
            ServerMsg::Rejected { notebook, counter, reason } => Some((*notebook, *counter, Err(reason))),
            _ => None,
        };
        if let Some((notebook, counter, r)) = answer
            && let Some(reply) = self.posts.remove(&(notebook, counter))
        {
            let _ = reply.send(r.map_err(|reason| Rejected(reason.clone()).into()));
            return Ok(());
        }
        let ctx = Ctx { t: &*self.t, device: &self.device, account: self.cfg.account, cfg: &self.cfg, events: Some(&self.events), got: None, server_minor: self.server_minor };
        let find = |nbs: &[Nb], id: &Uuid| nbs.iter().position(|n| n.id == *id);
        let quiet = self.server_minor >= wire::MINOR_UNSUBSCRIBE;
        match m {
            ServerMsg::Batch { notebook, seq, batch } => {
                if let Some(i) = find(&self.nbs, notebook) {
                    let nb = &mut self.nbs[i];
                    if !nb.subscribed {
                        // Held off, or sent for an earlier subscription: it comes again from the cursor.
                        return Ok(());
                    }
                    if nb.hole_before(*seq) {
                        if nb.caught_up {
                            nb.subscribe(&ctx, tx).await?;
                        }
                        return Ok(());
                    }
                    let mut r = nb.apply_batch(&ctx, *seq, batch).await;
                    if r.is_ok() {
                        r = nb.persist().await;
                    }
                    if let Err(e) = r {
                        let step = if e.is::<RosterTrouble>() { Step::Roster } else { Step::Catchup };
                        nb.hold_off(&ctx, tx, quiet, step, e).await?;
                    }
                }
            }
            ServerMsg::Ack { notebook, counter, seq } => {
                if let Some(i) = find(&self.nbs, notebook) {
                    let nb = &mut self.nbs[i];
                    if let Some(f) = nb.in_flight.take_if(|f| f.counter == *counter) {
                        nb.mark_seen(*seq);
                        let (upto, part, talk) = (f.upto_seq, f.part, f.talk);
                        let r = blocking(&nb.store, move |s| match &part {
                            _ if talk => s.talk_out_acked(upto),
                            Some(p) => s.sync_outbox_part_acked(upto, p),
                            None => s.sync_outbox_acked(upto).map(|_| ()),
                        })
                        .await;
                        if let Err(e) = r {
                            // Still in the outbox: sent again, and skipped by whoever has it.
                            nb.push_failed(&ctx, e);
                            return Ok(());
                        }
                        nb.went_well(Step::Push);
                        let limits = self.limits.clone().expect("welcome came first");
                        nb.push_or_wait(&ctx, tx, &limits).await?;
                    }
                }
            }
            ServerMsg::Rejected { notebook, counter, reason } => {
                if let Some(i) = find(&self.nbs, notebook) {
                    let nb = &mut self.nbs[i];
                    if !nb.in_flight.as_ref().is_some_and(|f| f.counter == *counter) {
                        return Ok(());
                    }
                    folio_log::warn("sync: push refused", &[("notebook", folio_log::text(notebook.to_string())), ("reason", folio_log::text(reason.to_string()))]);
                    let now = Instant::now();
                    match reason {
                        Reject::RateLimited { retry_after_ms } => {
                            nb.blocked_until = Some(now + Duration::from_millis(*retry_after_ms));
                            if let Some(f) = &mut nb.in_flight {
                                f.sent = false;
                            }
                        }
                        Reject::CounterReplay { last } => {
                            // The server saw higher counters from this device (a restored device file).
                            self.device.skip_past(*last)?;
                            nb.in_flight = None;
                        }
                        Reject::WrongEpoch { .. } => {
                            // The keys moved on: the changes stay in the outbox and go out again
                            // sealed with the new epoch's key.
                            nb.update_roster(&ctx).await?;
                            nb.in_flight = None;
                        }
                        _ => {
                            nb.fail(Step::Push, SyncProblem::of_reject(reason), reason.to_string());
                            nb.blocked_until = Some(now + self.cfg.retry_refused);
                            if let Some(f) = &mut nb.in_flight {
                                f.sent = false;
                            }
                        }
                    }
                }
            }
            ServerMsg::CaughtUp { notebook, seq } => {
                if let Some(i) = find(&self.nbs, notebook) {
                    let nb = &mut self.nbs[i];
                    if !nb.subscribed {
                        return Ok(());
                    }
                    if nb.cursor < *seq {
                        // Something before `seq` never came (or this is the end of an earlier subscription).
                        nb.holes += 1;
                        if nb.holes < HOLE_TRIES {
                            return nb.subscribe(&ctx, tx).await;
                        }
                        nb.holes = 0;
                        let e = anyhow!("the server does not send batch {} of {seq}", nb.cursor + 1);
                        return nb.hold_off(&ctx, tx, quiet, Step::Catchup, e).await;
                    }
                    nb.caught_up = true;
                    nb.went_well(Step::Catchup);
                }
            }
            ServerMsg::CursorTooOld { notebook, .. } => {
                if let Some(i) = find(&self.nbs, notebook) {
                    let nb = &mut self.nbs[i];
                    if !nb.subscribed {
                        return Ok(());
                    }
                    folio_log::info("sync: cursor older than the server's history; taking the snapshot", &[("notebook", folio_log::text(notebook.to_string())), ("cursor", (nb.cursor as i64).into())]);
                    let before = nb.cursor;
                    let mut r = match nb.resync_from_snapshot(&ctx).await {
                        Ok(true) if nb.cursor > before => Ok(()),
                        Ok(true) => Err(anyhow!("the server's snapshot does not reach what it deleted")),
                        Ok(false) => Err(anyhow!("the server has no snapshot to catch up from")),
                        Err(e) => Err(e),
                    };
                    if r.is_ok() {
                        r = nb.persist().await;
                    }
                    match r {
                        Ok(()) => nb.subscribe(&ctx, tx).await?,
                        Err(e) => nb.hold_off(&ctx, tx, quiet, Step::Catchup, e).await?,
                    }
                }
            }
            ServerMsg::NeedSnapshot { notebook, doc_key, .. } => {
                if doc_key == WHOLE_NOTEBOOK {
                    if let Some(i) = find(&self.nbs, notebook) {
                        let nb = &mut self.nbs[i];
                        if nb.may_write(self.cfg.account) {
                            if let Err(e) = nb.upload_snapshot(&ctx).await {
                                if e.is::<Interrupted>() {
                                    return Err(e);
                                }
                                folio_log::warn("sync: snapshot upload failed", &[("error", folio_log::err(&e))]);
                            }
                        }
                    }
                }
            }
            ServerMsg::MemberChanged { notebook } | ServerMsg::KeysChanged { notebook, .. } => {
                if let Some(i) = find(&self.nbs, notebook) {
                    let nb = &mut self.nbs[i];
                    if nb.update_roster(&ctx).await? {
                        nb.blocked_until = None;
                        if !nb.subscribed {
                            // A member again.
                            nb.subscribe(&ctx, tx).await?;
                        }
                    }
                }
            }
            ServerMsg::SubscribeRefused { notebook, reason } => {
                if let Some(i) = find(&self.nbs, notebook) {
                    folio_log::warn("sync: subscription refused", &[("notebook", folio_log::text(notebook.to_string())), ("reason", folio_log::text(reason.to_string()))]);
                    self.nbs[i].fail(Step::Roster, SyncProblem::of_reject(reason), reason.to_string());
                    self.nbs[i].subscribed = false;
                    self.nbs[i].blocked_until = Some(Instant::now() + self.cfg.retry_refused);
                }
            }
            ServerMsg::Ping { nonce } => {
                let _ = tx.try_send(ClientMsg::Pong { nonce: *nonce });
            }
            ServerMsg::LinkRequested(r) => ctx.emit(SyncEvent::LinkRequested(r.clone())),
            ServerMsg::LinkEnded { link } => ctx.emit(SyncEvent::LinkEnded { link: *link }),
            ServerMsg::PasskeysChanged => ctx.emit(SyncEvent::PasskeysChanged),
            ServerMsg::InvitesChanged => ctx.emit(SyncEvent::InvitesChanged),
            ServerMsg::SettingsChanged { rev } => ctx.emit(SyncEvent::SettingsChanged { rev: Some(*rev) }),
            ServerMsg::Error { code: wire::ErrorCode::Unauthorized, .. } => return Err(SessionOver.into()),
            ServerMsg::Error { code, message } => return Err(Refused(format!("server error {code:?}: {message}"), SyncProblem::of_code(code)).into()),
            ServerMsg::Welcome { .. } | ServerMsg::Pong { .. } => {}
            ServerMsg::Presence { notebook, from, sealed } => {
                if let Some(i) = find(&self.nbs, notebook) {
                    self.nbs[i].hear_presence(&ctx, *from, sealed).await?;
                }
            }
        }
        Ok(())
    }

    fn publish(&self) {
        let notebooks: BTreeMap<Uuid, NotebookStatus> = self.nbs.iter().map(|n| (n.id, n.status(self.cfg.account))).collect();
        let conflicts = notebooks.values().map(|n| n.conflicts).sum();
        let connected = self.connected;
        let of_notebooks = || notebooks.values().find_map(|n| Some(SyncState::Error { reason: n.error.clone()?, problem: n.problem.clone().unwrap_or(SyncProblem::Other) }));
        let state = if self.ended {
            SyncState::Error { reason: SessionOver.to_string(), problem: SyncProblem::SessionEnded }
        } else if !self.online || (!connected && self.offline_since.is_some() && !self.refused) {
            SyncState::Offline { since_ms: self.offline_since.unwrap_or_else(folio_log::now_ms) }
        } else if let Some(e) = of_notebooks().or_else(|| Some(SyncState::Error { reason: self.error.clone()?, problem: self.problem.clone() })) {
            e
        } else if notebooks.values().any(|n| n.pending_changes > 0) {
            SyncState::Uploading { changes: notebooks.values().map(|n| n.pending_changes).sum() }
        } else if connected && notebooks.values().all(|n| n.caught_up) {
            SyncState::UpToDate
        } else {
            SyncState::Connecting
        };
        let st = SyncStatus { state, conflicts, notebooks };
        self.status_tx.send_if_modified(|old| {
            if *old != st {
                *old = st;
                true
            } else {
                false
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::FileKeyStore;
    use crate::transport::MemoryHub;
    use folio_cloud_proto::account::{DeviceList, Identity, ListedDevice};
    use folio_cloud_proto::api::{CreateNotebook, EnvelopePut, PutRoster};
    use folio_cloud_proto::roster::NotebookKey;
    use folio_store::{StoreOptions, Synchronous};

    fn access(account: Uuid, id: &Identity) -> NotebookAccess {
        let x = X25519Pair::from_secret(id.x25519.secret()).unwrap();
        NotebookAccess { account, recipient: Arc::new(x), kind: Recipient::Identity, identity_ed25519: id.ed25519.public() }
    }

    fn device(dir: &std::path::Path) -> Arc<Device> {
        Arc::new(Device::load_or_create(Box::new(FileKeyStore::in_data_dir(dir))).unwrap())
    }

    fn cfg(account: Uuid) -> EngineConfig {
        let mut c = EngineConfig::new(account, "");
        c.batch_delay = Duration::from_millis(20);
        c.tick = Duration::from_millis(10);
        c.maintenance_every = Duration::from_millis(50);
        c
    }

    fn text(s: &Arc<Mutex<Store>>, page: &str) -> String {
        s.lock().unwrap().load_blocks(page).unwrap().into_iter().map(|b| b.text).collect::<Vec<_>>().join("|")
    }

    /// The engine against the in-memory relay: publish, join, edit on both sides, converge.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn two_devices_over_the_memory_hub() {
        let dir = tempfile::tempdir().unwrap();
        let (da, db) = (device(&dir.path().join("a")), device(&dir.path().join("b")));
        let (acc_a, acc_b, nb) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let hub = MemoryHub::new();
        let (ida, idb) = (Identity::generate(), Identity::generate());
        let list = |account, id: &Identity, d: &Arc<Device>| DeviceList { account, version: 1, devices: vec![ListedDevice { id: d.id(), ed25519: d.public_key(), added_ms: 0, x25519: None }], removed: vec![] }.sign(&id.ed25519);
        hub.set_device_list(acc_a, list(acc_a, &ida, &da));
        hub.set_device_list(acc_b, list(acc_b, &idb, &db));
        // The owner's first roster, then B added as an editor in epoch 1.
        let nk = NotebookKey::generate();
        let r1 = Roster::new(nb, acc_a, ida.public(), None, &nk);
        let env = |r: &Roster| roster::envelopes_for(r, &nk, 1).unwrap().into_iter().map(|(account, sealed)| EnvelopePut { account, epoch: 1, sealed }).collect::<Vec<_>>();
        let create = CreateNotebook { notebook: nb, roster: r1.sign(acc_a, &ida.ed25519), envelopes: env(&r1), slots: Vec::new() };
        let mut r2 = r1.next();
        r2.set_role(acc_b, idb.public(), None, Some(Role::Editor));
        let add_b = PutRoster { roster: r2.sign(acc_a, &ida.ed25519), envelopes: env(&r2).into_iter().filter(|e| e.account == acc_b).collect() };
        let (xa, xb) = (access(acc_a, &ida), access(acc_b, &idb));
        let opts = |d: &Arc<Device>| StoreOptions { synchronous: Synchronous::Off, device: Some(d.id().to_string()), ..Default::default() };

        let sa = Arc::new(Mutex::new(Store::create(dir.path().join("a.db"), opts(&da)).unwrap()));
        let page = sa.lock().unwrap().create_page(None, "P").unwrap().id;
        let (ta, tb) = (hub.transport(acc_a), hub.transport(acc_b));
        crate::bootstrap::publish(&ta, &da, &cfg(acc_a), NotebookSync { notebook: nb, access: xa.clone(), store: sa.clone() }, create).await.unwrap();
        ta.put_roster(nb, add_b).await.unwrap();
        let sb = crate::bootstrap::join(&tb, &db, &cfg(acc_b), nb, xb.clone(), {
            let (p, o) = (dir.path().join("b.db"), opts(&db));
            move || Store::create(p, o)
        }, None).await.unwrap();
        assert_eq!(sb.lock().unwrap().page_tree().unwrap().len(), 1);

        let ea = Engine::start(ta, da.clone(), cfg(acc_a));
        let eb = Engine::start(tb, db.clone(), cfg(acc_b));
        let mut events_b = eb.events();
        ea.attach(NotebookSync { notebook: nb, access: xa, store: sa.clone() }).await.unwrap();
        eb.attach(NotebookSync { notebook: nb, access: xb, store: sb.clone() }).await.unwrap();
        let b0 = format!("{page}_b0");
        sa.lock().unwrap().update_block_text(&page, &b0, "from a").unwrap();
        ea.nudge();
        let deadline = Instant::now() + Duration::from_secs(20);
        while text(&sb, &page) != "from a" {
            assert!(Instant::now() < deadline, "B never got A's change");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        // B was told which page changed (typing: not a tree change).
        let ev = loop {
            let ev = tokio::time::timeout(Duration::from_secs(5), events_b.recv()).await.expect("an event").unwrap();
            // Said on every connection.
            if !matches!(ev, SyncEvent::InvitesChanged | SyncEvent::SettingsChanged { .. }) {
                break ev;
            }
        };
        assert_eq!(ev, SyncEvent::Applied { notebook: nb, pages: BTreeSet::from([page.clone()]), tree: false, calendar: false, settings: false, chats: BTreeSet::new(), memory: false, voices: false, talk: false, accounts_gone: BTreeSet::new() });
        // A new page on A: a tree change on B.
        let p2 = sa.lock().unwrap().create_page(None, "Second").unwrap().id;
        ea.nudge();
        let ev = loop {
            let ev = tokio::time::timeout(Duration::from_secs(10), events_b.recv()).await.expect("an event for the new page").unwrap();
            let SyncEvent::Applied { tree, ref pages, .. } = ev else { continue };
            if tree && pages.contains(&p2) {
                break ev;
            }
        };
        let SyncEvent::Applied { notebook, .. } = ev else { unreachable!() };
        assert_eq!(notebook, nb);
        sb.lock().unwrap().update_block_text(&page, &b0, "from a, then b").unwrap();
        eb.nudge();
        while text(&sa, &page) != "from a, then b" {
            assert!(Instant::now() < deadline, "A never got B's change");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(hub.head(nb), 3, "two batches from A, one from B");
        // (A may have B's change before B has heard that it was taken)
        while eb.status().borrow().notebooks[&nb].cursor < 3 {
            assert!(Instant::now() < deadline, "B never heard that its batch was taken");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(eb.status().borrow().notebooks[&nb].cursor, 3);
        ea.stop().await;
        eb.stop().await;
    }

    /// A snapshot moves the cursor to what it says it covers: only as far as its epoch goes, and no further than
    /// the server's own head.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_snapshot_covers_only_its_epoch() {
        let dir = tempfile::tempdir().unwrap();
        let (da, db) = (device(&dir.path().join("a")), device(&dir.path().join("b")));
        let (acc, nb) = (Uuid::new_v4(), Uuid::new_v4());
        let hub = MemoryHub::new();
        let id = Identity::generate();
        let listed = |d: &Arc<Device>| ListedDevice { id: d.id(), ed25519: d.public_key(), added_ms: 0, x25519: None };
        hub.set_device_list(acc, DeviceList { account: acc, version: 1, devices: vec![listed(&da), listed(&db)], removed: vec![] }.sign(&id.ed25519));
        let (k1, k2) = (NotebookKey::generate(), NotebookKey::generate());
        let r1 = Roster::new(nb, acc, id.public(), None, &k1);
        // Epoch 2 begins at batch 4.
        let mut r2 = r1.next();
        r2.rotate(&k2, 4, &[]);
        let env = |r: &Roster, k: &NotebookKey, epoch: u32| roster::envelopes_for(r, k, epoch).unwrap().into_iter().map(|(account, sealed)| EnvelopePut { account, epoch, sealed }).collect::<Vec<_>>();
        let t = hub.transport(acc);
        t.create_notebook(CreateNotebook { notebook: nb, roster: r1.sign(acc, &id.ed25519), envelopes: env(&r1, &k1, 1), slots: Vec::new() }).await.unwrap();
        t.put_roster(nb, PutRoster { roster: r2.sign(acc, &id.ed25519), envelopes: env(&r2, &k2, 2) }).await.unwrap();
        let ch = t.connect().await.unwrap();
        for _ in 0..6 {
            ch.tx.send(ClientMsg::Push { notebook: nb, batch: vec![1] }).await.unwrap();
        }
        while hub.head(nb) < 6 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let opts = StoreOptions { synchronous: Synchronous::Off, ..Default::default() };
        let mut s = Store::create(dir.path().join("a.db"), opts.clone()).unwrap();
        s.sync_apply_roster(&acc.to_string(), &[folio_store::RosterEntry { member: acc.to_string(), role: folio_store::Role::Owner }]).unwrap();
        s.create_page(None, "P").unwrap();
        let (env, _) = s.sync_snapshot().unwrap();
        let cfg = cfg(acc);
        let ctx = Ctx { t: &t, device: &db, account: acc, cfg: &cfg, events: None, got: None, server_minor: 0 };
        for (epoch, key, upto, ok) in [(1, &k1, 3, true), (1, &k1, 4, false), (1, &k1, 5, false), (2, &k2, 3, true), (2, &k2, 6, true), (2, &k2, 7, false), (2, &k2, u64::MAX, false)] {
            let store = Arc::new(Mutex::new(Store::create(dir.path().join(format!("{epoch}-{upto}.db")), opts.clone()).unwrap()));
            let mut n = Nb::load(NotebookSync { notebook: nb, access: access(acc, &id), store }, true).await.unwrap();
            let sealed = seal_blocking(Kind::Snapshot, Arc::new(key.keys(nb, epoch)), da.clone(), upto, WHOLE_NOTEBOOK.as_bytes().to_vec(), env.clone()).await.unwrap();
            t.put_snapshot(nb, WHOLE_NOTEBOOK, sealed).await.unwrap();
            let r = n.resync_from_snapshot(&ctx).await;
            assert_eq!(r.is_ok(), ok, "epoch {epoch} up to {upto}: {r:?}");
            assert_eq!(n.cursor, if ok { upto } else { 0 });
        }
    }

    #[test]
    fn attachment_plaintext_round_trips() {
        let p = encode_attachment(Some("a.png"), "image/png", b"xyz", None);
        let Decoded { name: n, mime: m, content: c, parts } = decode_attachment(&p).unwrap();
        assert_eq!(parts, None);
        let three = InParts { size: 25, part: 10 };
        let big = encode_attachment(None, "audio/wav", b"", Some(three));
        assert_eq!(decode_attachment(&big).unwrap().parts, Some(three));
        assert_eq!((three.count(), three.len(0), three.len(2)), (3, 10, 5));
        for (size, part) in [(5, 0), (0, 5), (u64::MAX, 1)] {
            assert!(decode_attachment(&encode_attachment(None, "x", b"", Some(InParts { size, part }))).is_err());
        }
        assert_eq!((n.as_deref(), m.as_deref(), c), (Some("a.png"), Some("image/png"), &b"xyz"[..]));
        assert!(decode_attachment(&[0]).is_err());
    }
}
