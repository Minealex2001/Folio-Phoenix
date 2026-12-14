//! «Calendario del sistema» on macOS: the Mac's Calendar through EventKit, read only.
//!
//! Apple's documentation this follows (read on 2026-12-14):
//! - Accessing the event store (no read-only access exists: reading needs full access; write-only access
//!   lists one virtual calendar with no events):
//!   https://developer.apple.com/documentation/eventkit/accessing-the-event-store
//! - `authorizationStatus(for:)` and `EKAuthorizationStatus` (`fullAccess`, `writeOnly`, the deprecated
//!   `authorized` = full access):
//!   https://developer.apple.com/documentation/eventkit/ekeventstore/authorizationstatus(for:)
//!   https://developer.apple.com/documentation/eventkit/ekauthorizationstatus
//! - `requestFullAccessToEvents(completion:)` (macOS 14+; the completion runs «on an arbitrary queue»; only
//!   the first request prompts; with write-only access, full access must still be requested) and, before
//!   macOS 14, `requestAccess(to:completion:)`:
//!   https://developer.apple.com/documentation/eventkit/ekeventstore/requestfullaccesstoevents(completion:)
//!   https://developer.apple.com/documentation/eventkit/ekeventstore/requestaccess(to:completion:)
//! - `reset()`: a store that fetched before access was granted must be reset (or replaced) to see data:
//!   https://developer.apple.com/documentation/eventkit/ekeventstore/reset()
//! - `predicateForEvents(withStart:end:calendars:)`: events in the default time zone, a span over four
//!   years is cut to the first four:
//!   https://developer.apple.com/documentation/eventkit/ekeventstore/predicateforevents(withstart:end:calendars:)
//! - `EKEvent.occurrenceDate`: the original date of an occurrence, unchanged when it is detached and moved:
//!   https://developer.apple.com/documentation/eventkit/ekevent/occurrencedate
//! - `EKAlarm.relativeOffset` (seconds from the start; negative = before):
//!   https://developer.apple.com/documentation/eventkit/ekalarm/relativeoffset
//! - `EKCalendar.cgColor` (macOS 10.15+, the same as `color`):
//!   https://developer.apple.com/documentation/eventkit/ekcalendar/cgcolor
//! - Info.plist keys `NSCalendarsFullAccessUsageDescription` (macOS 14+) and `NSCalendarsUsageDescription`
//!   (macOS 10.14+), «required» to use the calendar APIs:
//!   https://developer.apple.com/documentation/bundleresources/information-property-list/nscalendarsfullaccessusagedescription
//!   https://developer.apple.com/documentation/bundleresources/information-property-list/nscalendarsusagedescription
//!
//! The store: a new `EKEventStore` for every call. `EKEventStore` is not `Send`/`Sync` and `Backend`
//! must be; a store per call needs no thread of its own, and it never holds a view from before the
//! permission was granted (the `reset()` case above). Calls are rare (a sync every few minutes per chosen
//! calendar), so the cost of opening a store each time does not matter. The store is created before the
//! autorelease pool and dropped after it, so no EventKit object outlives its store («Releasing an event
//! store instance before other EventKit objects may result in an error», Accessing the event store).
//!
//! Privacy: nothing read here is logged or put in an error.

use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use folio_core::calendar::date::days_from_civil;
use folio_core::calendar::{ItemData, When};
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{Bool, NSObjectProtocol};
use objc2::sel;
use objc2_core_graphics::{CGColor, CGColorRenderingIntent, CGColorSpace, kCGColorSpaceSRGB};
use objc2_event_kit::{EKAuthorizationStatus, EKCalendar, EKEntityType, EKEvent, EKEventStore, EKParticipantType};
use objc2_foundation::{NSArray, NSBundle, NSCalendar, NSCalendarUnit, NSDate, NSError, NSString};

use super::{Access, Backend, SysCalendar, SysError, SysEvent};

/// How long `request` waits for the user to answer the system's prompt.
const PROMPT_WAIT: Duration = Duration::from_secs(10 * 60);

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

// ------------------------------------------------------------------ pure helpers (tested anywhere)

/// The permission as Folio sees it. Write-only access cannot read anything, so it counts as «not asked»:
/// asking for full access is what is left to do (Apple: «If your app has never requested access, or only
/// has write-only access to events, you must request full access to events before attempting to fetch
/// them»). Unknown future values are treated the same way.
fn access_of(status: EKAuthorizationStatus) -> Access {
    match status {
        EKAuthorizationStatus::Restricted => Access::Restricted,
        EKAuthorizationStatus::Denied => Access::Denied,
        // `Authorized` (deprecated) has the same value as `FullAccess`.
        EKAuthorizationStatus::FullAccess => Access::Granted,
        _ => Access::NotAsked,
    }
}

/// `#RRGGBB` from sRGB components in `0.0..=1.0`; `None` if any is not a number.
fn hex_rgb(r: f64, g: f64, b: f64) -> Option<String> {
    let byte = |c: f64| if c.is_finite() { Some((c.clamp(0.0, 1.0) * 255.0).round() as u8) } else { None };
    Some(format!("#{:02x}{:02x}{:02x}", byte(r)?, byte(g)?, byte(b)?))
}

/// Minutes before the start, from EventKit offsets in seconds relative to the start (negative = before).
/// Alarms after the start have no place in Folio and are left out; the rest is sorted, without repeats.
fn alarm_minutes(offsets: impl IntoIterator<Item = f64>) -> Vec<u32> {
    let mut out: Vec<u32> =
        offsets.into_iter().filter(|o| o.is_finite() && *o <= 0.0).map(|o| (-o / 60.0).round().min(u32::MAX as f64) as u32).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The id of one occurrence: `<eventIdentifier>@<original start, Unix ms>` (see `SysEvent`).
fn occurrence_id(event_id: &str, original_start_ms: i64) -> String {
    format!("{event_id}@{original_start_ms}")
}

/// The days of an all-day event as Folio keeps them: `[first, last + 1)`.
///
/// `start_day` is the local day of EventKit's `startDate`; `end_day` the local day of `endDate` one second
/// earlier. EventKit gives an all-day event's `endDate` as the end of its last day (23:59:59 local), not
/// as the next midnight: Apple does not document it, so both are handled. Taking the day of one second
/// before `endDate` gives the last day in either case. Always at least one day.
fn all_day_span(start_day: i64, end_day: i64) -> (i64, i64) {
    (start_day, (end_day + 1).max(start_day + 1))
}

fn secs_to_ms(s: f64) -> i64 {
    (s * 1000.0).round() as i64
}

// ------------------------------------------------------------------ EventKit

fn status() -> EKAuthorizationStatus {
    // SAFETY: a class method with a plain enum argument and result.
    unsafe { EKEventStore::authorizationStatusForEntityType(EKEntityType::Event) }
}

fn new_store() -> Retained<EKEventStore> {
    // SAFETY: `+new` has no preconditions; the store is used only on this thread.
    unsafe { EKEventStore::new() }
}

/// Whether this process has the Info.plist text macOS shows in the prompt. Without it Apple says the key
/// is «required», and the request is refused (or the process stopped) instead of asking: a bare binary
/// run from `target/` has no Info.plist, only `Folio.app` has (tools/macos/Info.plist).
fn has_usage_description(full_access_api: bool) -> bool {
    let key = if full_access_api { "NSCalendarsFullAccessUsageDescription" } else { "NSCalendarsUsageDescription" };
    NSBundle::mainBundle().objectForInfoDictionaryKey(&NSString::from_str(key)).is_some()
}

/// The local calendar day (days since 1970-01-01) of `date`, in the user's current calendar and time
/// zone (EventKit's predicate gives events «in the default time zone»).
fn local_day(cal: &NSCalendar, date: &NSDate) -> i64 {
    let c = cal.components_fromDate(NSCalendarUnit::Year | NSCalendarUnit::Month | NSCalendarUnit::Day, date);
    days_from_civil(c.year() as i64, c.month() as i64, c.day() as i64)
}

fn date_ms(date: &NSDate) -> i64 {
    secs_to_ms(date.timeIntervalSince1970())
}

/// The calendar's colour as `#RRGGBB` in sRGB, when it converts.
fn calendar_color(cal: &EKCalendar) -> Option<String> {
    // SAFETY: plain property reads; the colour space is a system constant; no options dictionary.
    unsafe {
        let color = cal.CGColor()?;
        let srgb = CGColorSpace::with_name(Some(kCGColorSpaceSRGB))?;
        let c = CGColor::new_copy_by_matching_to_color_space(Some(&srgb), CGColorRenderingIntent::RenderingIntentDefault, Some(&color), None)?;
        let n = CGColor::number_of_components(Some(&c));
        let p = CGColor::components(Some(&c));
        if p.is_null() || n < 3 {
            return None;
        }
        let comps = std::slice::from_raw_parts(p, n);
        hex_rgb(comps[0] as f64, comps[1] as f64, comps[2] as f64)
    }
}

fn opt_string(s: Option<Retained<NSString>>) -> String {
    s.map(|s| s.to_string()).unwrap_or_default()
}

fn event_of(ev: &EKEvent, cal: &NSCalendar) -> Option<SysEvent> {
    // SAFETY: property reads on an event fetched from a store that is still alive.
    unsafe {
        let id = ev.eventIdentifier()?.to_string();
        let start = ev.startDate();
        let end = ev.endDate();
        let original = ev.occurrenceDate().unwrap_or_else(|| start.clone());
        let (s, e) = if ev.isAllDay() {
            let last = NSDate::dateWithTimeIntervalSince1970(end.timeIntervalSince1970() - 1.0);
            let (a, b) = all_day_span(local_day(cal, &start), local_day(cal, &last));
            (When::Date(a), When::Date(b))
        } else {
            let (a, b) = (date_ms(&start), date_ms(&end));
            (When::Instant(a), When::Instant(b.max(a)))
        };
        let mut data = ItemData::new(ev.title().to_string(), s, Some(e));
        data.location = opt_string(ev.location());
        data.notes = opt_string(ev.notes());
        data.url = ev.URL().and_then(|u| u.absoluteString()).map(|u| u.to_string()).filter(|u| !u.is_empty());
        // The people invited (rooms and equipment left out): their names, else the address of their
        // `mailto:` URL.
        if let Some(people) = ev.attendees() {
            for p in people.iter() {
                let kind = p.participantType();
                if kind == EKParticipantType::Room || kind == EKParticipantType::Resource {
                    continue;
                }
                let name = opt_string(p.name());
                let name = if name.trim().is_empty() { p.URL().resourceSpecifier().map(|s| s.to_string()).unwrap_or_default() } else { name };
                let name = name.trim().to_string();
                if !name.is_empty() && !data.attendees.contains(&name) {
                    data.attendees.push(name);
                }
            }
        }
        if let Some(alarms) = ev.alarms() {
            let start_s = start.timeIntervalSince1970();
            data.alarms = alarm_minutes(alarms.iter().map(|a| match a.absoluteDate() {
                // An absolute alarm: its distance from this occurrence's start.
                Some(at) => at.timeIntervalSince1970() - start_s,
                None => a.relativeOffset(),
            }));
        }
        Some(SysEvent { id: occurrence_id(&id, date_ms(&original)), data })
    }
}

impl Backend for Sys {
    fn access(&self) -> Access {
        access_of(status())
    }

    fn request(&self) -> Access {
        if access_of(status()) != Access::NotAsked {
            return self.access();
        }
        let store = new_store();
        let full_access_api = store.respondsToSelector(sel!(requestFullAccessToEventsWithCompletion:));
        if !has_usage_description(full_access_api) {
            return Access::Unavailable("Para dar permiso al calendario del sistema, abre Folio desde Folio.app".into());
        }
        let (tx, rx) = mpsc::channel::<bool>();
        // The completion runs on an arbitrary queue, never necessarily this thread: waiting on the channel
        // cannot deadlock it. Only the answer (a bool) crosses; the error is not read.
        let done = RcBlock::new(move |granted: Bool, _err: *mut NSError| {
            let _ = tx.send(granted.as_bool());
        });
        autoreleasepool(|_| {
            // SAFETY: `done` is a valid block kept alive (and retained by EventKit) for the call; the
            // selector was checked above for the macOS 14 method.
            unsafe {
                if full_access_api {
                    store.requestFullAccessToEventsWithCompletion(RcBlock::as_ptr(&done));
                } else {
                    #[allow(deprecated)]
                    store.requestAccessToEntityType_completion(EKEntityType::Event, RcBlock::as_ptr(&done));
                }
            }
        });
        // The user may take a while to answer; past the wait, whatever the system says now.
        let _ = rx.recv_timeout(PROMPT_WAIT);
        drop(store);
        self.access()
    }

    fn calendars(&self) -> Result<Vec<SysCalendar>, SysError> {
        if self.access() != Access::Granted {
            return Err(SysError::NoAccess);
        }
        let store = new_store();
        let out = autoreleasepool(|_| {
            // SAFETY: property reads on calendars of the live store.
            unsafe {
                store
                    .calendarsForEntityType(EKEntityType::Event)
                    .iter()
                    .map(|c| SysCalendar {
                        id: c.calendarIdentifier().to_string(),
                        name: c.title().to_string(),
                        color: calendar_color(&c),
                        account: c.source().map(|s| s.title().to_string()).filter(|t| !t.is_empty()),
                    })
                    .collect()
            }
        });
        drop(store);
        Ok(out)
    }

    fn events(&self, calendar_id: &str, from_ms: i64, to_ms: i64) -> Result<Vec<SysEvent>, SysError> {
        if self.access() != Access::Granted {
            return Err(SysError::NoAccess);
        }
        let store = new_store();
        let out = autoreleasepool(|_| {
            // SAFETY: the calendar and events come from the live store; the predicate is made by it.
            unsafe {
                let cal = store.calendarWithIdentifier(&NSString::from_str(calendar_id)).ok_or(SysError::CalendarGone)?;
                let from = NSDate::dateWithTimeIntervalSince1970(from_ms as f64 / 1000.0);
                let to = NSDate::dateWithTimeIntervalSince1970(to_ms.max(from_ms) as f64 / 1000.0);
                let cals = NSArray::from_retained_slice(&[cal]);
                let pred = store.predicateForEventsWithStartDate_endDate_calendars(&from, &to, Some(&cals));
                let local = NSCalendar::currentCalendar();
                let events = store.eventsMatchingPredicate(&pred);
                Ok(events.iter().filter_map(|e| event_of(&e, &local)).collect())
            }
        });
        drop(store);
        out
    }

    fn open_settings(&self) -> bool {
        // System Settings › Privacy & Security › Calendars.
        std::process::Command::new("/usr/bin/open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars")
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_map_to_folio_access() {
        assert_eq!(access_of(EKAuthorizationStatus::NotDetermined), Access::NotAsked);
        assert_eq!(access_of(EKAuthorizationStatus::Restricted), Access::Restricted);
        assert_eq!(access_of(EKAuthorizationStatus::Denied), Access::Denied);
        assert_eq!(access_of(EKAuthorizationStatus::FullAccess), Access::Granted);
        assert_eq!(access_of(EKAuthorizationStatus::WriteOnly), Access::NotAsked);
        assert_eq!(access_of(EKAuthorizationStatus(99)), Access::NotAsked);
    }

    #[test]
    fn colors_become_hex() {
        assert_eq!(hex_rgb(1.0, 0.0, 0.0).as_deref(), Some("#ff0000"));
        assert_eq!(hex_rgb(0.2275, 0.4824, 0.8353).as_deref(), Some("#3a7bd5"));
        // Extended sRGB can go past the ends: clamped.
        assert_eq!(hex_rgb(1.2, -0.1, 0.5).as_deref(), Some("#ff0080"));
        assert_eq!(hex_rgb(f64::NAN, 0.0, 0.0), None);
    }

    #[test]
    fn alarms_are_minutes_before_sorted_without_repeats() {
        assert_eq!(alarm_minutes([-900.0, 0.0, -3600.0, -900.0, 600.0, f64::NAN]), vec![0, 15, 60]);
        assert_eq!(alarm_minutes([-89.0]), vec![1]);
        assert!(alarm_minutes([]).is_empty());
    }

    #[test]
    fn occurrence_ids_carry_the_original_start() {
        assert_eq!(occurrence_id("ABC:123", 1_765_800_000_000), "ABC:123@1765800000000");
        assert_eq!(occurrence_id("x", -1000), "x@-1000");
    }

    #[test]
    fn all_day_events_end_the_day_after_their_last() {
        // One day, endDate 23:59:59 of that day (or the next midnight, one second earlier): [d, d+1).
        assert_eq!(all_day_span(20_000, 20_000), (20_000, 20_001));
        // Three days.
        assert_eq!(all_day_span(20_000, 20_002), (20_000, 20_003));
        // A broken end before the start: still one day.
        assert_eq!(all_day_span(20_000, 19_990), (20_000, 20_001));
    }

    /// The real EventKit on this Mac (CI: `cargo test -p folio-app --bin folio -- --ignored --nocapture
    /// real_system_calendar_probe`). Never asks (no `request`), never fails for a missing permission, and
    /// prints only the status and, when already granted, how many calendars there are: no names, no events
    /// (CI logs are public).
    #[test]
    #[ignore]
    fn real_system_calendar_probe() {
        let sys = Sys::new();
        let access = sys.access();
        println!("system calendar access: {access:?}");
        if access == Access::Granted {
            match sys.calendars() {
                Ok(c) => println!("system calendars: {}", c.len()),
                Err(e) => println!("system calendars: error {e:?}"),
            }
        }
        println!("full-access request available: {}", new_store().respondsToSelector(sel!(requestFullAccessToEventsWithCompletion:)));
    }
}
