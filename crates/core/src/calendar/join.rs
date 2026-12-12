//! Finding the link to join an online meeting (Teams, Zoom, Google Meet, Webex, Jitsi) in an event:
//! its URL, its place or its notes. Calendars put it in any of them (Outlook writes the Teams link in
//! the description between `<…>`), so all three are searched, in that order.
//!
//! Provider-agnostic: it reads [`super::ItemData`] fields only, wherever the event came from.

/// The service a join link belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinKind {
    Teams,
    Zoom,
    Meet,
    Webex,
    Jitsi,
}

impl JoinKind {
    /// How the service is called on the button («Unirse a Teams»).
    pub fn name(self) -> &'static str {
        match self {
            JoinKind::Teams => "Teams",
            JoinKind::Zoom => "Zoom",
            JoinKind::Meet => "Meet",
            JoinKind::Webex => "Webex",
            JoinKind::Jitsi => "Jitsi",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinLink {
    pub kind: JoinKind,
    pub url: String,
}

/// The `https://…` addresses in `text`, in order (trailing punctuation and `>`/`)` removed).
fn urls(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices("https://").map(move |(i, _)| {
        let rest = &text[i..];
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '|')).unwrap_or(rest.len());
        rest[..end].trim_end_matches(['.', ',', ';', ':', ')', ']', '}', '!', '?'])
    })
}

/// The service of a meeting address, if it is one.
pub fn kind_of(url: &str) -> Option<JoinKind> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.split(':').next().unwrap_or(host).to_ascii_lowercase();
    let under = |d: &str| host == d || host.ends_with(&format!(".{d}"));
    let path = path.to_ascii_lowercase();
    if (under("teams.microsoft.com") && (path.starts_with("l/meetup-join") || path.starts_with("meet/")))
        || (under("teams.live.com") && path.starts_with("meet"))
    {
        return Some(JoinKind::Teams);
    }
    if (under("zoom.us") || under("zoomgov.com")) && (path.starts_with("j/") || path.starts_with("my/") || path.starts_with("w/") || path.starts_with("s/")) {
        return Some(JoinKind::Zoom);
    }
    if host == "meet.google.com" && path.len() >= 3 && !path.starts_with("_meet") {
        return Some(JoinKind::Meet);
    }
    if under("webex.com") && (path.starts_with("meet/") || path.starts_with("join/") || path.contains("j.php") || path.starts_with("wbxmjs/")) {
        return Some(JoinKind::Webex);
    }
    if host == "meet.jit.si" && !path.is_empty() {
        return Some(JoinKind::Jitsi);
    }
    None
}

/// The first meeting link in the event's URL, place or notes.
pub fn find_join(url: Option<&str>, location: &str, notes: &str) -> Option<JoinLink> {
    url.into_iter()
        .chain([location, notes])
        .flat_map(urls)
        .find_map(|u| kind_of(u).map(|kind| JoinLink { kind, url: u.to_string() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_each_service_and_cleans_the_address() {
        let teams = "Reunión de Microsoft Teams\nUnirse: <https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc%40thread.v2/0?context=%7b%22Tid%22%7d>\nId. de reunión: 123";
        let j = find_join(None, "", teams).unwrap();
        assert_eq!(j.kind, JoinKind::Teams);
        assert_eq!(j.url, "https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc%40thread.v2/0?context=%7b%22Tid%22%7d");

        let z = find_join(None, "https://us02web.zoom.us/j/8812345678?pwd=abc.", "").unwrap();
        assert_eq!((z.kind, z.url.as_str()), (JoinKind::Zoom, "https://us02web.zoom.us/j/8812345678?pwd=abc"));

        let m = find_join(Some("https://meet.google.com/abc-defg-hij"), "Sala 2", "").unwrap();
        assert_eq!(m.kind, JoinKind::Meet);
        assert_eq!(find_join(None, "", "(https://acme.webex.com/meet/ana)").unwrap().kind, JoinKind::Webex);
        assert_eq!(find_join(None, "", "https://meet.jit.si/Folio-sync").unwrap().kind, JoinKind::Jitsi);
        assert_eq!(find_join(None, "", "https://teams.live.com/meet/9876").unwrap().kind, JoinKind::Teams);
    }

    #[test]
    fn ignores_other_links_and_takes_the_first_meeting() {
        assert_eq!(find_join(Some("https://example.org/agenda"), "https://zoom.us/pricing", "http://meet.google.com/abc-defg-hij"), None);
        assert_eq!(find_join(None, "", "https://teams.microsoft.com/downloads"), None);
        assert_eq!(find_join(None, "", "https://evilzoom.us/j/1"), None);
        let both = "Agenda: https://example.org/x\nZoom: https://zoom.us/j/1\nMeet: https://meet.google.com/aaa-bbbb-ccc";
        assert_eq!(find_join(None, "", both).unwrap().kind, JoinKind::Zoom);
    }
}
