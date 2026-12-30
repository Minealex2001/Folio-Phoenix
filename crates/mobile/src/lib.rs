//! Folio's core for a phone (Folio Cloud C6; docs/FOLIO_MOVIL.md): the same notebooks (`folio-store`) and the same
//! synchronisation (`folio-sync`) as on a computer, behind calls the app of each system can make through UniFFI.
//!
//! Every call blocks: the app makes them away from its interface's thread. What changes on its own (another device
//! wrote, the connection came back) is told to a [`Listener`]. All texts come from `folio-i18n` ([`tr`]); errors say
//! theirs already.

mod accounts;
mod links;
mod music;
mod pdf;
mod about;
mod cloud;
mod calendar;
mod chart;
mod carry;
mod clash;
mod copies;
mod lockup;
mod draw;
mod data;
mod data_more;
mod drive;
mod error;
mod graph;
mod history;
mod home;
mod inner;
mod meeting;
mod meeting_more;
mod more;
mod notebook;
mod orders;
mod page;
mod passkey;
mod props;
mod publish;
mod put;
mod quick;
mod quill;
mod kanban;
mod rich;
mod settings;
mod share;
mod talk;
mod templates;
mod team;
mod shelf;
mod undo;
mod voices;
mod wake;
mod update;
mod widgets;

pub use cloud::{CloudAsk, CloudClean, CloudDevice, CloudGuest, CloudHelp, CloudHome, CloudTaken, CloudTakes};
pub use passkey::{PasskeyDialog, PasskeyIn, PasskeyRow, PasskeySaid};
pub use props::{Named, PropAct, PropRow, prop_kinds, prop_seen};
pub use carry::{Carried, Carrying, Imported, loose_pages};
pub use copies::{CopyAt, CopyLook, CopyPlans, CopyRow, RescuedNow};
pub use put::{CodeRun, Embedded, EmojiTab, WebPicture, code_language, code_languages, code_runs, emoji_find, emoji_tabs, is_markdown, today_words, web_address, web_picture};
pub use home::{City, ClockLook, ClockSaid, DayWords, HomeDid, HomePiece, HomeSeen, HomeThing, WeatherChoice, WeatherDay, WeatherNow, WeatherSeen};
pub use publish::{PageOut, PageSeen, PageWant, PagesOut, address_of, is_address, is_page_link};
pub use team::{Crew, CrewBook, CrewCould, CrewEvent, CrewOwn, Duty, Enter};
pub use settings::{Setting, SettingClash, SettingSaid, SettingsNow, Whose};
pub use shelf::Shelved;
pub use talk::{Remark, Spoken, Talk};
pub use wake::{LessonAt, OyeVoice, VoiceLesson, WakeEar, WakeModel, after_phrase};
pub use update::{Checked, Fetching, NewVersion, Updates};
pub use widgets::{BoardAt, NotebookHere};
pub use pdf::{Pdf, PdfBox, PdfHit, PdfMarks, PdfPick, PdfPicture, PdfSize};
pub use music::{MusicFound, MusicKind, MusicLine, MusicNow, MusicOrder, MusicPlace, MusicRepeat, MusicShelf, MusicSign, MusicSongs, MusicState, MusicTrack, MusicWhich, MusicWords, Tunes, music_address, music_open};
pub use links::{LinkBoard, LinkChan, LinkConn, LinkDesk, LinkEvent, LinkKind, LinkPair, LinkPick, LinkPill, LinkSaid, LinkSetup, LinkSpot, LinkStates, Links};
pub use accounts::{CalAccount, CalClash, CalEvery, CalFound, CalHealth, CalKind, CalLinks, CalLook, CalOffer, CalPart, CalRead, CalSign, CalSigned, CalSub, CalWhich};
pub use share::{Face, Invited, Part, Person, Sent, Shared};

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::{Context as _, Result as Res};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::recovery::RecoveryKey;
use folio_secrets::{Place as Where, SecretError, SecretErrorKind, SecretStore};
use folio_store::notebooks;
use folio_sync::account::{self, CodeChecked};
use folio_sync::{Account, Engine, Place, SyncEvent, SyncState, Unlock};
use tokio::runtime::Runtime;
use zeroize::Zeroizing;

pub use error::Problem;
pub use meeting_more::{AgendaPoint, Commitment, HelpNow, MeetingAsk, MeetingHint, MeetingKeys, MeetingTalk};
pub use more::{LinkTarget, Told, link_target};
pub use clash::{Clash, ClashAnswer, ClashChoice};
pub use orders::{MediaKey, Order, PowerAct, Reply, Via, order, orders, reply};
pub use inner::{Within, InnerAct};
pub use graph::{GraphLook, GraphSection, GraphSpot, GraphTie};
pub use history::{Against, Tie, Ties, Version, VersionLook, VersionMark, VersionRow};
pub use calendar::{
    CalEvent, CalendarRow, DeviceCalendar, DeviceEvent, DeviceShown, EventDraft, Every, Moment, Reach, RepeatChoice, Repeated, Repeating, calendar_colors, repeat_choices, repeat_pieces,
    repeat_words,
};
pub use drive::{Drive, DriveAct, DriveFile, DriveFolder, DriveFound, DrivePlace};
pub use draw::{BoardNode, CanvasAct, Taken, canvas_address, canvas_taken, canvas_templates};
pub use about::{Borrowed, Fall, Falls, borrowed, borrowed_text, fell};
pub use voices::{EarVoices, MeetingVoice, SavedVoice, VoiceLook, VoicesBack};
pub use meeting::{AudioLook, EarModel, Ears, Lost, MeetCloud, MeetingAction, MeetingAudio, MeetingItem, MeetingLook, MeetingMark, MeetingPoint, MeetingSeen, RecordLook, RecordNow, Recording, Summing, Turn};
pub use notebook::Notebook;
pub use quill::{AppDoor, QuillApp, QuillAppAs, QuillAppSign, QuillPasted, QuillTool, QuillConn, QuillLevel, QuillLevels, QuillOption, QuillTask, QuillUsage, TaskPick, thousands, QuillWriter, WriterInk, WriterLook, WriterState, WriterWhat, writer_languages, DrawLook, quill_flow_filled, MemoryGroup, PlanLook, QuillEngine, QuillFact, QuillFlow, QuillHint, QuillLearns, quill_learn_limits, quill_learnt_from, QuillMemoryKind, QuillMemoryLook, QuillPage, QuillPlan, QuillWeb, Nano, NanoAsk, NanoEnd, NanoInk, NanoTurn, QuillAnswer, QuillCard, QuillChange, QuillChat, QuillChatRow, QuillCite, QuillFar, QuillShut, ShutWhy, QuillDraw, QuillEars, QuillLine, QuillMark, QuillMay, QuillModel, QuillModels, QuillNow, QuillPainter, QuillProvider, QuillReach, QuillRegion, QuillRule, QuillStep, QuillTrouble, QuillTurn, StepLook, city_near};
pub use kanban::{Kanban, KanbanAct, KanbanCard, KanbanClash, KanbanExt, KanbanLane, TaskAct, TaskMore, TaskStep};
pub use data::{Data, DataAct, DataCell, DataChoice, DataFile, DataGroup, DataLink, DataLook, DataPart, DataProp, DataPull, DataRow, DataSort, DataTest, DataTests, DataTotal, DataTile, DataTiles, DataView, data_cards, data_functions, data_kinds, data_looks, data_ops, data_steps, data_totals};
pub use data_more::{DataAnswer, DataAsk, DataCamera, DataForm, DataOfPage, DataPin, DataTakes, DataWhen, data_formula_help, data_place, data_places, data_when, data_when_raw, map_fit, map_land, map_moved};
pub use rich::{Drawing, FileLook, Grid, GridAct, Inks, draw_source};
pub use page::{BlockRow, Merged, Piece, Reminder, Spot, Task, TaskLook};

uniffi::setup_scaffolding!("folio");

type Result<T, E = Problem> = std::result::Result<T, E>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where the system keeps secrets (Android: files encrypted with a key of its Keystore).
#[uniffi::export(with_foreign)]
pub trait Vault: Send + Sync {
    /// `None`: there is none, or it can no longer be read.
    fn get(&self, key: String) -> Option<Vec<u8>>;
    fn put(&self, key: String, value: Vec<u8>) -> bool;
    fn delete(&self, key: String);
}

/// Whether the system trusts the certificates of a server (DER, its own first) for this host. Its name is looked at here.
#[uniffi::export(with_foreign)]
pub trait Certificates: Send + Sync {
    fn trusted(&self, chain: Vec<Vec<u8>>, host: String) -> bool;
}

struct Secrets(Arc<dyn Vault>);

impl SecretStore for Secrets {
    fn place(&self) -> Where {
        Where::Keyring
    }

    fn get(&self, key: &str) -> std::result::Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Ok(self.0.get(key.into()).map(Zeroizing::new))
    }

    fn put(&self, key: &str, value: &[u8]) -> std::result::Result<(), SecretError> {
        self.0.put(key.into(), value.to_vec()).then_some(()).ok_or_else(|| SecretError::new(SecretErrorKind::Unavailable, "the phone did not keep the secret"))
    }

    fn delete(&self, key: &str) -> std::result::Result<(), SecretError> {
        self.0.delete(key.into());
        Ok(())
    }
}

/// Told from other threads.
#[uniffi::export(with_foreign)]
pub trait Listener: Send + Sync {
    /// Other devices changed the open notebook. `tree`: also which pages there are.
    fn changed(&self, pages: Vec<String>, tree: bool);
    /// Pictures and files arrived.
    fn files(&self);
    fn sync(&self, state: SyncNow);
    /// The server no longer takes this phone: sign in again.
    fn signed_out(&self);
    /// Somebody invites this account, or answered. `said`: what there is to tell of it.
    fn invitations(&self, said: Vec<String>);
    /// Who is in the open notebook, or who has it open now, changed.
    fn people(&self);
    /// Somebody else's cursor, or the page they are in ([`Folio::faces`]).
    fn moved(&self);
    /// Somebody said something in the open notebook.
    fn said(&self);
    /// Another device changed these of the app's own: to be put here.
    fn settings(&self, came: Vec<settings::Setting>);
    /// What [`Folio::settings_now`] says changed.
    fn settings_state(&self);
    /// Another device of the account asks for its keys, or no longer does: [`Folio::cloud_asking`].
    fn asking(&self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SyncLook {
    /// Not in the cloud.
    Local,
    Working,
    Done,
    Offline,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SyncNow {
    pub look: SyncLook,
    pub text: String,
}

/// A server somebody typed the address of.
#[derive(Clone, Debug, uniffi::Record)]
pub struct ServerFound {
    /// What the other calls are given.
    pub base: String,
    pub address: String,
    /// The code to compare with the one its panel shows, before trusting it.
    pub confirm: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct NotebookRow {
    /// Of the copy on this phone, or of the cloud's while there is none.
    pub id: String,
    pub name: String,
    /// It is on this phone.
    pub here: bool,
    /// It asks for its password.
    pub locked: bool,
    /// The name of the key that opens it with the finger, in this phone.
    pub quick: Option<String>,
    pub synced: bool,
    /// Somebody else's, shared with this person.
    pub guest: bool,
}

/// A notebook just made with a password.
#[derive(uniffi::Record)]
pub struct Locked {
    pub notebook: Arc<Notebook>,
    pub key: String,
}

/// What goes with the account.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Leaving {
    /// How many notebooks of its own it has in the cloud.
    pub own: u32,
    /// Those others use: they need another owner first.
    pub shared: Vec<String>,
    /// Those that are not on this phone, and would be lost.
    pub away: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Next {
    /// The address has an account: [`Folio::unlock`].
    Unlock,
    /// It has none: [`Folio::create_account`].
    Create,
}

enum Going {
    None,
    New(account::NewAccount),
    Ready(account::SignedIn),
    /// By passkey, into one that is being deleted.
    Leaving(account::Leaving),
}

struct Signed {
    /// Of now: it can change.
    email: String,
    account: Arc<Account>,
    engine: Arc<Engine>,
}

pub(crate) struct Inner {
    data: PathBuf,
    place: Place,
    device: String,
    rt: Runtime,
    listener: Arc<dyn Listener>,
    going: Mutex<Going>,
    signed: Mutex<Option<Signed>>,
    open: Mutex<Option<Arc<Notebook>>>,
    nano: Mutex<Option<Arc<dyn Nano>>>,
    pub(crate) hearing: meeting::Hearing,
    pub(crate) sharing: share::Sharing,
    /// The page of a link, until it is copied.
    pub(crate) found: Mutex<Option<folio_sync::Found>>,
    /// Who is changing Quill's settings.
    quill_prefs: Mutex<()>,
    /// Where the questions about what is near are asked from. Only its name; empty: the person would rather not say.
    quill_city: Mutex<Option<String>>,
    pub(crate) settings: settings::Shared,
}

#[derive(uniffi::Object)]
pub struct Folio(Arc<Inner>);

/// The text called `id` in the language of the phone (`crates/i18n`).
#[uniffi::export]
pub fn tr(id: String) -> String {
    folio_i18n::tr(&id)
}

/// Another language, once the app is open.
#[uniffi::export]
pub fn set_language(lang: String) {
    folio_i18n::set_lang(folio_i18n::Lang::from_code(&lang).unwrap_or(folio_i18n::Lang::En));
}

/// The same with one number or word in it.
#[uniffi::export]
pub fn tr_with(id: String, name: String, value: String) -> String {
    let mut a = folio_i18n::__FluentArgs::new();
    match value.parse::<i64>() {
        Ok(n) => a.set(name, n),
        Err(_) => a.set(name, value),
    }
    folio_i18n::tr_args(&id, &a)
}

/// The same with several.
#[uniffi::export]
pub fn tr_of(id: String, values: std::collections::HashMap<String, String>) -> String {
    let mut a = folio_i18n::__FluentArgs::new();
    for (name, value) in values {
        match value.parse::<i64>() {
            Ok(n) => a.set(name, n),
            Err(_) => a.set(name, value),
        }
    }
    folio_i18n::tr_args(&id, &a)
}

/// The looks of a text, without the marks that say them.
#[uniffi::export]
pub fn pieces(text: String) -> Vec<Piece> {
    page::pieces(&text)
}

/// `shown` was being written from `base` when the block became `now`: both, and where the cursor is.
#[uniffi::export]
pub fn merge(base: String, shown: String, now: String, cursor: u32) -> Merged {
    page::merged(&base, &shown, &now, cursor)
}

/// Folio's server for this kind of version.
#[uniffi::export]
pub fn default_server(released: bool) -> String {
    if released { "https://api.folio.com.es" } else { "https://cloud-dev.folio.com.es" }.into()
}

#[uniffi::export]
impl Folio {
    /// `data`: the folder of the app. `lang`: the language of the phone (`es-ES`). `device`: what the phone is called.
    #[uniffi::constructor]
    pub fn new(data: String, lang: String, device: String, vault: Arc<dyn Vault>, certificates: Arc<dyn Certificates>, listener: Arc<dyn Listener>) -> Result<Arc<Folio>> {
        folio_sync::vouch::set_system(Arc::new(move |chain, host| certificates.trusted(chain, host)));
        let data = PathBuf::from(data);
        folio_i18n::set_lang(folio_i18n::Lang::from_code(&lang).unwrap_or(folio_i18n::Lang::En));
        if let Err(e) = folio_log::init(&data.join("logs")) {
            eprintln!("folio: no log: {e}");
        }
        static HOOK: std::sync::Once = std::sync::Once::new();
        // Android tells what Kotlin had in hand; where it was here, only this.
        HOOK.call_once(|| {
            let before = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |p| {
                folio_log::log_now(folio_log::Level::Error, "phone: the core failed", &[("at", p.location().map(|l| folio_log::text(l.to_string())).into())]);
                before(p);
            }));
        });
        // What a download left behind when the app was closed.
        let _ = std::fs::remove_dir_all(joining(&data));
        folio_quill::actions::set_local_offset(calendar::offset_at);
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("folio-cloud").enable_all().build().map_err(anyhow::Error::from)?;
        let place = Place { data_dir: data.clone(), secrets: Arc::new(Secrets(vault)) };
        quill::begin(&data, &place.secrets);
        let inner = Inner { data, place, device, rt, listener, going: Mutex::new(Going::None), signed: Mutex::new(None), open: Mutex::new(None), nano: Mutex::new(None), hearing: Default::default(), sharing: Default::default(), found: Mutex::new(None), quill_prefs: Mutex::new(()), quill_city: Mutex::new(None), settings: Default::default() };
        Ok(Arc::new(Folio(Arc::new(inner))))
    }

    /// The account of this phone, with no connection too. Its address, or `None`.
    pub fn resume(&self) -> Result<Option<String>> {
        let me = &self.0;
        if let Some(e) = self.email() {
            return Ok(Some(e));
        }
        match me.rt.block_on(Account::resume_local(&me.place))? {
            Some(a) => Ok(Some(me.start(a))),
            None => Ok(None),
        }
    }

    pub fn email(&self) -> Option<String> {
        lock(&self.0.signed).as_ref().map(|s| s.email.clone())
    }

    /// Who is at the address the person typed (`192.168.1.10` is enough at home).
    pub fn find_server(&self, address: String) -> Result<ServerFound> {
        let rt = &self.0.rt;
        let a = address.trim().trim_end_matches('/');
        // The phone itself: only the tests have a server there.
        if a.starts_with("http://127.0.0.1:") {
            rt.block_on(folio_sync::manage::probe_server(a))?;
            return Ok(ServerFound { base: a.into(), address: a.into(), confirm: None });
        }
        match rt.block_on(folio_sync::find::look(a)) {
            Ok(f) => Ok(ServerFound { base: f.base, address: f.address, confirm: f.confirm }),
            Err(e) => Err(Problem::server(e, a)),
        }
    }

    /// Mail a code to `email`.
    pub fn send_code(&self, server: String, email: String) -> Result<()> {
        Ok(self.0.rt.block_on(account::request_code(&server, &email))?)
    }

    pub fn check_code(&self, server: String, email: String, code: String) -> Result<Next> {
        let me = &self.0;
        let r = me.rt.block_on(account::check_code(&server, &email, code.trim(), &me.place, &me.device))?;
        let (going, next) = match r {
            CodeChecked::New(n) => (Going::New(n), Next::Create),
            CodeChecked::Ready(s) => (Going::Ready(s), Next::Unlock),
        };
        *lock(&me.going) = going;
        Ok(next)
    }

    /// Open the account just checked with its password (or, with `by_key`, its recovery key).
    pub fn unlock(&self, secret: String, by_key: bool) -> Result<()> {
        let me = &self.0;
        let secret = Zeroizing::new(secret);
        // Not held while it works: `start` takes it too.
        let s = match &*lock(&me.going) {
            Going::Ready(s) => s.clone(),
            _ => return Err(Problem::again()),
        };
        let a = if by_key {
            let k = RecoveryKey::parse(&secret).map_err(|_| folio_sync::AccountError::WrongRecoveryKey).map_err(anyhow::Error::from)?;
            me.rt.block_on(s.unlock(Unlock::Recovery(&k)))?
        } else {
            me.rt.block_on(s.unlock(Unlock::Password(secret.as_bytes())))?
        };
        me.start(a);
        Ok(())
    }

    /// Change one's mind about deleting it, once [`Folio::unlock`] said [`Problem::Deleting`]. Then it is opened again.
    pub fn keep_account(&self) -> Result<()> {
        let me = &self.0;
        let s = match &*lock(&me.going) {
            Going::Ready(s) => s.clone(),
            _ => return Err(Problem::again()),
        };
        Ok(me.rt.block_on(s.keep())?)
    }

    /// What there is to know before deleting the account.
    pub fn leaving(&self) -> Result<Leaving> {
        let me = &self.0;
        let a = me.account().ok_or_else(Problem::again)?;
        let (all, shared) = me.rt.block_on(async { tokio::try_join!(a.notebooks(), a.shared_notebooks()) })?;
        let here = me.here();
        let own: Vec<_> = all.into_iter().filter(|n| n.owned).collect();
        let names = |f: &dyn Fn(Uuid) -> bool| own.iter().filter(|n| f(n.id)).map(|n| n.name.clone().unwrap_or_else(|| folio_i18n::tr!("data-notebooks-synced-name"))).collect();
        Ok(Leaving { own: own.len() as u32, shared: names(&|id| shared.contains(&id)), away: names(&|id| !here.iter().any(|(l, _)| *l == Some(id))) })
    }

    /// Delete the account and forget it here; the notebooks stay on the phone. When it goes for good.
    pub fn delete_account(&self, password: String) -> Result<i64> {
        let me = &self.0;
        let password = Zeroizing::new(password);
        let a = me.account().ok_or_else(Problem::again)?;
        let at = me.rt.block_on(async {
            a.confirm_password(password.as_bytes()).await?;
            a.delete().await
        })?;
        self.sign_out()?;
        Ok(at)
    }

    /// A recovery key to show before [`Folio::create_account`].
    pub fn new_recovery_key(&self) -> String {
        (*RecoveryKey::generate().to_text()).clone()
    }

    pub fn create_account(&self, password: String, recovery: String) -> Result<()> {
        let me = &self.0;
        let (password, recovery) = (Zeroizing::new(password), Zeroizing::new(recovery));
        let k = RecoveryKey::parse(&recovery).map_err(|_| folio_sync::AccountError::WrongRecoveryKey).map_err(anyhow::Error::from)?;
        let going = lock(&me.going);
        let Going::New(n) = &*going else { return Err(Problem::again()) };
        let a = me.rt.block_on(n.create(password.as_bytes(), Some(&k)))?;
        drop(going);
        me.start(a);
        Ok(())
    }

    /// Close the session. The notebooks stay on the phone.
    pub fn sign_out(&self) -> Result<()> {
        let me = &self.0;
        let Some(s) = lock(&me.signed).take() else { return Ok(()) };
        folio_quill::cloud::set_account(None);
        let open = lock(&me.open).clone();
        me.rt.block_on(async {
            if let Some(n) = &open {
                n.let_go(&s.engine).await;
            }
            s.engine.shutdown().await;
            s.account.sign_out_shared().await
        })?;
        me.discard_boxes();
        me.listener.sync(me.look());
        Ok(())
    }

    /// The notebooks on this phone, last opened first, then those only in the cloud (when it answers).
    pub fn notebooks(&self) -> Vec<NotebookRow> {
        let me = &self.0;
        let here = me.here();
        let mut cloud = me.account().and_then(|a| me.rt.block_on(a.notebooks()).ok()).unwrap_or_default();
        // One a team gave to this person comes without a name of theirs: the one it has here, for their other devices too.
        for c in cloud.iter_mut().filter(|c| c.owned && c.name.is_none()) {
            let Some((a, (_, n))) = me.account().zip(here.iter().find(|(l, _)| *l == Some(c.id))) else { continue };
            if me.rt.block_on(a.name_notebook(c.id, &n.name)).is_ok() {
                c.name = Some(n.name.clone());
            }
        }
        let mut out: Vec<NotebookRow> = here
            .iter()
            .map(|(link, n)| NotebookRow {
                id: n.id.clone(),
                name: link.and_then(|l| cloud.iter().find(|c| c.id == l)).and_then(|c| c.name.clone()).unwrap_or_else(|| n.name.clone()),
                here: true,
                locked: is_encrypted(&n.db),
                quick: quick::reference(&n.db, &n.id),
                synced: link.is_some(),
                guest: link.and_then(|l| cloud.iter().find(|c| c.id == l)).is_some_and(|c| !c.owned),
            })
            .collect();
        out.extend(cloud.into_iter().filter(|c| !here.iter().any(|(l, _)| *l == Some(c.id))).map(|c| NotebookRow {
            id: c.id.to_string(),
            name: c.name.unwrap_or_else(|| folio_i18n::tr!("data-notebooks-synced-name")),
            here: false,
            locked: c.own_password,
            quick: None,
            synced: true,
            guest: !c.owned,
        }));
        out
    }

    /// A new notebook on this phone, in the cloud too if there is an account and a connection.
    pub fn create_notebook(&self, name: String) -> Result<Arc<Notebook>> {
        self.0.create(name, None).map(|(n, _)| n)
    }

    /// The same with a password. The key that opens it without the password is said once and kept nowhere.
    pub fn create_locked(&self, name: String, password: String) -> Result<Locked> {
        let (notebook, key) = self.0.create(name, Some(Zeroizing::new(password)))?;
        Ok(Locked { notebook, key })
    }

    /// Open a notebook of this phone with its recovery key.
    pub fn open_by_key(&self, id: String, key: String) -> Result<Arc<Notebook>> {
        let key = Zeroizing::new(key);
        let n = notebooks::list(&self.0.data).into_iter().find(|n| n.id == id).context("the notebook is not here")?;
        self.0.open_as(n, |n| folio_store::Store::open_with_recovery_key(&n.db, notebook::opts("folio-phone"), &key), None)
    }

    /// Bring a notebook of the cloud to this phone and open it.
    pub fn join(&self, id: String, password: Option<String>) -> Result<Arc<Notebook>> {
        let me = &self.0;
        let account = me.account().ok_or_else(Problem::again)?;
        let id: Uuid = id.parse().context("not a notebook")?;
        let password = password.map(Zeroizing::new);
        let n = me.bring(&account, id, password.as_ref())?;
        me.open(n, password)
    }

    /// Open a notebook that is on this phone.
    pub fn open(&self, id: String, password: Option<String>) -> Result<Arc<Notebook>> {
        let n = notebooks::list(&self.0.data).into_iter().find(|n| n.id == id).context("the notebook is not here")?;
        self.0.open(n, password.map(Zeroizing::new))
    }

    /// The notebook that was open last, unless it has a password.
    pub fn open_last(&self) -> Result<Option<Arc<Notebook>>> {
        match notebooks::list(&self.0.data).into_iter().next() {
            Some(n) if n.last_opened_ms > 0 && !is_encrypted(&n.db) => self.0.open(n, None).map(Some),
            _ => Ok(None),
        }
    }

    pub fn close_notebook(&self) {
        self.0.close();
    }

    pub fn state(&self) -> SyncNow {
        self.0.look()
    }

    /// The phone has a connection again, or none; or the app came back to the front.
    pub fn online(&self, on: bool) {
        if let Some(s) = &*lock(&self.0.signed) {
            s.engine.set_online(on);
            if on {
                s.engine.nudge();
            }
        }
    }
}

fn is_encrypted(db: &std::path::Path) -> bool {
    !matches!(folio_store::Store::notebook_kind(db), Ok(folio_store::NotebookKind::Plain))
}

/// Where a notebook is made while it comes down: out of the list until it is whole.
fn joining(data: &std::path::Path) -> PathBuf {
    data.join("cloud").join("joining")
}

impl Inner {
    fn account(&self) -> Option<Arc<Account>> {
        lock(&self.signed).as_ref().map(|s| s.account.clone())
    }

    /// The notebooks on this phone and which of the cloud's each one is.
    fn here(&self) -> Vec<(Option<Uuid>, notebooks::NotebookInfo)> {
        notebooks::list(&self.data).into_iter().map(|n| (notebook::read_link(&n.dir), n)).collect()
    }

    /// Start syncing with `a`. Its address.
    fn start(self: &Arc<Self>, a: Account) -> String {
        *lock(&self.going) = Going::None;
        let mut cfg = a.engine_config();
        cfg.batch_delay = Duration::from_millis(150);
        cfg.device_name = self.device.clone();
        let a = Arc::new(a);
        let engine = {
            let _in = self.rt.enter();
            Arc::new(a.start_engine(cfg))
        };
        self.watch(&engine);
        let email = a.email.clone();
        folio_quill::cloud::set_account(Some(a.clone()));
        self.rt.spawn(async {
            if let Err(e) = folio_quill::cloud::refresh().await {
                folio_log::info("phone: quill: cloud: not known what there is", &[("error", folio_log::err(&e))]);
            }
        });
        *lock(&self.signed) = Some(Signed { email: email.clone(), account: a, engine });
        let open = lock(&self.open).clone();
        if let Some(n) = open {
            n.sync();
        }
        email
    }

    fn watch(self: &Arc<Self>, engine: &Engine) {
        let (mut events, mut status) = (engine.first_events(), engine.status());
        let me = Arc::downgrade(self);
        self.rt.spawn(async move {
            loop {
                let ev = events.recv().await;
                let Some(me) = me.upgrade() else { return };
                let open = || lock(&me.open).as_ref().and_then(|n| n.cloud());
                match ev {
                    Ok(SyncEvent::Applied { notebook, pages, tree, talk, chats, accounts_gone, .. }) if open() == Some(notebook) => {
                        if !accounts_gone.is_empty()
                            && let Some(n) = lock(&me.open).clone()
                        {
                            accounts::forget(&n, accounts_gone.into_iter().map(|(id, _)| id));
                        }
                        if let Some(n) = lock(&me.open).clone() {
                            n.learn_elsewhere(pages.iter().chain(&chats).cloned());
                        }
                        me.listener.changed(pages.into_iter().collect(), tree);
                        if talk {
                            me.listener.said();
                        }
                    }
                    Ok(SyncEvent::Attachments { notebook }) if open() == Some(notebook) => me.listener.files(),
                    Ok(SyncEvent::SettingsChanged { .. }) => me.settings_sync(),
                    Ok(SyncEvent::InvitesChanged) => me.invites(),
                    Ok(SyncEvent::LinkRequested(_) | SyncEvent::LinkEnded { .. }) => me.listener.asking(),
                    Ok(SyncEvent::Presence { notebook, account, device, here }) if open() == Some(notebook) => me.presence(account, device, here),
                    Ok(SyncEvent::SessionEnded) => {
                        let gone = lock(&me.signed).take();
                        folio_quill::cloud::set_account(None);
                        let open = lock(&me.open).clone();
                        if let (Some(s), Some(n)) = (&gone, open) {
                            n.let_go(&s.engine).await;
                        }
                        me.discard_boxes();
                        let _ = account::forget(&me.place);
                        me.listener.signed_out();
                        return;
                    }
                    Ok(_) => {}
                    // Too many at once: everything is read again.
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        me.listener.changed(Vec::new(), true);
                        me.listener.files();
                    }
                    Err(_) => return,
                }
            }
        });
        let me = Arc::downgrade(self);
        self.rt.spawn(async move {
            let mut last = None;
            let mut of = None;
            while status.changed().await.is_ok() {
                let Some(me) = me.upgrade() else { return };
                let open = lock(&me.open).clone();
                let who = open.as_ref().and_then(|n| {
                    let id = n.cloud()?;
                    let st = status.borrow();
                    let s = st.notebooks.get(&id)?;
                    Some((id, s.members, s.role))
                });
                if who != of {
                    of = who;
                    if let (Some((id, ..)), Some(n)) = (who, open) {
                        // What this person may do is known by who writes too.
                        if n.see_role() {
                            me.listener.changed(Vec::new(), true);
                        }
                        me.members(id).await;
                    }
                }
                let now = me.look();
                if last.as_ref() != Some(&now) {
                    last = Some(now.clone());
                    me.listener.sync(now);
                }
                drop(me);
                // A change of every letter written is more than anybody reads.
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        });
    }

    fn look(&self) -> SyncNow {
        let say = |look, text: String| SyncNow { look, text };
        let open = lock(&self.open).clone();
        let signed = lock(&self.signed);
        let (Some(s), Some(n)) = (&*signed, &open) else { return say(SyncLook::Local, folio_i18n::tr!("mobile-sync-local")) };
        if let Some(e) = n.trouble() {
            return if e.is_offline() { say(SyncLook::Offline, folio_i18n::tr!("mobile-sync-offline")) } else { say(SyncLook::Failed, e.to_string()) };
        }
        let Some(id) = n.cloud() else { return say(SyncLook::Local, folio_i18n::tr!("mobile-sync-local")) };
        let st = s.engine.status().borrow().clone();
        let of = st.notebooks.get(&id);
        if let Some(p) = of.and_then(|n| n.error.as_ref().map(|_| n.problem.clone())) {
            return say(SyncLook::Failed, error::problem_text(p.as_ref()));
        }
        match &st.state {
            SyncState::Offline { .. } => say(SyncLook::Offline, folio_i18n::tr!("mobile-sync-offline")),
            SyncState::Error { problem, .. } => say(SyncLook::Failed, error::problem_text(Some(problem))),
            _ if of.is_some_and(|n| n.caught_up && n.pending_changes == 0) => say(SyncLook::Done, folio_i18n::tr!("mobile-sync-done")),
            _ => say(SyncLook::Working, folio_i18n::tr!("mobile-sync-working")),
        }
    }

    fn bring(&self, account: &Account, id: Uuid, password: Option<&Zeroizing<String>>) -> Result<notebooks::NotebookInfo> {
        if let Some((_, n)) = self.here().into_iter().find(|(l, _)| *l == Some(id)) {
            return Ok(n);
        }
        // It was taken off this phone not long ago: less to bring.
        if let Some(n) = self.unshelve(id) {
            return Ok(n);
        }
        let row = self.rt.block_on(account.notebooks())?.into_iter().find(|c| c.id == id).context("the notebook is gone")?;
        let name = row.name.unwrap_or_else(|| folio_i18n::tr!("data-notebooks-synced-name"));
        let made = notebooks::create(&joining(&self.data), &name).map_err(anyhow::Error::from)?;
        let r = (|| -> Res<notebooks::NotebookInfo> {
            let unlock = password.map(|p| Unlock::Password(p.as_bytes()));
            let store = self.rt.block_on(account.join(id, unlock, &made.db, notebook::opts("folio-sync")))?;
            // Nobody else has it once it is down.
            let mut store = Arc::try_unwrap(store).map_err(|_| anyhow::anyhow!("the notebook is still in use"))?.into_inner().unwrap_or_else(PoisonError::into_inner);
            if let (true, Some(p)) = (row.own_password, password) {
                store = store.encrypt_notebook(p)?;
            }
            store.checkpoint()?;
            drop(store);
            notebook::write_link(&made.dir, id);
            let dir = notebooks::notebooks_dir(&self.data).join(&made.id);
            std::fs::create_dir_all(notebooks::notebooks_dir(&self.data))?;
            std::fs::rename(&made.dir, &dir)?;
            Ok(notebooks::NotebookInfo { db: dir.join("notebook.db"), dir, ..made.clone() })
        })();
        if r.is_err() {
            let _ = std::fs::remove_dir_all(&made.dir);
        }
        Ok(r?)
    }

    fn open(self: &Arc<Self>, n: notebooks::NotebookInfo, password: Option<Zeroizing<String>>) -> Result<Arc<Notebook>> {
        self.open_as(
            n,
            |n| match &password {
                Some(p) => folio_store::Store::open_with_password(&n.db, notebook::opts("folio-phone"), p),
                None => folio_store::Store::open(&n.db, notebook::opts("folio-phone")),
            },
            password.clone(),
        )
    }

    /// The notebook and, with a password, the key that opens it without it.
    fn create(self: &Arc<Self>, name: String, password: Option<Zeroizing<String>>) -> Result<(Arc<Notebook>, String)> {
        let n = notebooks::create(&self.data, name.trim()).map_err(anyhow::Error::from)?;
        let made = folio_store::Store::create(&n.db, notebook::opts("folio-phone")).and_then(|mut s| {
            s.create_page(None, &folio_i18n::tr!("shell-misc-welcome-page"))?;
            Ok(match &password {
                Some(p) => s.encrypt_notebook(p)?.add_recovery_key()?.to_text().to_string(),
                None => String::new(),
            })
        });
        match made {
            Ok(key) => Ok((self.open(n, password)?, key)),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&n.dir);
                Err(e.into())
            }
        }
    }

    fn open_as(self: &Arc<Self>, n: notebooks::NotebookInfo, store: impl FnOnce(&notebooks::NotebookInfo) -> anyhow::Result<folio_store::Store>, password: Option<Zeroizing<String>>) -> Result<Arc<Notebook>> {
        // The one that is open stays when this one does not open.
        let store = store(&n).map_err(|e| if folio_store::rescue::is_damage(&e) { Problem::Damaged { text: folio_i18n::tr!("data-rescue-damaged") } } else { e.into() })?;
        let n = Notebook::open(self, n, store, password)?;
        notebooks::touch(n.info());
        self.close();
        *lock(&self.open) = Some(n.clone());
        n.sync();
        n.tidy();
        self.listener.sync(self.look());
        Ok(n)
    }

    fn close(&self) {
        let Some(n) = lock(&self.open).take() else { return };
        self.nobody_here();
        n.learn_over();
        n.last_versions();
        let signed = lock(&self.signed).as_ref().map(|s| (s.account.clone(), s.engine.clone()));
        if let Some((a, e)) = signed {
            self.rt.block_on(async {
                n.let_go(&e).await;
                if n.key().is_some() && n.cloud().is_some() && !n.is_out() && self.locked_sync() {
                    n.box_up(&a, &e).await;
                }
            });
        }
    }
}
