//! What a subscription is called and how it stands.

use folio_core::calendar::Source;
use folio_core::calendar::model::PALETTE;
use folio_i18n::tr;

use crate::{age_text, unpack_error};

/// Host part of an address ("calendar.google.com"), or "Calendario" when there is none.
pub fn host_of(url: &str) -> String {
    url.split("://").nth(1).and_then(|r| r.split(['/', '?']).next()).filter(|h| !h.is_empty()).map(str::to_string).unwrap_or_else(|| tr!("cal-connect-default-host"))
}

/// The address as shown in a row: without the scheme, and when long reduced to host, `/…/` and the
/// last path segment (so a secret in the middle of an address is not laid open). A dropped query
/// string leaves `?…`.
pub fn short_url(url: &str, max: usize) -> String {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    if rest.chars().count() <= max {
        return rest.to_string();
    }
    let (path_part, query) = match rest.split_once('?') {
        Some((p, _)) => (p, true),
        None => (rest, false),
    };
    let mut parts = path_part.split('/').filter(|s| !s.is_empty());
    let host = parts.next().unwrap_or(path_part);
    let segments: Vec<&str> = parts.collect();
    let mut out = match segments.last() {
        Some(last) if segments.len() > 1 => format!("{host}/…/{last}"),
        Some(last) => format!("{host}/{last}"),
        None => host.to_string(),
    };
    if query {
        out.push_str("?…");
    }
    if out.chars().count() > max {
        let keep: String = out.chars().take(max.saturating_sub(1)).collect();
        out = format!("{keep}…");
    }
    out
}

/// The name a new subscription starts with: the calendar's own name, else the host of its address.
pub fn default_name(calendar_name: Option<&str>, url: &str) -> String {
    match calendar_name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => n.chars().take(60).collect(),
        None => host_of(url),
    }
}

/// "1 evento" / "N eventos".
pub fn events_text(n: i64) -> String {
    tr!("cal-connect-events", n = n)
}

/// The source that already has this address (compared without case, scheme or a trailing slash).
pub fn already_connected<'a>(sources: &'a [Source], url: &str) -> Option<&'a Source> {
    let key = |u: &str| u.split_once("://").map(|(_, r)| r).unwrap_or(u).trim_end_matches('/').to_ascii_lowercase();
    let wanted = key(url);
    sources.iter().find(|s| s.config.get("url").and_then(|v| v.as_str()).is_some_and(|u| key(u) == wanted))
}

/// A palette key for a new subscription: the first not used yet, else round the list.
pub fn next_color(sources: &[Source]) -> &'static str {
    PALETTE.iter().copied().find(|c| !sources.iter().any(|s| s.color == *c)).unwrap_or(PALETTE[sources.len() % PALETTE.len()])
}

/// What a row says about its subscription.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    Syncing,
    Failed,
    Synced,
    Never,
}

/// The status of a row: its state, the line shown, and an extra line (what stays after a failure).
pub fn status_line(s: &Source, count: i64, refreshing: bool, now: i64) -> (Health, String, Option<String>) {
    if refreshing {
        return (Health::Syncing, tr!("cal-connect-syncing"), None);
    }
    match (&s.last_error, s.last_ok_ms) {
        (Some(e), ok) => {
            let msg = unpack_error(e).1.to_string();
            let keep = ok.map(|ok| tr!("cal-connect-keep-copy", events = events_text(count), age = age_text(now - ok)));
            (Health::Failed, msg, keep)
        }
        (None, Some(ok)) => (Health::Synced, tr!("cal-connect-synced", age = age_text(now - ok)), None),
        (None, None) => (Health::Never, tr!("cal-connect-never"), None),
    }
}
