//! «Calendario del sistema»: read the calendars the operating system already has (the Mac's Calendar,
//! Windows' appointment store, GNOME's Evolution Data Server), with whatever accounts the user added
//! there (an Exchange account a company does not let Folio sign in to, iCloud, Google...). Read only:
//! Folio never writes to the system's calendars.
//!
//! One interface, [`Backend`], with one implementation per system in `syscal/{macos,windows,linux}.rs`
//! (and `none.rs` elsewhere), plus a fake for tests and debug runs (`FOLIO_FAKE_SYSCAL=<json file>`,
//! see [`Fake`]). [`SystemProvider`] turns a backend into a [`CalendarProvider`] that the account code
//! (`cal_accounts`) treats like any other account: one «account» per notebook, one source per system
//! calendar the user chose, synced whole every few minutes. It has no secret: the system's permission
//! is the only key.
//!
//! Backends block (the system's answer, the permission prompt): call them off the UI thread.
//!
//! Privacy: nothing read here is logged (titles, notes, places, attendees). Errors carry only the
//! system's error code or a fixed text.

use folio_i18n::tr;
use std::sync::Arc;

use folio_core::calendar::{
    Account, CalendarProvider, Caps, Credentials, Delta, ExternalItem, FetchError, FetchErrorKind, Fetched, ItemData, ItemKind, RemoteCalendar, Source, SyncState, SyncStatus,
};
use serde::Deserialize;

#[cfg(target_os = "linux")]
#[path = "syscal/linux.rs"]
mod sys;
#[cfg(target_os = "macos")]
#[path = "syscal/macos.rs"]
mod sys;
#[cfg(windows)]
#[path = "syscal/windows.rs"]
mod sys;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
#[path = "syscal/none.rs"]
mod sys;

/// The provider id stored with the account and its sources.
pub const PROVIDER: &str = "system";

/// The same calendars, read on another computer of the person, who chose to see them here too.
pub const FAR: &str = folio_store::CAL_SYSTEM_FAR;

/// How far back and ahead events are read at each sync, in days. Systems that expand repeating events
/// themselves (EventKit, Windows) need a finite window; EventKit refuses spans over four years.
pub const PAST_DAYS: i64 = 180;
pub const AHEAD_DAYS: i64 = 400;

/// Whether `provider` is the system calendar of another computer: shown, never read here.
pub fn is_far(provider: &str) -> bool {
    provider == FAR
}

/// Whether the events of `provider` are read on another device or by somebody else: here they are only shown.
pub fn elsewhere(provider: &str) -> bool {
    is_far(provider) || provider == folio_store::CAL_JOINT
}

/// The provider an event is known by everywhere, so that its meeting is the same on every computer.
pub fn everywhere(provider: &str) -> &str {
    if is_far(provider) { PROVIDER } else { provider }
}

/// Whether `provider` is the system calendar.
pub fn is_system(provider: &str) -> bool {
    provider == PROVIDER
}

// ------------------------------------------------------------------ the backend interface

/// Where Folio stands with the system's calendar permission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Access {
    /// Never asked: [`Backend::request`] shows the system's prompt.
    NotAsked,
    Granted,
    /// The user said no (or turned it off later in the system's privacy settings).
    Denied,
    /// A policy (parental controls, MDM, a group policy) does not let the user grant it.
    Restricted,
    /// This system has nothing to read, or the calendar service is missing or failed (Linux without
    /// Evolution Data Server; Windows without package identity, where that is required). The text is
    /// for the user (Spanish), never contains calendar data.
    Unavailable(String),
}

/// One calendar of the system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SysCalendar {
    /// The system's stable id for it (EventKit `calendarIdentifier`, Windows `LocalId`, EDS source UID).
    pub id: String,
    pub name: String,
    /// `#RRGGBB`, when the system gives one.
    pub color: Option<String>,
    /// The account it belongs to, as the system names it («Exchange», «iCloud», «user@example.org»),
    /// so two «Calendario» can be told apart. `None`: local or unknown.
    pub account: Option<String>,
}

/// One event (or one occurrence of a repeating event) of a system calendar.
///
/// `id` is stable across syncs and unique within the calendar. Backends that expand repeating events
/// (EventKit, Windows) give one `SysEvent` per occurrence, with `data.rrule == None` and an id like
/// `<event id>@<original start, Unix ms>`; backends that read iCalendar (EDS) may give the series once,
/// with its `rrule` and `exdates`, and its changed occurrences as `<uid>#<suffix>` items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SysEvent {
    pub id: String,
    pub data: ItemData,
}

/// Why reading failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SysError {
    /// The permission is missing (never asked, denied, restricted, revoked).
    NoAccess,
    /// The calendar no longer exists on the system.
    CalendarGone,
    /// Anything else; the text is for the user and never contains calendar data (an error code is fine).
    Failed(String),
}

/// The operating system's calendar store. Every method may block; never call them on the UI thread.
pub trait Backend: Send + Sync {
    /// The current permission, without asking.
    fn access(&self) -> Access;
    /// Ask for read access (EventKit: full access, as it has no read-only access) and wait for the
    /// answer. Shows the system's prompt only when never asked; otherwise returns [`Backend::access`].
    fn request(&self) -> Access;
    /// Every calendar the system has (events only: no reminder lists, no task lists).
    fn calendars(&self) -> Result<Vec<SysCalendar>, SysError>;
    /// The events of one calendar that overlap `[from_ms, to_ms)` (Unix ms).
    fn events(&self, calendar_id: &str, from_ms: i64, to_ms: i64) -> Result<Vec<SysEvent>, SysError>;
    /// Open the system's privacy settings for calendars, if the system has such a page. `false`: none.
    fn open_settings(&self) -> bool;
}

/// The backend of this build: the fake when `FOLIO_FAKE_SYSCAL` names a file (debug builds only),
/// the system's otherwise.
pub fn backend() -> Arc<dyn Backend> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("FOLIO_FAKE_SYSCAL").filter(|v| !v.is_empty()) {
        return Arc::new(Fake::from_file(std::path::Path::new(&path)));
    }
    static SYS: std::sync::OnceLock<Arc<dyn Backend>> = std::sync::OnceLock::new();
    SYS.get_or_init(|| Arc::new(sys::Sys::new())).clone()
}

// ------------------------------------------------------------------ the provider

/// The system calendar as an account provider: read only, no sign-in, no secret.
pub struct SystemProvider {
    backend: Arc<dyn Backend>,
}

impl SystemProvider {
    pub fn new(backend: Arc<dyn Backend>) -> Self {
        Self { backend }
    }
}

fn now_ms() -> i64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn sys_error_value(e: &SysError) -> crate::diag::Value {
    match e {
        SysError::NoAccess => "no permission".into(),
        SysError::CalendarGone => "the calendar no longer exists".into(),
        // The backends' texts are error codes and fixed sentences, never calendar data.
        SysError::Failed(m) => crate::diag::text(m),
    }
}

/// The message shown when the permission is missing.
pub fn no_access() -> String {
    tr!("cal-syscal-no-access")
}

/// Whether a stored error message is the «no permission» one, in either interface language.
pub fn is_no_access(msg: &str) -> bool {
    [folio_i18n::Lang::Es, folio_i18n::Lang::En].iter().any(|l| folio_i18n::tr_in(*l, "cal-syscal-no-access", None) == msg)
}

pub fn fetch_error(e: SysError) -> FetchError {
    match e {
        SysError::NoAccess => FetchError::new(FetchErrorKind::Auth, no_access()),
        SysError::CalendarGone => FetchError::new(FetchErrorKind::NotFound, tr!("cal-syscal-gone")),
        SysError::Failed(m) => FetchError::new(FetchErrorKind::Other, m),
    }
}

/// The permission as a fixed word, for the log.
fn access_word(a: &Access) -> &'static str {
    match a {
        Access::NotAsked => "not asked",
        Access::Granted => "granted",
        Access::Denied => "denied",
        Access::Restricted => "restricted by policy",
        Access::Unavailable(_) => "unavailable",
    }
}

fn backend_word() -> &'static str {
    if cfg!(target_os = "macos") {
        "EventKit"
    } else if cfg!(windows) {
        "WinRT appointment store"
    } else if cfg!(target_os = "linux") {
        "Evolution Data Server"
    } else {
        "none"
    }
}

/// The error for a permission that is not granted, in the provider's terms.
pub fn access_error(a: &Access) -> Option<FetchError> {
    match a {
        Access::Granted => None,
        Access::NotAsked | Access::Denied => Some(FetchError::new(FetchErrorKind::Auth, no_access())),
        Access::Restricted => Some(FetchError::new(FetchErrorKind::Auth, tr!("cal-syscal-restricted"))),
        Access::Unavailable(m) => Some(FetchError::new(FetchErrorKind::Config, m.clone())),
    }
}

/// A system calendar as the account code lists it: never writable from Folio.
pub fn remote_calendar(c: &SysCalendar) -> RemoteCalendar {
    let name = match &c.account {
        Some(a) if !a.is_empty() && a != &c.name => format!("{} · {}", c.name, a),
        _ => c.name.clone(),
    };
    RemoteCalendar { id: c.id.clone(), name, color: c.color.clone(), writable: false, is_primary: false, change_tag: None }
}

/// A system event as a cached item: read only, synced.
pub fn external_item(e: SysEvent) -> ExternalItem {
    let mut data = e.data;
    data.raw = None;
    ExternalItem { external_id: e.id, kind: ItemKind::Event, data, editable: false, sync: SyncStatus::Synced }
}

/// The window read at each sync around `now_ms`.
pub fn window(now_ms: i64) -> (i64, i64) {
    const DAY: i64 = 86_400_000;
    (now_ms - PAST_DAYS * DAY, now_ms + AHEAD_DAYS * DAY)
}

impl CalendarProvider for SystemProvider {
    fn id(&self) -> &'static str {
        PROVIDER
    }
    fn label(&self) -> &'static str {
        folio_i18n::tr_static!("cal-syscal-label")
    }
    fn validate(&self, _config: &serde_json::Value) -> Result<(), FetchError> {
        Ok(())
    }
    fn fetch(&self, _source: &Source) -> Result<Fetched, FetchError> {
        Err(FetchError::new(FetchErrorKind::Config, tr!("cal-syscal-as-account")))
    }
    fn capabilities(&self) -> Caps {
        Caps { accounts: true, ..Caps::default() }
    }
    /// Checks the permission (asks for it when never asked). The account keeps the system's name.
    fn discover(&self, account: &Account, _cred: &Credentials) -> Result<Account, FetchError> {
        let access = self.backend.request();
        crate::diag::info(
            "calendar: system calendar permission",
            &[("system", backend_word().into()), ("permission", access_word(&access).into()), ("detail", if let Access::Unavailable(m) = &access { Some(crate::diag::text(m)) } else { None }.into())],
        );
        if let Some(e) = access_error(&access) {
            return Err(e);
        }
        let mut a = account.clone();
        if a.display.is_empty() {
            a.display = crate::wording::system_calendar_name().into();
        }
        Ok(a)
    }
    fn list_calendars(&self, _account: &Account, _cred: &Credentials) -> Result<Vec<RemoteCalendar>, FetchError> {
        let access = self.backend.access();
        if let Some(e) = access_error(&access) {
            crate::diag::warn("calendar: cannot list the system calendars", &[("system", backend_word().into()), ("permission", access_word(&access).into())]);
            return Err(e);
        }
        let cals = self.backend.calendars().map_err(|e| {
            crate::diag::warn("calendar: the system did not give its calendars", &[("system", backend_word().into()), ("error", sys_error_value(&e))]);
            fetch_error(e)
        })?;
        crate::diag::debug("calendar: system calendars listed", &[("system", backend_word().into()), ("n", cals.len().into())]);
        Ok(cals.iter().map(remote_calendar).collect())
    }
    /// The whole window, every time (the system's store is local and cheap to read).
    fn sync(&self, _account: &Account, calendar_id: &str, _state: &SyncState, _cred: &Credentials) -> Result<Delta, FetchError> {
        let access = self.backend.access();
        if let Some(e) = access_error(&access) {
            crate::diag::warn("calendar: no permission to read the system calendar", &[("system", backend_word().into()), ("permission", access_word(&access).into())]);
            return Err(e);
        }
        let (from, to) = window(now_ms());
        let t0 = web_time::Instant::now();
        let events = self.backend.events(calendar_id, from, to).map_err(|e| {
            crate::diag::warn("calendar: could not read the system events", &[("system", backend_word().into()), ("calendar", crate::diag::text(calendar_id)), ("error", sys_error_value(&e)), ("ms", crate::diag::since(t0))]);
            fetch_error(e)
        })?;
        crate::diag::debug("calendar: system events read", &[("system", backend_word().into()), ("events", events.len().into()), ("days_back", PAST_DAYS.into()), ("days_ahead", AHEAD_DAYS.into()), ("ms", crate::diag::since(t0))]);
        let items = events.into_iter().map(external_item).collect();
        Ok(Delta::full_from(Fetched { name: None, items, warnings: Vec::new() }))
    }
}

// ------------------------------------------------------------------ the fake

/// A backend read from a JSON file, for tests and debug runs (`FOLIO_FAKE_SYSCAL=<file>`):
///
/// ```json
/// { "access": "granted",            // "not_asked" (a request grants it) | "denied" | "restricted" | "unavailable"
///   "calendars": [ { "id": "c1", "name": "Trabajo", "color": "#3a7bd5", "account": "Exchange",
///                    "events": [ { "id": "e1", "title": "Reunión", "start": "2026-12-15T09:00:00Z",
///                                  "end": "2026-12-15T10:00:00Z", "location": "Sala 2", "notes": "" },
///                                { "id": "e2", "title": "Festivo", "date": "2026-12-25" } ] } ] }
/// ```
///
/// The file is read again at every call, so a test can change it while Folio runs (revoke the
/// permission, add an event, remove a calendar).
pub struct Fake {
    path: Option<std::path::PathBuf>,
    fixed: Option<FakeFile>,
    /// A «not asked» permission the fake user granted at the prompt, as the system would remember it.
    granted: std::sync::atomic::AtomicBool,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct FakeFile {
    #[serde(default)]
    pub access: String,
    #[serde(default)]
    pub calendars: Vec<FakeCalendar>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct FakeCalendar {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub account: Option<String>,
    #[serde(default)]
    pub events: Vec<FakeEvent>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct FakeEvent {
    pub id: String,
    pub title: String,
    /// RFC 3339 instant (timed event).
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub end: Option<String>,
    /// `YYYY-MM-DD` (all-day event, one day).
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub attendees: Vec<String>,
}

impl Fake {
    pub fn from_file(path: &std::path::Path) -> Self {
        Self { path: Some(path.to_path_buf()), fixed: None, granted: Default::default() }
    }
    #[cfg(test)]
    pub fn new(file: FakeFile) -> Self {
        Self { path: None, fixed: Some(file), granted: Default::default() }
    }
    fn read(&self) -> FakeFile {
        if let Some(f) = &self.fixed {
            return f.clone();
        }
        self.path
            .as_ref()
            .and_then(|p| folio_store::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }
    fn access_of(f: &FakeFile) -> Access {
        match f.access.as_str() {
            "granted" => Access::Granted,
            "denied" => Access::Denied,
            "restricted" => Access::Restricted,
            "unavailable" => Access::Unavailable(tr!("cal-syscal-none-here")),
            _ => Access::NotAsked,
        }
    }
}

fn parse_instant(s: &str) -> Option<i64> {
    // `YYYY-MM-DDTHH:MM:SSZ` only (the fake's own format).
    let s = s.strip_suffix('Z')?;
    let (d, t) = s.split_once('T')?;
    let day = parse_day(d)?;
    let mut hms = t.split(':').map(|x| x.parse::<i64>().ok());
    let (h, m, sec) = (hms.next()??, hms.next()??, hms.next().flatten().unwrap_or(0));
    Some(((day * 24 + h) * 60 + m) * 60_000 + sec * 1000)
}

fn parse_day(d: &str) -> Option<i64> {
    let mut p = d.split('-').map(|x| x.parse::<i64>().ok());
    Some(folio_core::calendar::date::days_from_civil(p.next()??, p.next()??, p.next()??))
}

impl FakeEvent {
    fn to_sys(&self) -> Option<SysEvent> {
        use folio_core::calendar::When;
        let (start, end) = if let Some(d) = &self.date {
            let day = parse_day(d)?;
            (When::Date(day), Some(When::Date(day + 1)))
        } else {
            let s = parse_instant(self.start.as_deref()?)?;
            (When::Instant(s), self.end.as_deref().and_then(parse_instant).map(When::Instant))
        };
        let mut data = ItemData::new(self.title.clone(), start, end);
        data.location = self.location.clone();
        data.notes = self.notes.clone();
        data.attendees = self.attendees.clone();
        Some(SysEvent { id: self.id.clone(), data })
    }
    fn span(&self) -> Option<(i64, i64)> {
        let e = self.to_sys()?;
        let ms = |w: folio_core::calendar::When| match w {
            folio_core::calendar::When::Date(d) => d * 86_400_000,
            folio_core::calendar::When::Instant(i) => i,
            folio_core::calendar::When::Floating(_) => 0,
        };
        let s = ms(e.data.start);
        Some((s, e.data.end.map(ms).unwrap_or(s)))
    }
}

impl Backend for Fake {
    fn access(&self) -> Access {
        match Self::access_of(&self.read()) {
            Access::NotAsked if self.granted.load(std::sync::atomic::Ordering::Relaxed) => Access::Granted,
            a => a,
        }
    }
    fn request(&self) -> Access {
        // The fake «user» says yes to the prompt; it is remembered while this process runs (the file is
        // not changed: a test that writes «denied» later still revokes it).
        if Self::access_of(&self.read()) == Access::NotAsked {
            self.granted.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.access()
    }
    fn calendars(&self) -> Result<Vec<SysCalendar>, SysError> {
        let f = self.read();
        if self.access() != Access::Granted {
            return Err(SysError::NoAccess);
        }
        Ok(f.calendars.iter().map(|c| SysCalendar { id: c.id.clone(), name: c.name.clone(), color: c.color.clone(), account: c.account.clone() }).collect())
    }
    fn events(&self, calendar_id: &str, from_ms: i64, to_ms: i64) -> Result<Vec<SysEvent>, SysError> {
        let f = self.read();
        if self.access() != Access::Granted {
            return Err(SysError::NoAccess);
        }
        let cal = f.calendars.iter().find(|c| c.id == calendar_id).ok_or(SysError::CalendarGone)?;
        Ok(cal
            .events
            .iter()
            .filter(|e| e.span().is_some_and(|(s, en)| s < to_ms && en.max(s + 1) > from_ms))
            .filter_map(FakeEvent::to_sys)
            .collect())
    }
    fn open_settings(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::calendar::{Change, When};

    fn fake(access: &str) -> Arc<dyn Backend> {
        let now = now_ms();
        let day = now.div_euclid(86_400_000);
        let iso = |ms: i64| {
            let d = ms.div_euclid(86_400_000);
            let (y, m, dd) = civil(d);
            let s = ms.rem_euclid(86_400_000) / 1000;
            format!("{y:04}-{m:02}-{dd:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
        };
        let (y, m, d) = civil(day + 3);
        Arc::new(Fake::new(FakeFile {
            access: access.into(),
            calendars: vec![
                FakeCalendar {
                    id: "c1".into(),
                    name: "Calendario".into(),
                    color: Some("#3a7bd5".into()),
                    account: Some("Exchange".into()),
                    events: vec![
                        FakeEvent { id: "e1".into(), title: "Reunión".into(), start: Some(iso(now + 3_600_000)), end: Some(iso(now + 7_200_000)), ..Default::default() },
                        FakeEvent { id: "e2".into(), title: "Festivo".into(), date: Some(format!("{y:04}-{m:02}-{d:02}")), ..Default::default() },
                        // Out of the window: not read.
                        FakeEvent { id: "old".into(), title: "Antigua".into(), date: Some("2001-01-01".into()), ..Default::default() },
                    ],
                },
                FakeCalendar { id: "c2".into(), name: "Calendario".into(), account: None, ..Default::default() },
            ],
        }))
    }

    fn civil(z: i64) -> (i64, i64, i64) {
        let z = z + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        (yoe + era * 400 + i64::from(m <= 2), m, d)
    }

    fn account() -> Account {
        Account { id: "acc_1".into(), provider: PROVIDER.into(), display: String::new(), config: serde_json::json!({}) }
    }

    #[test]
    fn lists_read_only_calendars_named_with_their_account() {
        let p = SystemProvider::new(fake("granted"));
        let cred = Credentials::new("", "");
        let a = p.discover(&account(), &cred).unwrap();
        assert!(!a.display.is_empty());
        let cals = p.list_calendars(&a, &cred).unwrap();
        assert_eq!(cals.len(), 2);
        assert_eq!(cals[0].name, "Calendario · Exchange");
        assert_eq!(cals[1].name, "Calendario");
        assert!(cals.iter().all(|c| !c.writable));
        assert!(!p.capabilities().write && p.capabilities().accounts);
    }

    #[test]
    fn sync_gives_the_window_whole_and_read_only() {
        let p = SystemProvider::new(fake("granted"));
        let d = p.sync(&account(), "c1", &SyncState(None), &Credentials::new("", "")).unwrap();
        assert!(d.full);
        let items: Vec<&ExternalItem> = d.changes.iter().filter_map(|c| if let Change::Upsert { item, .. } = c { Some(item) } else { None }).collect();
        assert_eq!(items.len(), 2, "the old event is outside the window");
        assert!(items.iter().all(|i| !i.editable && i.sync == SyncStatus::Synced && i.data.raw.is_none()));
        assert!(items.iter().any(|i| i.external_id == "e2" && matches!(i.data.start, When::Date(_))));
        assert_eq!(p.sync(&account(), "nope", &SyncState(None), &Credentials::new("", "")).unwrap_err().kind, FetchErrorKind::NotFound);
    }

    #[test]
    fn a_missing_permission_is_an_auth_error_and_never_asked_asks() {
        let cred = Credentials::new("", "");
        for access in ["denied", "restricted"] {
            let p = SystemProvider::new(fake(access));
            assert_eq!(p.discover(&account(), &cred).unwrap_err().kind, FetchErrorKind::Auth, "{access}");
            assert_eq!(p.sync(&account(), "c1", &SyncState(None), &cred).unwrap_err().kind, FetchErrorKind::Auth, "{access}");
        }
        let p = SystemProvider::new(fake("unavailable"));
        assert_eq!(p.discover(&account(), &cred).unwrap_err().kind, FetchErrorKind::Config);
        // Never asked: discovering shows the prompt (the fake grants it), and the grant lasts.
        let p = SystemProvider::new(fake("not_asked"));
        assert!(p.list_calendars(&account(), &cred).is_err());
        assert!(p.discover(&account(), &cred).is_ok());
        assert_eq!(p.list_calendars(&account(), &cred).unwrap().len(), 2);
    }

    #[test]
    fn the_fake_reads_its_file_again_at_every_call() {
        let dir = std::env::temp_dir().join(format!("folio-syscal-{}", std::process::id()));
        folio_store::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cal.json");
        folio_store::fs::write(&path, r#"{"access":"granted","calendars":[{"id":"a","name":"A"}]}"#).unwrap();
        let f = Fake::from_file(&path);
        assert_eq!(f.calendars().unwrap().len(), 1);
        folio_store::fs::write(&path, r#"{"access":"denied"}"#).unwrap();
        assert_eq!(f.calendars().unwrap_err(), SysError::NoAccess);
        let _ = folio_store::fs::remove_dir_all(&dir);
    }

    #[test]
    fn this_systems_backend_answers_without_panicking() {
        // No prompt: only the status. On a runner it is «not asked», «denied» or «unavailable».
        let _ = sys::Sys::new().access();
    }
}
