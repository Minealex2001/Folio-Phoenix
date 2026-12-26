//! WebDAV as a place for files (RFC 4918): the address a person types and what a folder has. No network here; the
//! XML and the addresses are the calendars' (`calendar::caldav`).

use std::net::IpAddr;

use crate::calendar::FetchError;
use crate::calendar::caldav::url::{Url, decode_path, encode_path};
use crate::calendar::caldav::xml::{DAV, multistatus};

/// `Authorization` for a user and a password (RFC 7617).
pub fn basic_auth(user: &str, password: &str) -> String {
    crate::calendar::caldav::url::basic_auth(user, password)
}

/// `PROPFIND` for what a folder has: names, sizes and which ones are folders.
pub const LISTING: &str = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/><d:getcontentlength/></d:prop></d:propfind>"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressError {
    Invalid,
    /// `http` on the internet: the password would go in the clear.
    NotSecure,
}

/// The address of a folder, as typed: without `http(s)://` it is the home network's or the internet's.
pub fn address(typed: &str) -> Result<String, AddressError> {
    let t = typed.trim();
    let u = if t.contains("://") {
        Url::parse(t)
    } else {
        Url::parse(&format!("https://{t}")).map(|u| if at_home(&u.host) { Url::parse(&format!("http://{t}")).unwrap_or(u) } else { u })
    };
    let mut u = u.filter(|u| !u.path.contains('?')).ok_or(AddressError::Invalid)?.as_dir();
    // As people see it, or already encoded.
    u.path = encode_path(&decode_path(&u.path));
    if u.scheme == "http" && !at_home(&u.host) {
        return Err(AddressError::NotSecure);
    }
    Ok(u.as_string())
}

/// This computer, or its own network: by address, or a name only that network knows.
fn at_home(host: &str) -> bool {
    if let Ok(ip) = host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
        return match ip {
            // (100.64/10: a network of one's own over the internet, already encrypted)
            IpAddr::V4(a) => a.is_loopback() || a.is_private() || a.is_link_local() || (a.octets()[0] == 100 && a.octets()[1] & 0xc0 == 64),
            IpAddr::V6(a) => a.is_loopback() || a.is_unique_local() || a.is_unicast_link_local(),
        };
    }
    !host.contains('.') || [".local", ".lan", ".home", ".home.arpa", ".internal"].iter().any(|e| host.ends_with(e))
}

/// The address of `rel` (made of plain names and `/`) inside a folder.
pub fn inside(folder: &str, rel: &str, dir: bool) -> String {
    format!("{folder}{}{}", encode_path(rel), if dir && !rel.is_empty() { "/" } else { "" })
}

/// `(name, size, is a folder)` of what `folder` has, from the answer to [`LISTING`] with `Depth: 1`.
pub fn listing(xml: &str, folder: &str) -> Result<Vec<(String, u64, bool)>, FetchError> {
    let Some(base) = Url::parse(folder) else { return Ok(Vec::new()) };
    let own = decode_path(&base.path);
    let own = own.trim_end_matches('/');
    let mut out = Vec::new();
    for r in multistatus(xml, &base)?.responses {
        // Only its children: never itself, nor anything a server says from somewhere else.
        let Some(name) = r.path.trim_end_matches('/').strip_prefix(own).and_then(|n| n.strip_prefix('/')) else { continue };
        if name.is_empty() || name.contains('/') || r.status.is_some_and(|s| s >= 300) {
            continue;
        }
        let dir = r.prop(DAV, "resourcetype").is_some_and(|t| t.contains(DAV, "collection"));
        let size = r.prop_text(DAV, "getcontentlength").and_then(|s| s.parse().ok()).unwrap_or(0);
        out.push((name.to_string(), size, dir));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_password_only_goes_in_the_clear_at_home() {
        for (typed, is) in [
            ("192.168.1.10:5005/copias", "http://192.168.1.10:5005/copias/"),
            ("nas:5005", "http://nas:5005/"),
            ("nas.local/dav", "http://nas.local/dav/"),
            ("https://192.168.1.10:5006/", "https://192.168.1.10:5006/"),
            ("nube.example.org/dav/Mis copias", "https://nube.example.org/dav/Mis%20copias/"),
            ("https://nube.example.org/dav/Mis%20copias/", "https://nube.example.org/dav/Mis%20copias/"),
            ("http://100.100.1.2/x", "http://100.100.1.2/x/"),
        ] {
            assert_eq!(address(typed).as_deref(), Ok(is), "{typed}");
        }
        for bad in ["http://nube.example.org/dav", "http://8.8.8.8/", "http://100.200.1.2/", "http://local.example.org"] {
            assert_eq!(address(bad), Err(AddressError::NotSecure), "{bad}");
        }
        for bad in ["", "ftp://nas/", "https://", "https://a/?x=1", "file:///etc"] {
            assert_eq!(address(bad), Err(AddressError::Invalid), "{bad}");
        }
    }

    #[test]
    fn a_folder_lists_its_children_only() {
        let xml = r#"<D:multistatus xmlns:D="DAV:">
<D:response><D:href>/dav/Mis%20copias/</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
<D:response><D:href>http://nas:5005/dav/Mis%20copias/Folio</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat><D:propstat><D:prop><D:getcontentlength/></D:prop><D:status>HTTP/1.1 404 Not Found</D:status></D:propstat></D:response>
<D:response><D:href>/dav/Mis%20copias/a.json</D:href><D:propstat><D:prop><D:resourcetype/><D:getcontentlength>12</D:getcontentlength></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
<D:response><D:href>/dav/Mis%20copias/Folio/dentro</D:href></D:response>
<D:response><D:href>/otra/cosa</D:href></D:response>
</D:multistatus>"#;
        assert_eq!(listing(xml, "http://nas:5005/dav/Mis%20copias/").unwrap(), [("Folio".to_string(), 0, true), ("a.json".to_string(), 12, false)]);
        assert_eq!(inside("http://nas/", "Folio/a", true), "http://nas/Folio/a/");
        assert_eq!(inside("http://nas/x/", "", true), "http://nas/x/");
    }
}
