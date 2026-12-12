//! Calendar domain: dates, the item model, recurrence, iCalendar reading/writing, time zones
//! for feeds, and the provider interface for external sources. Pure: no I/O, no UI.

pub mod date;
pub mod expand;
pub mod ics;
pub mod join;
pub mod model;
pub mod provider;
pub mod recur;
pub mod repeat;
pub mod series;
pub mod tz;

pub use expand::{Occurrence, expand};
pub use join::{JoinKind, JoinLink, find_join};
pub use model::{Calendar, ExternalItem, ItemData, ItemKind, OwnEvent, Source, SyncStatus, Wall, When};
pub use provider::{CalendarProvider, FetchError, FetchErrorKind, Fetched, HttpGet, IcsProvider, Registry};
