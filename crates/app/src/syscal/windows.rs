//! «Calendario de Windows»: the system's appointment store (`Windows.ApplicationModel.Appointments`),
//! with the calendars of the accounts added to Windows (Settings › Accounts › Email & accounts, the
//! classic Mail and Calendar app) and of the apps that write to the store. The new Outlook does not
//! feed this store; what it does not put there Folio cannot see. Read only.
//!
//! Microsoft:
//! - https://learn.microsoft.com/uwp/api/windows.applicationmodel.appointments.appointmentmanager.requeststoreasync
//! - https://learn.microsoft.com/uwp/api/windows.applicationmodel.appointments.appointmentstoreaccesstype
//! - https://learn.microsoft.com/uwp/api/windows.applicationmodel.appointments.appointmentstore.findappointmentsasync
//!   («For performance reasons, FindAppointmentsAsync will not load most properties»: every property
//!   read below is listed in `FetchProperties`).
//! - https://learn.microsoft.com/uwp/api/windows.applicationmodel.appointments.findappointmentsoptions
//! - https://learn.microsoft.com/windows/apps/package-and-deploy/app-capability-declarations
//!   (`appointments`, `appointmentsSystem`).
//!
//! Package identity. Every page of the API lists the `appointmentsSystem` capability, and capabilities
//! are declared in a package manifest; Folio is an unpackaged exe (Inno Setup). Microsoft also says that
//! most capabilities only gate AppContainer apps and that a medium-IL (full trust) process «is already
//! running as the user». Whether the store opens for an unpackaged exe is not documented either way, so
//! both outcomes are handled: without identity (`Package::Current()` fails) a refusal is reported as
//! [`Access::Unavailable`] with a text that says why, never as «denied» (there is no prompt and no
//! privacy toggle for Folio to point the user to); with identity it is [`Access::Denied`]. The CI probe
//! (`real_system_calendar_probe`) prints which way it went on a real Windows.
//!
//! Threads: every call runs on a short-lived thread of its own, joined into the multithreaded
//! apartment, and the caller waits with a timeout, so a store that never answers cannot hang Folio (the
//! stuck thread is left behind; it ends if the store ever answers). Nothing is cached between calls:
//! the user can toggle Settings › Privacy › Calendar at any time.
//!
//! «Solo compila» on the owner's PC until he tries it; the CI probe only shows whether the store opens.

use std::sync::mpsc;
use std::time::Duration;

use windows::ApplicationModel::Appointments::{
    Appointment, AppointmentCalendar, AppointmentDetailsKind, AppointmentManager, AppointmentParticipantRole, AppointmentProperties, AppointmentStore, AppointmentStoreAccessType, FindAppointmentsOptions,
};
use windows::Foundation::{DateTime, TimeSpan};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
use windows::core::HSTRING;

use folio_core::calendar::{ItemData, When};

use super::{Access, Backend, SysCalendar, SysError, SysEvent};

/// How long `request()` waits: a packaged Folio may show the consent prompt, and the user may take a while.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(300);
/// How long `access()`, `calendars()` and `events()` wait for the store.
const QUICK_TIMEOUT: Duration = Duration::from_secs(20);
/// `events()` reads up to 400 days of expanded occurrences: give it longer.
const EVENTS_TIMEOUT: Duration = Duration::from_secs(60);
/// The most occurrences read from one calendar in one window.
const MAX_EVENTS: u32 = 50_000;

const E_ACCESSDENIED: i32 = 0x8007_0005_u32 as i32;
/// What `windows-core` reports when a WinRT call returned null (a refused `RequestStoreAsync`, a
/// calendar id that no longer exists).
const NULL_RESULT: i32 = 0;

pub struct Sys;

impl Sys {
    pub fn new() -> Self {
        Sys
    }
}

impl Default for Sys {
    fn default() -> Self {
        Self::new()
    }
}

// ------------------------------------------------------------------ threads and errors

/// Runs `f` on a thread of its own in the multithreaded apartment and waits at most `timeout`.
/// `None`: it did not answer in time.
fn run<T: Send + 'static>(timeout: Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new().name("folio-syscal".into()).spawn(move || {
        // A fresh thread: no apartment yet. RPC_E_CHANGED_MODE cannot happen here, but if anything
        // initialised it already the call fails harmlessly and the thread keeps its apartment.
        let inited = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();
        let out = f();
        let _ = tx.send(out);
        if inited {
            unsafe { RoUninitialize() };
        }
    });
    if spawned.is_err() {
        return None;
    }
    rx.recv_timeout(timeout).ok()
}

/// Whether this process has package identity (`Package.Current` throws without it,
/// APPMODEL_ERROR_NO_PACKAGE).
fn has_identity() -> bool {
    windows::ApplicationModel::Package::Current().is_ok()
}

/// The text shown when Windows refuses the store to a Folio without package identity.
fn no_identity_text() -> String {
    format!(
        "{} solo deja leer su calendario a las aplicaciones instaladas como paquete, y esta instalación de Folio todavía no lo es",
        crate::wording::system_name()
    )
}

fn code_text(code: i32) -> String {
    format!("El calendario del sistema dio un error (0x{:08X})", code as u32)
}

const NOT_ANSWERING: &str = "El calendario del sistema no responde";

fn sys_error(e: &windows::core::Error) -> SysError {
    match e.code().0 {
        E_ACCESSDENIED => SysError::NoAccess,
        c => SysError::Failed(code_text(c)),
    }
}

/// How opening the store went.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Opened {
    Yes,
    /// Refused: access denied or a null store.
    Refused(i32),
    Failed(i32),
}

fn open_store() -> Result<AppointmentStore, windows::core::Error> {
    AppointmentManager::RequestStoreAsync(AppointmentStoreAccessType::AllCalendarsReadOnly)?.join()
}

fn try_open(timeout: Duration) -> Option<Opened> {
    run(timeout, || match open_store() {
        Ok(_) => Opened::Yes,
        Err(e) if matches!(e.code().0, E_ACCESSDENIED | NULL_RESULT) => Opened::Refused(e.code().0),
        Err(e) => Opened::Failed(e.code().0),
    })
}

fn access_of(opened: Option<Opened>, identity: bool) -> Access {
    match opened {
        Some(Opened::Yes) => Access::Granted,
        Some(Opened::Refused(_)) if identity => Access::Denied,
        Some(Opened::Refused(_)) => Access::Unavailable(no_identity_text()),
        Some(Opened::Failed(c)) => Access::Unavailable(code_text(c)),
        None => Access::Unavailable(NOT_ANSWERING.into()),
    }
}

/// With package identity, the consent state of the `appointments` capability, read without asking
/// (`AppCapability.CheckAccess`, Windows 10 1903+). `None`: unknown (no identity, an older Windows, or
/// the API refused), or allowed: open the store to know.
/// https://learn.microsoft.com/uwp/api/windows.security.authorization.appcapabilityaccess.appcapability
fn capability_state() -> Option<Access> {
    use windows::Security::Authorization::AppCapabilityAccess::{AppCapability, AppCapabilityAccessStatus as S};
    let status = AppCapability::Create(&HSTRING::from("appointments")).and_then(|c| c.CheckAccess()).ok()?;
    match status {
        S::UserPromptRequired => Some(Access::NotAsked),
        S::DeniedByUser => Some(Access::Denied),
        S::DeniedBySystem => Some(Access::Restricted),
        S::NotDeclaredByApp => Some(Access::Unavailable("Esta instalación de Folio no declara el permiso del calendario".into())),
        _ => None,
    }
}

// ------------------------------------------------------------------ pure helpers

/// 100-ns ticks between 1601-01-01 (Windows' `DateTime` and `FILETIME` epoch) and 1970-01-01.
const EPOCH_TICKS: i64 = 116_444_736_000_000_000;
const TICKS_PER_MS: i64 = 10_000;
const TICKS_PER_DAY: i64 = 864_000_000_000;

/// A `DateTime`'s ticks as Unix milliseconds (rounded down).
fn ticks_to_ms(ticks: i64) -> i64 {
    (ticks - EPOCH_TICKS).div_euclid(TICKS_PER_MS)
}

/// Unix milliseconds as `DateTime` ticks.
fn ms_to_ticks(ms: i64) -> i64 {
    ms.saturating_mul(TICKS_PER_MS).saturating_add(EPOCH_TICKS)
}

/// `#rrggbb` from the channels of a `Windows.UI.Color` (alpha ignored).
fn hex_color(r: u8, g: u8, b: u8) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The id of one occurrence: `<appointment id>@<original start, Unix ms>`. Every occurrence gets the
/// suffix (single events too), as the store may not mark the unchanged occurrences of a series.
fn occurrence_id(id: &str, original_start_ms: i64) -> String {
    format!("{id}@{original_start_ms}")
}

/// The day span of an all-day appointment: `local_day` and `local_minute` are its start in local time
/// (the store keeps all-day appointments at local midnight); a start a few hours off midnight (a zone
/// change since it was written) rounds to the nearest day. The end is exclusive, at least a day later.
fn all_day_span(local_day: i64, local_minute: u32, duration_ticks: i64) -> (i64, i64) {
    let start = local_day + i64::from(local_minute >= 12 * 60);
    let days = ((duration_ticks + TICKS_PER_DAY / 2).div_euclid(TICKS_PER_DAY)).max(1);
    (start, start + days)
}

/// Reminder minutes before the start from a `TimeSpan` (negative or absurd ones are dropped).
fn reminder_minutes(ticks: i64) -> Option<u32> {
    if ticks < 0 {
        return None;
    }
    u32::try_from(ticks / (60 * 10_000_000)).ok()
}

/// Plain text from HTML notes, crudely: tags dropped (`<br>`, `</p>`, `</div>` and `</li>` become line
/// breaks), `<style>`/`<script>`/`<head>` contents dropped, the common entities decoded, blank runs
/// collapsed.
fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let mut rest = html;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let after = &rest[lt + 1..];
        let Some(gt) = after.find('>') else {
            rest = "";
            break;
        };
        let tag = after[..gt].trim().to_ascii_lowercase();
        let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        rest = &after[gt + 1..];
        if !tag.starts_with('/') && matches!(name.as_str(), "style" | "script" | "head" | "title") {
            let close = format!("</{name}");
            match rest.to_ascii_lowercase().find(&close) {
                Some(end) => {
                    let skip = rest[end..].find('>').map(|g| end + g + 1).unwrap_or(rest.len());
                    rest = &rest[skip..];
                }
                None => rest = "",
            }
            continue;
        }
        if matches!(name.as_str(), "br" | "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6") && (name == "br" || tag.starts_with('/')) {
            out.push('\n');
        }
    }
    out.push_str(rest);
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    let mut lines: Vec<String> = Vec::new();
    for line in decoded.replace("\r\n", "\n").replace('\r', "\n").lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() && lines.last().is_none_or(|l| l.is_empty()) {
            continue;
        }
        lines.push(line);
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

// ------------------------------------------------------------------ reading

/// The local date (day count) and minute of the day of a `DateTime`, in the user's time zone with the
/// daylight rules of that date.
fn local_day_minute(ticks: i64) -> Option<(i64, u32)> {
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    unsafe {
        FileTimeToSystemTime(&ft, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
    }
    let day = folio_core::calendar::date::days_from_civil(i64::from(local.wYear), i64::from(local.wMonth), i64::from(local.wDay));
    Some((day, u32::from(local.wHour) * 60 + u32::from(local.wMinute)))
}

fn find_options() -> windows::core::Result<FindAppointmentsOptions> {
    let opts = FindAppointmentsOptions::new()?;
    let props = opts.FetchProperties()?;
    for p in [
        AppointmentProperties::Subject()?,
        AppointmentProperties::Location()?,
        AppointmentProperties::StartTime()?,
        AppointmentProperties::Duration()?,
        AppointmentProperties::AllDay()?,
        AppointmentProperties::Reminder()?,
        AppointmentProperties::Details()?,
        AppointmentProperties::DetailsKind()?,
        AppointmentProperties::OriginalStartTime()?,
        AppointmentProperties::IsCanceledMeeting()?,
        AppointmentProperties::Uri()?,
        AppointmentProperties::Invitees()?,
    ] {
        props.Append(&p)?;
    }
    // The user chose this calendar: read it even if it is hidden in the system's own app.
    opts.SetIncludeHidden(true)?;
    opts.SetMaxCount(MAX_EVENTS)?;
    Ok(opts)
}

/// One appointment (one occurrence) as a Folio event. `None`: skipped (a cancelled meeting — Folio has
/// no «cancelled» state and would offer to join and record it — or one without an id).
fn to_event(a: &Appointment) -> Option<SysEvent> {
    if a.IsCanceledMeeting().unwrap_or(false) {
        return None;
    }
    let id = a.LocalId().map(|s| s.to_string()).ok().filter(|s| !s.is_empty()).or_else(|| a.RoamingId().map(|s| s.to_string()).ok().filter(|s| !s.is_empty()))?;
    let start_ticks = a.StartTime().ok()?.UniversalTime;
    let duration = a.Duration().map(|d| d.Duration).unwrap_or(0).max(0);
    let original = a.OriginalStartTime().and_then(|r| r.Value()).map(|d| d.UniversalTime).unwrap_or(start_ticks);
    let (start, end) = if a.AllDay().unwrap_or(false) {
        let (day, minute) = local_day_minute(start_ticks).unwrap_or_else(|| {
            let ms = ticks_to_ms(start_ticks);
            (ms.div_euclid(86_400_000), (ms.rem_euclid(86_400_000) / 60_000) as u32)
        });
        let (s, e) = all_day_span(day, minute, duration);
        (When::Date(s), When::Date(e))
    } else {
        let s = ticks_to_ms(start_ticks);
        (When::Instant(s), When::Instant(s + duration / TICKS_PER_MS))
    };
    let mut data = ItemData::new(a.Subject().map(|s| s.to_string()).unwrap_or_default(), start, Some(end));
    data.location = a.Location().map(|s| s.to_string()).unwrap_or_default();
    let details = a.Details().map(|s| s.to_string()).unwrap_or_default();
    data.notes = if a.DetailsKind().is_ok_and(|k| k == AppointmentDetailsKind::Html) { html_to_text(&details) } else { details.trim().to_string() };
    if let Some(m) = a.Reminder().and_then(|r| r.Value()).ok().and_then(|t| reminder_minutes(t.Duration)) {
        data.alarms = vec![m];
    }
    data.url = a.Uri().and_then(|u| u.AbsoluteUri()).map(|s| s.to_string()).ok().filter(|u| u.starts_with("https://") || u.starts_with("http://"));
    // The people invited (rooms and equipment left out): their names, else their addresses.
    if let Ok(list) = a.Invitees() {
        for p in list {
            if p.Role().is_ok_and(|r| r == AppointmentParticipantRole::Resource) {
                continue;
            }
            let name = p.DisplayName().map(|s| s.to_string()).unwrap_or_default();
            let name = if name.trim().is_empty() { p.Address().map(|s| s.to_string()).unwrap_or_default() } else { name };
            let name = name.trim().to_string();
            if !name.is_empty() && !data.attendees.contains(&name) {
                data.attendees.push(name);
            }
        }
    }
    Some(SysEvent { id: occurrence_id(&id, ticks_to_ms(original)), data })
}

fn read_calendars() -> Result<Vec<SysCalendar>, SysError> {
    let store = open_store().map_err(|e| if e.code().0 == NULL_RESULT { SysError::NoAccess } else { sys_error(&e) })?;
    let cals = store.FindAppointmentCalendarsAsync().and_then(|op| op.join()).map_err(|e| sys_error(&e))?;
    let mut out = Vec::new();
    for c in &cals {
        let Some(id) = c.LocalId().ok().map(|s| s.to_string()).filter(|s| !s.is_empty()) else { continue };
        let color = c.DisplayColor().ok().map(|k| hex_color(k.R, k.G, k.B));
        let account = c.SourceDisplayName().ok().map(|s| s.to_string()).filter(|s| !s.trim().is_empty());
        out.push(SysCalendar { id, name: c.DisplayName().map(|s| s.to_string()).unwrap_or_default(), color, account });
    }
    Ok(out)
}

fn read_events(calendar_id: &str, from_ms: i64, to_ms: i64) -> Result<Vec<SysEvent>, SysError> {
    if to_ms <= from_ms {
        return Ok(Vec::new());
    }
    let store = open_store().map_err(|e| if e.code().0 == NULL_RESULT { SysError::NoAccess } else { sys_error(&e) })?;
    let cal: AppointmentCalendar = match store.GetAppointmentCalendarAsync(&HSTRING::from(calendar_id)).and_then(|op| op.join()) {
        Ok(c) => c,
        Err(e) if e.code().0 == NULL_RESULT => return Err(SysError::CalendarGone),
        Err(e) => return Err(sys_error(&e)),
    };
    let opts = find_options().map_err(|e| sys_error(&e))?;
    let start = DateTime { UniversalTime: ms_to_ticks(from_ms) };
    let length = TimeSpan { Duration: (to_ms - from_ms).saturating_mul(TICKS_PER_MS) };
    let found = cal.FindAppointmentsAsyncWithOptions(start, length, &opts).and_then(|op| op.join()).map_err(|e| sys_error(&e))?;
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for a in &found {
        let Some(mut e) = to_event(&a) else { continue };
        // Ids must be unique in the calendar: a second item with the same id and start gets a suffix.
        if !seen.insert(e.id.clone()) {
            let mut n = 2;
            while !seen.insert(format!("{}#{n}", e.id)) {
                n += 1;
            }
            e.id = format!("{}#{n}", e.id);
        }
        out.push(e);
    }
    Ok(out)
}

// ------------------------------------------------------------------ the backend

impl Backend for Sys {
    /// Windows has no «status without asking» for this store. With package identity the capability's
    /// consent state answers it (`UserPromptRequired` is «not asked», without opening anything, so no
    /// prompt can appear from here). Without identity there is no prompt at all, so opening the store
    /// with a short timeout is the answer.
    fn access(&self) -> Access {
        let identity = has_identity();
        if identity && let Some(a) = capability_state() {
            return a;
        }
        access_of(try_open(QUICK_TIMEOUT), identity)
    }

    fn request(&self) -> Access {
        let identity = has_identity();
        if identity {
            match capability_state() {
                Some(Access::NotAsked) | None => {}
                Some(a) => return a,
            }
        }
        access_of(try_open(REQUEST_TIMEOUT), identity)
    }

    fn calendars(&self) -> Result<Vec<SysCalendar>, SysError> {
        run(QUICK_TIMEOUT, read_calendars).unwrap_or_else(|| Err(SysError::Failed(NOT_ANSWERING.into())))
    }

    fn events(&self, calendar_id: &str, from_ms: i64, to_ms: i64) -> Result<Vec<SysEvent>, SysError> {
        let id = calendar_id.to_string();
        run(EVENTS_TIMEOUT, move || read_events(&id, from_ms, to_ms)).unwrap_or_else(|| Err(SysError::Failed(NOT_ANSWERING.into())))
    }

    /// Settings › Privacy & security › Calendar.
    fn open_settings(&self) -> bool {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let (verb, uri) = (wide("open"), wide("ms-settings:privacy-calendar"));
        // ShellExecuteW returns a value above 32 on success.
        let r = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), uri.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
        r as isize > 32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_and_unix_ms() {
        assert_eq!(ticks_to_ms(EPOCH_TICKS), 0);
        // 2026-12-15T09:00:00Z
        let ms = (folio_core::calendar::date::days_from_civil(2026, 12, 15) * 24 + 9) * 3_600_000;
        assert_eq!(ticks_to_ms(ms_to_ticks(ms)), ms);
        assert_eq!(ms_to_ticks(ms), ms * 10_000 + 116_444_736_000_000_000);
        // Before 1970 rounds down, sub-millisecond ticks are dropped.
        assert_eq!(ticks_to_ms(EPOCH_TICKS - 1), -1);
        assert_eq!(ticks_to_ms(EPOCH_TICKS + 9_999), 0);
        // 1601-01-01 itself.
        assert_eq!(ticks_to_ms(0), folio_core::calendar::date::days_from_civil(1601, 1, 1) * 86_400_000);
    }

    #[test]
    fn colours_and_ids() {
        assert_eq!(hex_color(0x3a, 0x7b, 0xd5), "#3a7bd5");
        assert_eq!(hex_color(0, 0, 0), "#000000");
        assert_eq!(occurrence_id("AAMkAG=", 1_765_789_200_000), "AAMkAG=@1765789200000");
    }

    #[test]
    fn all_day_spans() {
        let d = folio_core::calendar::date::days_from_civil(2026, 12, 25);
        assert_eq!(all_day_span(d, 0, TICKS_PER_DAY), (d, d + 1));
        assert_eq!(all_day_span(d, 0, 3 * TICKS_PER_DAY), (d, d + 3));
        // No duration, or a day that lost an hour to daylight saving: still whole days.
        assert_eq!(all_day_span(d, 0, 0), (d, d + 1));
        assert_eq!(all_day_span(d, 0, 2 * TICKS_PER_DAY - TICKS_PER_DAY / 24), (d, d + 2));
        // Written in another zone: 23:00 the day before is the 25th; 01:00 stays the 25th.
        assert_eq!(all_day_span(d - 1, 23 * 60, TICKS_PER_DAY), (d, d + 1));
        assert_eq!(all_day_span(d, 60, TICKS_PER_DAY), (d, d + 1));
    }

    #[test]
    fn reminders() {
        assert_eq!(reminder_minutes(15 * 60 * 10_000_000), Some(15));
        assert_eq!(reminder_minutes(0), Some(0));
        assert_eq!(reminder_minutes(-1), None);
    }

    #[test]
    fn html_notes_become_plain_text() {
        let html = "<html><head><style>p{color:red}</style></head><body><p>Hola&nbsp;<b>equipo</b></p><p>Orden:</p><ul><li>Uno &amp; dos</li><li>&lt;tres&gt;</li></ul><br><br><br><div>Fin</div><script>x()</script></body></html>";
        assert_eq!(html_to_text(html), "Hola equipo\nOrden:\nUno & dos\n<tres>\n\nFin");
        assert_eq!(html_to_text("sin etiquetas"), "sin etiquetas");
        assert_eq!(html_to_text("roto <b"), "roto");
    }

    #[test]
    fn refusals_without_identity_say_why() {
        assert_eq!(access_of(Some(Opened::Yes), false), Access::Granted);
        assert_eq!(access_of(Some(Opened::Refused(E_ACCESSDENIED)), true), Access::Denied);
        assert!(matches!(access_of(Some(Opened::Refused(E_ACCESSDENIED)), false), Access::Unavailable(t) if t.contains("paquete")));
        assert!(matches!(access_of(Some(Opened::Failed(0x8004_0154_u32 as i32)), false), Access::Unavailable(t) if t.contains("0x80040154")));
        assert!(matches!(access_of(None, false), Access::Unavailable(_)));
    }

    #[test]
    fn local_dates_round_trip_today() {
        // Whatever the runner's zone, the local date of «now» is within a day of the UTC date.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        let (day, minute) = local_day_minute(ms_to_ticks(now)).expect("the conversion works");
        assert!((day - now.div_euclid(86_400_000)).abs() <= 1);
        assert!(minute < 1440);
    }

    /// The real store of the machine that runs it (CI: `windows-latest`). Never fails for lack of access
    /// and never hangs; prints only how the request went and counts (never names or titles).
    /// `cargo test -p folio-app --bin folio -- --ignored --nocapture real_system_calendar_probe`
    #[test]
    #[ignore]
    fn real_system_calendar_probe() {
        let identity = has_identity();
        println!("syscal probe: package identity: {identity}");
        if identity {
            println!("syscal probe: capability state: {:?}", capability_state());
        } else {
            let cap = run(QUICK_TIMEOUT, || {
                use windows::Security::Authorization::AppCapabilityAccess::AppCapability;
                match AppCapability::Create(&HSTRING::from("appointments")).and_then(|c| c.CheckAccess()) {
                    Ok(s) => format!("status {}", s.0),
                    Err(e) => format!("error 0x{:08X}", e.code().0 as u32),
                }
            });
            println!("syscal probe: AppCapability(appointments) without identity: {cap:?}");
        }
        let raw = run(QUICK_TIMEOUT, || match open_store() {
            Ok(_) => "granted".to_string(),
            Err(e) => format!("refused, HRESULT 0x{:08X}", e.code().0 as u32),
        });
        println!("syscal probe: RequestStoreAsync(AllCalendarsReadOnly): {}", raw.as_deref().unwrap_or("timed out"));
        let sys = Sys::new();
        let access = sys.access();
        println!("syscal probe: access(): {}", match &access {
            Access::Unavailable(_) => "Unavailable".to_string(),
            a => format!("{a:?}"),
        });
        if access != Access::Granted {
            return;
        }
        match sys.calendars() {
            Ok(cals) => {
                println!("syscal probe: calendars: {}", cals.len());
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
                let mut total = 0;
                for c in &cals {
                    match sys.events(&c.id, now, now + 30 * 86_400_000) {
                        Ok(ev) => total += ev.len(),
                        Err(e) => println!("syscal probe: events of one calendar failed: {}", match e {
                            SysError::Failed(t) => t,
                            other => format!("{other:?}"),
                        }),
                    }
                }
                println!("syscal probe: events in the next 30 days: {total}");
            }
            Err(e) => println!("syscal probe: calendars() failed: {e:?}"),
        }
    }
}
