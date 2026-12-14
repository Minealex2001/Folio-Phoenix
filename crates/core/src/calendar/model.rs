//! The calendar data model shared by the store, the providers and the screen.
//!
//! Nothing here knows where an item comes from: an own event, a cached item of an ICS
//! subscription and (later) an Outlook or Jira item all travel as [`ItemData`], and a
//! provider's items carry an external id, an editable flag and a sync status
//! ([`ExternalItem`]).

use serde::{Deserialize, Serialize};

use super::date::{civil_from_days, days_from_civil};

pub const DAY_MIN: u32 = 1440;
const DAY_MS: i64 = 86_400_000;

/// A local wall-clock moment (no time zone): a day count and the minute of that day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Wall {
    /// Days since 1970-01-01.
    pub day: i64,
    /// Minutes since midnight, 0..1440.
    pub min: u32,
}

impl Wall {
    pub fn new(day: i64, min: u32) -> Self {
        Self { day, min: min.min(DAY_MIN - 1) }
    }

    /// Milliseconds since 1970-01-01 00:00 of this wall time read as if it were UTC.
    pub fn to_ms(self) -> i64 {
        self.day * DAY_MS + i64::from(self.min) * 60_000
    }

    /// The inverse of [`Wall::to_ms`] (seconds are dropped).
    pub fn from_ms(ms: i64) -> Self {
        Self { day: ms.div_euclid(DAY_MS), min: (ms.rem_euclid(DAY_MS) / 60_000) as u32 }
    }

    /// Moved by `delta` minutes (may cross days).
    pub fn plus_minutes(self, delta: i64) -> Self {
        Self::from_ms(self.to_ms() + delta * 60_000)
    }

    /// Minutes from `earlier` to `self` (negative if `self` is first).
    pub fn minutes_since(self, earlier: Wall) -> i64 {
        (self.to_ms() - earlier.to_ms()) / 60_000
    }

    /// `YYYYMMDDTHHMMSS`.
    pub fn ics(self) -> String {
        let (y, m, d) = civil_from_days(self.day);
        format!("{y:04}{m:02}{d:02}T{:02}{:02}00", self.min / 60, self.min % 60)
    }
}

/// When something starts or ends, as the source states it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum When {
    /// A whole day (`VALUE=DATE`), as a day count.
    Date(i64),
    /// Wall-clock time without zone ("floating"): the same wall time wherever the user is.
    Floating(Wall),
    /// An absolute instant, Unix milliseconds (UTC or a zone already resolved).
    Instant(i64),
}

impl When {
    pub fn is_date(&self) -> bool {
        matches!(self, When::Date(_))
    }

    /// The local wall time of this moment; `offset_at(utc_ms)` is the local zone's UTC offset in
    /// milliseconds at that instant. A date is its midnight.
    pub fn to_wall(&self, offset_at: &dyn Fn(i64) -> i64) -> Wall {
        match *self {
            When::Date(d) => Wall { day: d, min: 0 },
            When::Floating(w) => w,
            When::Instant(ms) => Wall::from_ms(ms + offset_at(ms)),
        }
    }

    /// A rough UTC-day bucket used only to index items by range (error of at most one day).
    pub fn rough_day(&self) -> i64 {
        match *self {
            When::Date(d) => d,
            When::Floating(w) => w.day,
            When::Instant(ms) => ms.div_euclid(DAY_MS),
        }
    }
}

/// Which kind of thing a provider item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ItemKind {
    Event,
    /// A dated to-do coming from an external source (a Jira issue, an Outlook task).
    Task,
}

/// Where an external item stands against its source.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncStatus {
    /// Equal to the source as of the last fetch.
    Synced,
    /// Changed here, not yet sent to the source.
    Pending,
    /// Source and local copy both changed.
    Conflict,
    /// The last attempt to send it failed.
    Failed(String),
}

/// The content of an event or task, whatever its origin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemData {
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub location: String,
    pub start: When,
    /// Exclusive end for dates, plain end for times. `None`: no end given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<When>,
    /// An RFC 5545 recurrence rule (the part after `RRULE:`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rrule: Option<String>,
    /// Occurrences removed from the series (the original start of each).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exdates: Vec<When>,
    /// A link back to the item in its source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Reminders, in minutes before the start (0 = at the start). Sorted, no repeats.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alarms: Vec<u32>,
    /// The people invited, as the source names them (a display name, else the address). Read only:
    /// shown and offered as speaker names for a meeting; a write never sends it (CalDAV keeps the
    /// source's own list in `raw`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attendees: Vec<String>,
    /// The source's own copy of the object this item came from (CalDAV: the whole iCalendar
    /// resource, series and overrides included), kept so that a write changes only what Folio
    /// edited and preserves what it does not understand (attendees, `X-` properties, time zones).
    /// Never shown or edited by the screen; own events and ICS items have none. A copy of an item
    /// made to create a new one must not rely on it (providers ignore it on create).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
}

impl ItemData {
    /// A simple timed or all-day item.
    pub fn new(title: impl Into<String>, start: When, end: Option<When>) -> Self {
        Self { title: title.into(), notes: String::new(), location: String::new(), start, end, rrule: None, exdates: Vec::new(), url: None, alarms: Vec::new(), attendees: Vec::new(), raw: None }
    }

    pub fn all_day(&self) -> bool {
        self.start.is_date()
    }

    /// Duration in minutes under `offset_at`: all-day items last whole days (at least one).
    pub fn duration_min(&self, offset_at: &dyn Fn(i64) -> i64) -> i64 {
        let s = self.start.to_wall(offset_at);
        match (self.start.is_date(), self.end) {
            (true, Some(e)) => {
                let days = (e.to_wall(offset_at).day - s.day).max(1);
                days * i64::from(DAY_MIN)
            }
            (true, None) => i64::from(DAY_MIN),
            (false, Some(e)) => e.to_wall(offset_at).minutes_since(s).max(0),
            (false, None) => 0,
        }
    }
}

/// An item of a calendar source (provider), with what every source must tell about it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalItem {
    /// The source's own identifier (an ICS `UID`, a Jira key, an Outlook id).
    pub external_id: String,
    pub kind: ItemKind,
    pub data: ItemData,
    /// Whether this item may be changed from Folio (an ICS subscription: never).
    pub editable: bool,
    pub sync: SyncStatus,
}

/// A calendar of the notebook (own events) or the label of a source in the side list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calendar {
    pub id: String,
    pub name: String,
    /// A palette key (see [`PALETTE`]); the UI maps it to a design token.
    pub color: String,
    pub visible: bool,
    pub sort: i64,
}

/// An own event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnEvent {
    pub id: String,
    pub calendar_id: String,
    pub data: ItemData,
}

/// The colours a calendar may have: keys of the UI's categorical tokens.
pub const PALETTE: [&str; 7] = ["accent", "info", "warning", "danger", "violet", "success", "neutral"];

/// A palette key or the default one.
pub fn palette_key(s: &str) -> &'static str {
    PALETTE.iter().copied().find(|p| *p == s).unwrap_or(PALETTE[0])
}

/// A subscription to an external calendar. `provider` names the implementation; `config` is
/// whatever that provider needs (for ICS: `{"url": ...}`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub provider: String,
    pub name: String,
    pub config: serde_json::Value,
    pub color: String,
    pub visible: bool,
    /// Minutes between automatic refreshes; 0 = only by hand.
    pub interval_min: u32,
    pub last_attempt_ms: Option<i64>,
    /// Unix ms of the last successful fetch (the age of the cached copy).
    pub last_ok_ms: Option<i64>,
    pub last_error: Option<String>,
    pub sort: i64,
}

impl Source {
    /// Whether a refresh is due at `now_ms`.
    pub fn due(&self, now_ms: i64) -> bool {
        if self.interval_min == 0 {
            return self.last_attempt_ms.is_none();
        }
        match self.last_attempt_ms {
            None => true,
            Some(t) => now_ms - t >= i64::from(self.interval_min) * 60_000,
        }
    }
}

/// Day count of a UTC instant.
pub fn utc_day(ms: i64) -> i64 {
    ms.div_euclid(DAY_MS)
}

/// Unix ms of midnight UTC of a civil date (helper for tests and fixtures).
pub fn utc_ms(y: i64, m: i64, d: i64, hh: i64, mm: i64) -> i64 {
    days_from_civil(y, m, d) * DAY_MS + (hh * 60 + mm) * 60_000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wall_arithmetic_crosses_midnight() {
        let w = Wall::new(100, 23 * 60 + 30);
        let n = w.plus_minutes(45);
        assert_eq!((n.day, n.min), (101, 15));
        assert_eq!(n.minutes_since(w), 45);
        assert_eq!(w.plus_minutes(-24 * 60 * 2).day, 98);
        assert_eq!(Wall::from_ms(w.to_ms()), w);
    }

    #[test]
    fn instants_convert_with_the_offset() {
        let utc = utc_ms(2026, 12, 10, 23, 30);
        let w = When::Instant(utc).to_wall(&|_| 2 * 3_600_000);
        assert_eq!(w.day, days_from_civil(2026, 12, 11));
        assert_eq!(w.min, 90);
        assert_eq!(When::Date(5).to_wall(&|_| 7_200_000), Wall { day: 5, min: 0 });
    }

    #[test]
    fn durations() {
        let off = |_: i64| 0;
        let a = ItemData::new("x", When::Floating(Wall::new(10, 600)), Some(When::Floating(Wall::new(10, 690))));
        assert_eq!(a.duration_min(&off), 90);
        let d = ItemData::new("x", When::Date(10), Some(When::Date(12)));
        assert_eq!(d.duration_min(&off), 2 * 1440);
        assert_eq!(ItemData::new("x", When::Date(10), None).duration_min(&off), 1440);
        assert_eq!(ItemData::new("x", When::Floating(Wall::new(1, 0)), None).duration_min(&off), 0);
    }

    #[test]
    fn json_round_trip_skips_empty_fields() {
        let mut d = ItemData::new("Cita", When::Floating(Wall::new(7, 30)), None);
        d.rrule = Some("FREQ=DAILY".into());
        let s = serde_json::to_string(&d).unwrap();
        assert!(!s.contains("notes") && !s.contains("exdates"));
        assert_eq!(serde_json::from_str::<ItemData>(&s).unwrap(), d);
    }

    #[test]
    fn source_refresh_due() {
        let mut s = Source {
            id: "s".into(),
            provider: "ics".into(),
            name: "n".into(),
            config: serde_json::json!({}),
            color: "accent".into(),
            visible: true,
            interval_min: 60,
            last_attempt_ms: None,
            last_ok_ms: None,
            last_error: None,
            sort: 0,
        };
        assert!(s.due(0));
        s.last_attempt_ms = Some(1_000);
        assert!(!s.due(1_000 + 59 * 60_000));
        assert!(s.due(1_000 + 60 * 60_000));
        s.interval_min = 0;
        assert!(!s.due(10_000_000_000));
        assert_eq!(palette_key("zzz"), "accent");
        assert_eq!(palette_key("violet"), "violet");
    }
}
