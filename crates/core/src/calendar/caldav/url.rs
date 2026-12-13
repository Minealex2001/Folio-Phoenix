//! Just enough URL handling for CalDAV: absolute `http(s)` URLs, resolving the `href`s a server
//! returns (absolute URLs, absolute paths or relative paths, RFC 3986 §5.2), comparing paths, and
//! deciding where the `Authorization` header may go.

/// An absolute `http`/`https` URL split in parts. `path` keeps its percent-encoding and includes
/// the query, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Url {
    pub scheme: String,
    /// Lower case, without port.
    pub host: String,
    pub port: Option<u16>,
    /// Starts with `/`.
    pub path: String,
}

impl Url {
    pub fn parse(s: &str) -> Option<Url> {
        let s = s.trim();
        let (scheme, rest) = s.split_once("://")?;
        let scheme = scheme.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return None;
        }
        let (auth, path) = match rest.find(['/', '?', '#']) {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        // user:pass@ in the URL is never used (credentials travel separately).
        let auth = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
        let (host, port) = match auth.rsplit_once(':') {
            Some((h, p)) if !h.ends_with(']') || h.starts_with('[') => match p.parse::<u16>() {
                Ok(p) => (h, Some(p)),
                Err(_) if p.is_empty() => (h, None),
                Err(_) => return None,
            },
            _ => (auth, None),
        };
        if host.is_empty() || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return None;
        }
        let path = path.split('#').next().unwrap_or("/");
        let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
        let default = if scheme == "https" { 443 } else { 80 };
        Some(Url { scheme, host: host.to_ascii_lowercase(), port: port.filter(|p| *p != default), path })
    }

    pub fn origin(&self) -> String {
        match self.port {
            Some(p) => format!("{}://{}:{p}", self.scheme, self.host),
            None => format!("{}://{}", self.scheme, self.host),
        }
    }

    pub fn as_string(&self) -> String {
        format!("{}{}", self.origin(), self.path)
    }

    pub fn same_origin(&self, o: &Url) -> bool {
        self.scheme == o.scheme && self.host == o.host && self.port == o.port
    }

    /// Resolve a reference found in a response (`href`, `Location`) against this URL.
    pub fn join(&self, r: &str) -> Option<Url> {
        let r = r.trim();
        if r.is_empty() {
            return Some(self.clone());
        }
        if r.contains("://") {
            return Url::parse(r);
        }
        if let Some(rest) = r.strip_prefix("//") {
            return Url::parse(&format!("{}://{rest}", self.scheme));
        }
        let path = if r.starts_with('/') {
            r.to_string()
        } else {
            let base = self.path.split('?').next().unwrap_or("/");
            let dir = &base[..base.rfind('/').map_or(0, |i| i + 1)];
            format!("{dir}{r}")
        };
        Some(Url { path: remove_dots(&path), ..self.clone() })
    }

    /// This URL with a trailing `/` on its path (collections).
    pub fn as_dir(&self) -> Url {
        let mut u = self.clone();
        if !u.path.ends_with('/') && !u.path.contains('?') {
            u.path.push('/');
        }
        u
    }
}

fn remove_dots(path: &str) -> String {
    let (p, q) = match path.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (path, None),
    };
    let mut out: Vec<&str> = Vec::new();
    let segs: Vec<&str> = p.split('/').collect();
    for (i, s) in segs.iter().enumerate() {
        match *s {
            "." => {
                if i == segs.len() - 1 {
                    out.push("");
                }
            }
            ".." => {
                if out.len() > 1 {
                    out.pop();
                }
                if i == segs.len() - 1 {
                    out.push("");
                }
            }
            s => out.push(s),
        }
    }
    let mut r = out.join("/");
    if !r.starts_with('/') {
        r.insert(0, '/');
    }
    if let Some(q) = q {
        r.push('?');
        r.push_str(q);
    }
    r
}

/// Percent-decode a path (`%40` → `@`). Invalid escapes and non-UTF-8 results are kept as they are.
pub(crate) fn decode_path(p: &str) -> String {
    let b = p.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| p.to_string())
}

fn hex(c: u8) -> Option<u8> {
    (c as char).to_digit(16).map(|d| d as u8)
}

/// Percent-encode a decoded path for a request line: unreserved characters, `/` and the
/// sub-delimiters that are safe in a path stay; everything else is `%XX` (RFC 3986 §3.3).
pub(crate) fn encode_path(p: &str) -> String {
    let mut out = String::with_capacity(p.len());
    for &c in p.as_bytes() {
        if c.is_ascii_alphanumeric() || b"-._~/!$&'()*+,;=:@".contains(&c) {
            out.push(c as char);
        } else {
            out.push_str(&format!("%{c:02X}"));
        }
    }
    out
}

/// The canonical form of a server path used as an item id: decoded, without scheme and host.
pub(crate) fn canonical_path(u: &Url) -> String {
    decode_path(&u.path)
}

/// Whether the account's credentials may be sent to `target`, given the account's base URL.
///
/// - Never over plain `http` to another host, never from `https` down to `http`.
/// - Same scheme, host and port as the base: yes.
/// - iCloud: any `https` host under `icloud.com` (discovery points at `pNN-caldav.icloud.com`).
/// - Anything else: no. A server must not be able to send us, with the user's password, to a host
///   it may not control (without a public-suffix list, "same parent domain" cannot be told apart
///   from `*.co.uk`). A server whose calendars live on another host then answers 401, and the
///   user types that host's address instead.
pub(crate) fn may_send_auth(base: &Url, target: &Url, icloud: bool) -> bool {
    if base.same_origin(target) {
        return true;
    }
    if target.scheme != "https" {
        return false;
    }
    icloud && (target.host == "icloud.com" || target.host.ends_with(".icloud.com"))
}

/// `Basic` credentials (RFC 7617).
pub(crate) fn basic_auth(user: &str, password: &str) -> String {
    format!("Basic {}", base64(format!("{user}:{password}").as_bytes()))
}

fn base64(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_join() {
        let u = Url::parse("https://Cal.Example.org:443/dav/cal/").unwrap();
        assert_eq!(u.as_string(), "https://cal.example.org/dav/cal/");
        assert_eq!(u.join("/x/y.ics").unwrap().as_string(), "https://cal.example.org/x/y.ics");
        assert_eq!(u.join("y.ics").unwrap().as_string(), "https://cal.example.org/dav/cal/y.ics");
        assert_eq!(u.join("../other/").unwrap().as_string(), "https://cal.example.org/dav/other/");
        assert_eq!(u.join("https://p42-caldav.icloud.com:443/1/calendars/").unwrap().as_string(), "https://p42-caldav.icloud.com/1/calendars/");
        assert_eq!(Url::parse("http://127.0.0.1:5232").unwrap().as_string(), "http://127.0.0.1:5232/");
        assert!(Url::parse("ftp://x.org/").is_none());
        assert!(Url::parse("https://").is_none());
        assert!(Url::parse("https://a b/").is_none());
        assert_eq!(Url::parse("https://u:p@h.org/x").unwrap().host, "h.org");
    }

    #[test]
    fn paths_round_trip() {
        assert_eq!(decode_path("/cal/a%40b.ics"), "/cal/a@b.ics");
        assert_eq!(decode_path("/x%2"), "/x%2");
        assert_eq!(encode_path("/cal/a b%.ics"), "/cal/a%20b%25.ics");
        assert_eq!(encode_path("/c/ñ"), "/c/%C3%B1");
    }

    #[test]
    fn auth_only_where_it_belongs() {
        let b = Url::parse("https://dav.example.org/").unwrap();
        let ok = |s: &str, ic: bool| may_send_auth(&b, &Url::parse(s).unwrap(), ic);
        assert!(ok("https://dav.example.org/x", false));
        assert!(!ok("https://cal.example.org/x", false));
        assert!(!ok("https://dav.example.org:8443/x", false));
        assert!(!ok("http://cal.example.org/x", false));
        assert!(!ok("https://evil.org/x", false));
        assert!(!ok("https://example.org.evil.com/", false));
        let ic = Url::parse("https://caldav.icloud.com/").unwrap();
        assert!(may_send_auth(&ic, &Url::parse("https://p42-caldav.icloud.com/1/").unwrap(), true));
        assert!(!may_send_auth(&ic, &Url::parse("https://icloud.com.evil.org/").unwrap(), true));
        let co = Url::parse("https://dav.co.uk/").unwrap();
        assert!(!may_send_auth(&co, &Url::parse("https://evil.co.uk/").unwrap(), false));
    }

    #[test]
    fn basic_auth_is_base64() {
        // RFC 4648 test vectors (no credential-shaped literals: secret scanners flag those).
        for (raw, enc) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(raw.as_bytes()), enc);
        }
        assert_eq!(basic_auth("usuario", "clave"), format!("Basic {}", base64(b"usuario:clave"))); // ggignore
    }
}
