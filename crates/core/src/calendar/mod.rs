//! Calendar domain: dates, the item model, recurrence, iCalendar reading/writing, time zones
//! for feeds, and the provider interface for external sources. Pure: no I/O, no UI.

pub mod alarm;
pub mod caldav;
pub mod date;
pub mod expand;
pub mod google;
pub mod graph;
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
pub use caldav::CalDavProvider;
pub use google::GoogleProvider;
pub use graph::GraphProvider;
pub use provider::{
    Account, AccountStatus, CalendarProvider, Caps, Change, Credentials, Delta, FetchError, FetchErrorKind, Fetched, HttpClient, HttpGet, HttpRequest, HttpResponse, IcsProvider,
    Registry, RemoteCalendar, SignIn, SyncState, WriteOp, Written,
};
pub use series::Scope as SeriesScope;
