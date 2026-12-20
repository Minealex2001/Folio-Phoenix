//! WebDAV XML: a tiny namespace-aware tree over `quick-xml`, the multistatus reader
//! (RFC 4918 §13) and the request bodies CalDAV needs.
//!
//! Elements are matched by namespace URI and local name, never by prefix: servers write `d:`,
//! `D:`, `ns0:`, a default namespace, `cal:`/`C:` for CalDAV, `CS:` for CalendarServer and `ICAL:`
//! / `x1:` for Apple's namespace.

use folio_i18n::tr;
use quick_xml::events::Event;
use quick_xml::name::ResolveResult;
use quick_xml::reader::NsReader;

use super::super::provider::{FetchError, FetchErrorKind};
use super::url::{Url, decode_path};

pub(crate) const DAV: &str = "DAV:";
pub(crate) const CALDAV: &str = "urn:ietf:params:xml:ns:caldav";
pub(crate) const CS: &str = "http://calendarserver.org/ns/";
pub(crate) const APPLE: &str = "http://apple.com/ns/ical/";

/// One element: namespace URI (empty when unbound), local name, its text (concatenated, entities
/// resolved) and its child elements.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct El {
    pub ns: String,
    pub name: String,
    pub text: String,
    /// Attributes by local name (`<C:comp name="VEVENT"/>`).
    pub attrs: Vec<(String, String)>,
    pub kids: Vec<El>,
}

impl El {
    pub fn is(&self, ns: &str, name: &str) -> bool {
        self.ns == ns && self.name == name
    }
    pub fn child(&self, ns: &str, name: &str) -> Option<&El> {
        self.kids.iter().find(|k| k.is(ns, name))
    }
    pub fn children<'a>(&'a self, ns: &'a str, name: &'a str) -> impl Iterator<Item = &'a El> + 'a {
        self.kids.iter().filter(move |k| k.is(ns, name))
    }
    /// Whether any descendant (or itself) is `ns:name`.
    pub fn contains(&self, ns: &str, name: &str) -> bool {
        self.is(ns, name) || self.kids.iter().any(|k| k.contains(ns, name))
    }
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
    pub fn trimmed(&self) -> &str {
        self.text.trim()
    }
}

fn bad(msg: impl Into<String>) -> FetchError {
    FetchError::new(FetchErrorKind::BadData, msg)
}

/// Parse an XML document into its root element.
pub(crate) fn parse(xml: &str) -> Result<El, FetchError> {
    const MAX_DEPTH: usize = 64;
    let mut r = NsReader::from_str(xml);
    let mut stack: Vec<El> = Vec::new();
    let mut root: Option<El> = None;
    let start = |res: ResolveResult, s: &quick_xml::events::BytesStart| El {
        ns: match res {
            ResolveResult::Bound(ns) => ns.as_ref().to_string(),
            _ => String::new(),
        },
        name: s.local_name().as_ref().to_string(),
        attrs: s
            .attributes()
            .flatten()
            .map(|a| (a.key.local_name().as_ref().to_string(), a.normalized_value(quick_xml::XmlVersion::Implicit1_0).map(|v| v.into_owned()).unwrap_or_default()))
            .collect(),
        ..El::default()
    };
    loop {
        let (res, ev) = r.read_resolved_event().map_err(|e| bad(tr!("cal-provider-caldav-xml-unreadable", detail = e.to_string())))?;
        match ev {
            Event::Start(s) => {
                if stack.len() >= MAX_DEPTH {
                    return Err(bad(tr!("cal-provider-caldav-xml-nested")));
                }
                stack.push(start(res, &s));
            }
            Event::Empty(s) => {
                let el = start(res, &s);
                match stack.last_mut() {
                    Some(p) => p.kids.push(el),
                    None => root = root.or(Some(el)),
                }
            }
            Event::End(_) => {
                let Some(el) = stack.pop() else { return Err(bad(tr!("cal-provider-caldav-xml-malformed"))) };
                match stack.last_mut() {
                    Some(p) => p.kids.push(el),
                    None => root = root.or(Some(el)),
                }
            }
            Event::Text(t) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&t.xml10_content());
                }
            }
            Event::CData(t) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(t.as_ref());
                }
            }
            Event::GeneralRef(g) => {
                if let Some(top) = stack.last_mut() {
                    if g.is_char_ref() {
                        if let Ok(Some(c)) = g.resolve_char_ref() {
                            top.text.push(c);
                        }
                    } else {
                        let name = g.xml10_content();
                        top.text.push_str(match name.as_ref() {
                            "amp" => "&",
                            "lt" => "<",
                            "gt" => ">",
                            "quot" => "\"",
                            "apos" => "'",
                            _ => "",
                        });
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    root.ok_or_else(|| bad(tr!("cal-provider-caldav-xml-empty")))
}

/// One `DAV:response` of a multistatus.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Resp {
    /// The `href` resolved against the request URL.
    pub url: Option<Url>,
    /// Its decoded path (the id we keep).
    pub path: String,
    /// `DAV:status` of the whole response (deleted members in a sync report: 404; truncation: 507).
    pub status: Option<u16>,
    /// Properties found (from `propstat`s with a 2xx status).
    pub props: Vec<El>,
    /// The `DAV:error` element, if any.
    pub error: Option<El>,
}

impl Resp {
    pub fn prop(&self, ns: &str, name: &str) -> Option<&El> {
        self.props.iter().find(|p| p.is(ns, name))
    }
    pub fn prop_text(&self, ns: &str, name: &str) -> Option<String> {
        self.prop(ns, name).map(|p| p.trimmed().to_string()).filter(|s| !s.is_empty())
    }
    /// The first `DAV:href` inside a property (`current-user-principal`, `calendar-home-set`).
    pub fn prop_href(&self, ns: &str, name: &str) -> Option<String> {
        self.prop(ns, name).and_then(|p| p.child(DAV, "href")).map(|h| h.trimmed().to_string()).filter(|s| !s.is_empty())
    }
}

/// `HTTP/1.1 404 Not Found` → 404.
pub(crate) fn status_code(s: &str) -> Option<u16> {
    s.split_whitespace().nth(1).and_then(|c| c.parse().ok())
}

/// A parsed `DAV:multistatus`: its responses and its `DAV:sync-token` (sync reports).
#[derive(Clone, Debug, Default)]
pub(crate) struct Multistatus {
    pub responses: Vec<Resp>,
    pub sync_token: Option<String>,
}

pub(crate) fn multistatus(xml: &str, base: &Url) -> Result<Multistatus, FetchError> {
    let root = parse(xml)?;
    if !root.is(DAV, "multistatus") {
        return Err(bad(tr!("cal-provider-caldav-xml-multistatus")));
    }
    let mut out = Multistatus { sync_token: root.child(DAV, "sync-token").map(|t| t.trimmed().to_string()).filter(|s| !s.is_empty()), ..Default::default() };
    for r in root.children(DAV, "response") {
        let href = r.child(DAV, "href").map(|h| h.trimmed().to_string()).unwrap_or_default();
        let url = base.join(&href);
        let path = url.as_ref().map(|u| decode_path(&u.path)).unwrap_or_else(|| decode_path(&href));
        let mut resp = Resp { url, path, status: r.child(DAV, "status").and_then(|s| status_code(s.trimmed())), error: r.child(DAV, "error").cloned(), ..Default::default() };
        for ps in r.children(DAV, "propstat") {
            let code = ps.child(DAV, "status").and_then(|s| status_code(s.trimmed())).unwrap_or(200);
            if (200..300).contains(&code)
                && let Some(prop) = ps.child(DAV, "prop")
            {
                resp.props.extend(prop.kids.iter().cloned());
            }
        }
        out.responses.push(resp);
    }
    Ok(out)
}

/// Escape text for an XML element.
pub(crate) fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c => o.push(c),
        }
    }
    o
}

const HEAD: &str = r#"<?xml version="1.0" encoding="utf-8"?>"#;
const NS: &str = r#"xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:cs="http://calendarserver.org/ns/" xmlns:ic="http://apple.com/ns/ical/""#;

/// PROPFIND for discovery (RFC 5397 §3 `current-user-principal`, RFC 4791 §6.2.1
/// `calendar-home-set`, plus what tells a calendar collection apart).
pub(crate) fn propfind_discovery() -> String {
    format!(
        "{HEAD}<d:propfind {NS}><d:prop><d:current-user-principal/><c:calendar-home-set/><d:resourcetype/><d:displayname/></d:prop></d:propfind>"
    )
}

/// PROPFIND (Depth 1 on the home set) listing calendars: RFC 4791 §5.2.3
/// `supported-calendar-component-set`, RFC 3744 §5.4 `current-user-privilege-set`, RFC 6578 §4
/// `sync-token`, CalendarServer `getctag`, Apple `calendar-color`.
pub(crate) fn propfind_calendars() -> String {
    format!(
        "{HEAD}<d:propfind {NS}><d:prop><d:resourcetype/><d:displayname/><c:supported-calendar-component-set/><d:current-user-privilege-set/><d:sync-token/><cs:getctag/><ic:calendar-color/><d:supported-report-set/></d:prop></d:propfind>"
    )
}

/// RFC 6578 §3.2 sync-collection, sync-level 1, asking only for ETags (data comes by multiget).
pub(crate) fn sync_collection(token: Option<&str>) -> String {
    let t = token.map(esc).unwrap_or_default();
    format!(
        "{HEAD}<d:sync-collection {NS}><d:sync-token>{t}</d:sync-token><d:sync-level>1</d:sync-level><d:prop><d:getetag/></d:prop></d:sync-collection>"
    )
}

/// RFC 4791 §7.8 calendar-query for every VEVENT's ETag (fallback for servers without
/// sync-collection).
pub(crate) fn query_etags() -> String {
    format!(
        "{HEAD}<c:calendar-query {NS}><d:prop><d:getetag/></d:prop><c:filter><c:comp-filter name=\"VCALENDAR\"><c:comp-filter name=\"VEVENT\"/></c:comp-filter></c:filter></c:calendar-query>"
    )
}

/// RFC 4791 §7.9 calendar-multiget of the given (absolute-path, encoded) hrefs.
pub(crate) fn multiget(hrefs: &[String]) -> String {
    let mut s = format!("{HEAD}<c:calendar-multiget {NS}><d:prop><d:getetag/><c:calendar-data/></d:prop>");
    for h in hrefs {
        s.push_str("<d:href>");
        s.push_str(&esc(h));
        s.push_str("</d:href>");
    }
    s.push_str("</c:calendar-multiget>");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_do_not_matter() {
        let a = r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>/a/</D:href><D:propstat><D:prop><D:displayname>A &amp; B</D:displayname></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>"#;
        let b = r#"<multistatus xmlns="DAV:"><response><href>/a/</href><propstat><prop><displayname><![CDATA[A & B]]></displayname></prop><status>HTTP/1.1 200 OK</status></propstat></response></multistatus>"#;
        let base = Url::parse("https://h.org/").unwrap();
        for x in [a, b] {
            let m = multistatus(x, &base).unwrap();
            assert_eq!(m.responses.len(), 1);
            assert_eq!(m.responses[0].path, "/a/");
            assert_eq!(m.responses[0].prop_text(DAV, "displayname").as_deref(), Some("A & B"));
        }
    }

    #[test]
    fn failed_propstats_are_ignored_and_status_read() {
        let x = r#"<d:multistatus xmlns:d="DAV:"><d:response><d:href>/x.ics</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>
        <d:response><d:href>/y.ics</d:href><d:propstat><d:prop><d:getetag/></d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat></d:response><d:sync-token>tok&#38;1</d:sync-token></d:multistatus>"#;
        let m = multistatus(x, &Url::parse("https://h.org/c/").unwrap()).unwrap();
        assert_eq!(m.responses[0].status, Some(404));
        assert!(m.responses[1].props.is_empty());
        assert_eq!(m.sync_token.as_deref(), Some("tok&1"));
    }

    #[test]
    fn not_xml_is_bad_data() {
        assert_eq!(multistatus("<html><body>hi</body></html>", &Url::parse("https://h.org/").unwrap()).unwrap_err().kind, FetchErrorKind::BadData);
        assert!(parse("<a><b></a>").is_err());
    }
}
