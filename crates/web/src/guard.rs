//! SSRF protection: which addresses and URLs Folio never opens, and a resolver that only ever returns
//! addresses that passed the check (so DNS rebinding cannot swap a public name for `127.0.0.1` between
//! the check and the connection: ureq connects to exactly what this resolver returned).

use crate::WebError;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use url::{Host, Url};

fn blocked_v4(a: Ipv4Addr) -> bool {
    let o = a.octets();
    a.is_loopback()
        || a.is_unspecified()
        || a.is_private()
        || a.is_link_local()
        || a.is_multicast()
        || a.is_broadcast()
        || a.is_documentation()
        || o[0] == 0
        || o[0] >= 240 // reserved
        || (o[0] == 100 && (o[1] & 0xc0) == 64) // CGNAT 100.64/10
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // IETF protocol assignments
        || (o[0] == 198 && (o[1] & 0xfe) == 18) // benchmarking 198.18/15
}

fn embedded_v4(a: Ipv6Addr) -> Option<Ipv4Addr> {
    let s = a.segments();
    let v4 = |hi: u16, lo: u16| Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8);
    if s[..5] == [0; 5] && (s[5] == 0xffff || s[5] == 0) {
        return Some(v4(s[6], s[7])); // ::ffff:a.b.c.d (mapped) and ::a.b.c.d (compatible)
    }
    if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0; 4] {
        return Some(v4(s[6], s[7])); // NAT64 64:ff9b::/96
    }
    None
}

/// True for every address that is this computer, the local network or not routable on the public internet.
pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => blocked_v4(a),
        IpAddr::V6(a) => {
            if let Some(v4) = embedded_v4(a) {
                return blocked_v4(v4);
            }
            let s = a.segments();
            a.is_loopback()
                || a.is_unspecified()
                || a.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00 // unique local fc00::/7
                || (s[0] & 0xffc0) == 0xfe80 // link local
                || (s[0] & 0xffc0) == 0xfec0 // site local
                || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
        }
    }
}

fn local_name(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    h == "localhost"
        || ["localhost", "local", "internal", "home.arpa"].iter().any(|s| h.ends_with(&format!(".{s}")))
}

/// Validates a URL for fetching: `http`/`https`, no credentials, a host that is not local.
pub fn check_url(raw: &str) -> Result<Url, WebError> {
    check_url_with(raw, false)
}

/// [`check_url`]; `allow_loopback` is for tests that play the web with a local server.
pub(crate) fn check_url_with(raw: &str, allow_loopback: bool) -> Result<Url, WebError> {
    let url = Url::parse(raw.trim()).map_err(|_| WebError::BadUrl)?;
    if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() || url.password().is_some() {
        return Err(WebError::BadUrl);
    }
    match url.host() {
        None => Err(WebError::BadUrl),
        Some(Host::Ipv4(a)) if blocked(a.into(), allow_loopback) => Err(WebError::Local { host: a.to_string() }),
        Some(Host::Ipv6(a)) if blocked(a.into(), allow_loopback) => Err(WebError::Local { host: a.to_string() }),
        Some(Host::Domain(d)) if local_name(d) && !local_allowed() => Err(WebError::Local { host: d.to_string() }),
        Some(_) => Ok(url),
    }
}

/// Debug builds only: `FOLIO_WEB_TEST_ALLOW_LOCAL=1` lets the app's UI tests use a local server. Release builds
/// do not contain this check at all.
#[cfg(debug_assertions)]
fn local_allowed() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("FOLIO_WEB_TEST_ALLOW_LOCAL").is_ok_and(|v| v == "1");
        if on {
            folio_log::warn("web: local addresses allowed for tests", &[]);
        }
        on
    })
}
#[cfg(not(debug_assertions))]
fn local_allowed() -> bool {
    false
}

fn blocked(ip: IpAddr, allow_loopback: bool) -> bool {
    is_blocked_ip(ip) && !(allow_loopback && ip.is_loopback()) && !local_allowed()
}

/// Resolver for ureq: the system's, minus every blocked address. Fails when none is left.
#[derive(Debug, Default)]
pub struct SafeResolver {
    /// Tests only: lets loopback through so a local server can play the web.
    pub allow_loopback: bool,
}

impl Resolver for SafeResolver {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let all = DefaultResolver::default().resolve(uri, config, timeout)?;
        let mut out = self.empty();
        for a in all.iter() {
            if !blocked(a.ip(), self.allow_loopback) {
                out.push(*a);
            }
        }
        if out.is_empty() {
            let host = uri.host().unwrap_or("").to_string();
            return Err(ureq::Error::Other(Box::new(LocalHost(host))));
        }
        Ok(out)
    }
}

/// Carried inside `ureq::Error::Other` so `fetch` can turn it back into [`WebError::Local`].
#[derive(Debug)]
pub struct LocalHost(pub String);
impl std::fmt::Display for LocalHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "local address: {}", self.0)
    }
}
impl std::error::Error for LocalHost {}


#[cfg(test)]
mod tests {
    use super::*;

    fn b(s: &str) -> bool {
        is_blocked_ip(s.parse().unwrap())
    }

    #[test]
    fn ips() {
        for s in [
            "127.0.0.1", "0.0.0.0", "0.1.2.3", "10.1.2.3", "172.16.0.1", "172.31.255.255", "192.168.1.1", "169.254.169.254",
            "100.64.0.1", "100.127.255.255", "224.0.0.1", "255.255.255.255", "192.0.2.1", "198.51.100.1", "203.0.113.9",
            "::1", "::", "fe80::1", "fc00::1", "fd12::1", "fec0::1", "ff02::1", "2001:db8::1",
            "::ffff:127.0.0.1", "::ffff:10.0.0.1", "::127.0.0.1", "64:ff9b::7f00:1", "64:ff9b::a00:1", "::ffff:169.254.1.1",
        ] {
            assert!(b(s), "{s} should be blocked");
        }
        for s in ["8.8.8.8", "1.1.1.1", "172.32.0.1", "100.128.0.1", "93.184.216.34", "2606:4700::1111", "::ffff:8.8.8.8", "64:ff9b::808:808"] {
            assert!(!b(s), "{s} should be allowed");
        }
    }

    #[test]
    fn urls() {
        assert!(check_url("https://example.com/a?b=1").is_ok());
        assert!(check_url("http://93.184.216.34/").is_ok());
        for bad in ["ftp://example.com", "file:///etc/passwd", "javascript:alert(1)", "nonsense", "https://u:p@example.com/", "https://u@example.com/"] {
            assert_eq!(check_url(bad), Err(WebError::BadUrl), "{bad}");
        }
        for local in [
            "http://localhost/", "http://LOCALHOST:8080/", "http://a.localhost/", "http://printer.local/", "http://x.internal/",
            "http://router.home.arpa/", "http://127.0.0.1:9/", "http://[::1]/", "http://[::ffff:7f00:1]/", "http://10.0.0.1/",
            "http://2130706433/", "http://0x7f.1/", "http://localhost./",
        ] {
            assert!(matches!(check_url(local), Err(WebError::Local { .. })), "{local}");
        }
    }
}
