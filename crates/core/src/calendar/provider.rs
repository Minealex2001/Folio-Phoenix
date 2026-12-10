//! External calendar sources behind one interface.
//!
//! A [`CalendarProvider`] turns a [`Source`] (a subscription the user added) into
//! [`ExternalItem`]s: each has the source's own id, an `editable` flag and a sync status.
//! Neither the store nor the screen knows what a provider is made of; ICS subscriptions
//! ([`IcsProvider`]) are the first implementation. A later Outlook or Jira provider only has to
//! implement this trait (and, for editable items, [`CalendarProvider::push`]) and be added to a
//! [`Registry`].
//!
//! Providers do blocking work (network): the app runs them off the UI thread.

use std::sync::Arc;

use super::ics;
use super::model::{ExternalItem, Source};

/// Why a fetch failed, in terms the screen can word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchErrorKind {
    /// No network, DNS failure, timeout.
    Offline,
    /// The address no longer exists (HTTP 404/410).
    NotFound,
    /// The source refused us (HTTP 401/403, bad token).
    Auth,
    /// The answer is not what the provider expects (not an iCalendar file, too large).
    BadData,
    /// The source's address or settings are invalid.
    Config,
    /// Anything else.
    Other,
}

/// A failed fetch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchError {
    pub kind: FetchErrorKind,
    pub message: String,
}

impl FetchError {
    pub fn new(kind: FetchErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

/// What a fetch returned.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fetched {
    /// The source's own name for the calendar, if it has one.
    pub name: Option<String>,
    pub items: Vec<ExternalItem>,
    /// Things approximated or skipped (shown to the user, not errors).
    pub warnings: Vec<String>,
}

/// An external source of events and tasks.
pub trait CalendarProvider: Send + Sync {
    /// Stable machine name stored with each [`Source`] (`"ics"`).
    fn id(&self) -> &'static str;
    /// Name shown to the user.
    fn label(&self) -> &'static str;
    /// Check that `config` is usable before anything is stored (shape only, no network).
    fn validate(&self, config: &serde_json::Value) -> Result<(), FetchError>;
    /// Read every item of the source. Blocking.
    fn fetch(&self, source: &Source) -> Result<Fetched, FetchError>;
    /// Whether items of this provider can ever be edited from Folio.
    fn writable(&self) -> bool {
        false
    }
    /// Send a locally changed item to the source and return its new sync status. Only
    /// providers with `writable() == true` implement this.
    fn push(&self, _source: &Source, _item: &ExternalItem) -> Result<super::model::SyncStatus, FetchError> {
        Err(FetchError::new(FetchErrorKind::Other, "this source is read-only"))
    }
}

/// The providers the app knows.
#[derive(Clone, Default)]
pub struct Registry {
    providers: Vec<Arc<dyn CalendarProvider>>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with(mut self, p: Arc<dyn CalendarProvider>) -> Self {
        self.providers.push(p);
        self
    }
    pub fn get(&self, id: &str) -> Option<Arc<dyn CalendarProvider>> {
        self.providers.iter().find(|p| p.id() == id).cloned()
    }
    pub fn all(&self) -> &[Arc<dyn CalendarProvider>] {
        &self.providers
    }
}

// ------------------------------------------------------------------ ICS

/// How an ICS subscription downloads its file. The app implements it with its HTTP client; tests
/// use a fixture.
pub trait HttpGet: Send + Sync {
    /// GET `url` and return the body as text. Must enforce its own time-out and size cap.
    fn get_text(&self, url: &str) -> Result<String, FetchError>;
}

/// Read-only subscriptions to `.ics` files by address (`{"url": "https://..."}`).
pub struct IcsProvider {
    http: Arc<dyn HttpGet>,
}

impl IcsProvider {
    pub fn new(http: Arc<dyn HttpGet>) -> Self {
        Self { http }
    }
}

/// Normalise the address a user typed: `webcal://` means `https://`; surrounding space is dropped.
/// Only `http` and `https` addresses without spaces are accepted.
pub fn normalize_url(raw: &str) -> Result<String, FetchError> {
    let u = raw.trim();
    let lower = u.to_ascii_lowercase();
    let u = if let Some(rest) = lower.strip_prefix("webcal://") { format!("https://{}", &u[u.len() - rest.len()..]) } else { u.to_string() };
    let l = u.to_ascii_lowercase();
    let rest = l.strip_prefix("https://").or_else(|| l.strip_prefix("http://"));
    match rest {
        Some(r) if !r.is_empty() && !r.starts_with('/') && !u.chars().any(|c| c.is_whitespace() || c.is_control()) => Ok(u),
        _ => Err(FetchError::new(FetchErrorKind::Config, "La dirección debe empezar por https:// (o webcal://) y no llevar espacios")),
    }
}

impl CalendarProvider for IcsProvider {
    fn id(&self) -> &'static str {
        "ics"
    }
    fn label(&self) -> &'static str {
        "Dirección ICS"
    }
    fn validate(&self, config: &serde_json::Value) -> Result<(), FetchError> {
        let url = config.get("url").and_then(|v| v.as_str()).unwrap_or("");
        normalize_url(url).map(|_| ())
    }
    fn fetch(&self, source: &Source) -> Result<Fetched, FetchError> {
        let url = normalize_url(source.config.get("url").and_then(|v| v.as_str()).unwrap_or(""))?;
        let body = self.http.get_text(&url)?;
        let doc = ics::parse(&body).map_err(|e| FetchError::new(FetchErrorKind::BadData, e.to_string()))?;
        Ok(Fetched { name: doc.name, items: doc.items, warnings: doc.warnings })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(Result<String, FetchError>);
    impl HttpGet for Fixture {
        fn get_text(&self, _url: &str) -> Result<String, FetchError> {
            self.0.clone()
        }
    }

    fn source(url: &str) -> Source {
        Source {
            id: "s1".into(),
            provider: "ics".into(),
            name: "Prueba".into(),
            config: serde_json::json!({ "url": url }),
            color: "info".into(),
            visible: true,
            interval_min: 60,
            last_attempt_ms: None,
            last_ok_ms: None,
            last_error: None,
            sort: 0,
        }
    }

    const FEED: &str = "BEGIN:VCALENDAR\r\nX-WR-CALNAME:Clases\r\nBEGIN:VEVENT\r\nUID:e1\r\nDTSTART:20261210T100000Z\r\nSUMMARY:Clase\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn ics_provider_yields_read_only_synced_items_with_external_ids() {
        let p = IcsProvider::new(Arc::new(Fixture(Ok(FEED.into()))));
        let f = p.fetch(&source("https://example.org/a.ics")).unwrap();
        assert_eq!(f.name.as_deref(), Some("Clases"));
        assert_eq!(f.items.len(), 1);
        let it = &f.items[0];
        assert_eq!(it.external_id, "e1");
        assert!(!it.editable);
        assert_eq!(it.sync, super::super::model::SyncStatus::Synced);
        assert!(!p.writable());
        assert_eq!(p.push(&source("https://x.org/a.ics"), it).unwrap_err().kind, FetchErrorKind::Other);
    }

    #[test]
    fn ics_provider_reports_bad_data_and_transport_errors() {
        let p = IcsProvider::new(Arc::new(Fixture(Ok("<html>nope</html>".into()))));
        assert_eq!(p.fetch(&source("https://example.org/a.ics")).unwrap_err().kind, FetchErrorKind::BadData);
        let p = IcsProvider::new(Arc::new(Fixture(Err(FetchError::new(FetchErrorKind::NotFound, "404")))));
        assert_eq!(p.fetch(&source("https://example.org/a.ics")).unwrap_err().kind, FetchErrorKind::NotFound);
        assert_eq!(p.fetch(&source("ftp://example.org/a.ics")).unwrap_err().kind, FetchErrorKind::Config);
    }

    #[test]
    fn address_normalisation() {
        assert_eq!(normalize_url("  webcal://cal.example.org/x.ics ").unwrap(), "https://cal.example.org/x.ics");
        assert_eq!(normalize_url("HTTPS://Cal.example.org/x.ics").unwrap(), "HTTPS://Cal.example.org/x.ics");
        assert!(normalize_url("http://a.org/x").is_ok());
        for bad in ["", "example.org/x.ics", "file:///c:/a.ics", "javascript:alert(1)", "https://", "https:///x", "https://a b.org/x.ics", "ftp://a.org/x"] {
            assert!(normalize_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn registry_finds_providers_by_id() {
        let r = Registry::new().with(Arc::new(IcsProvider::new(Arc::new(Fixture(Ok(FEED.into()))))));
        assert!(r.get("ics").is_some());
        assert!(r.get("outlook").is_none());
        assert_eq!(r.all().len(), 1);
        assert!(r.get("ics").unwrap().validate(&serde_json::json!({"url": "https://a.org/x.ics"})).is_ok());
        assert!(r.get("ics").unwrap().validate(&serde_json::json!({})).is_err());
    }
}
