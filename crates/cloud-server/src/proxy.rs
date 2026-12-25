//! Who is calling, behind a proxy such as Caddy: the limits per address would otherwise count everybody as
//! one. `X-Forwarded-For` is read only when the connection comes from a proxy named with `--trusted-proxy`;
//! from anyone else it is ignored, because anyone can write it.

use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::HeaderMap;
use axum::middleware::Next;
use axum::response::Response;

/// Addresses whose `X-Forwarded-For` is believed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Trusted {
    nets: Vec<(IpAddr, u8)>,
    /// They are Cloudflare's tunnel, which writes the caller's address in [`CF_CALLER`] whatever the caller sent.
    cloudflare: bool,
}

/// One address, the visitor's (developers.cloudflare.com/fundamentals/reference/http-headers).
pub(crate) const CF_CALLER: &str = "cf-connecting-ip";

impl Trusted {
    /// Addresses and ranges separated by commas (`10.0.0.2, 172.16.0.0/12`), or `private`: this computer and
    /// the private networks (a proxy in the same Docker network).
    pub fn parse(s: &str) -> Result<Trusted> {
        let mut v = Vec::new();
        for p in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            if p == "private" {
                v.extend(["127.0.0.0/8", "10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "::1/128", "fc00::/7"].map(|n| net(n).expect("built in")));
            } else {
                v.push(net(p)?);
            }
        }
        if v.is_empty() {
            bail!("no address");
        }
        Ok(Trusted { nets: v, cloudflare: false })
    }

    /// The program of a tunnel of Cloudflare, in this computer.
    pub fn cloudflare() -> Trusted {
        Trusted { nets: ["127.0.0.0/8", "::1/128"].map(|n| net(n).expect("built in")).to_vec(), cloudflare: true }
    }

    fn has(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        self.nets.iter().any(|(net, bits)| match (net, ip) {
            (IpAddr::V4(n), IpAddr::V4(i)) => (n.to_bits() ^ i.to_bits()).checked_shr(32 - *bits as u32).unwrap_or(0) == 0,
            (IpAddr::V6(n), IpAddr::V6(i)) => (n.to_bits() ^ i.to_bits()).checked_shr(128 - *bits as u32).unwrap_or(0) == 0,
            _ => false,
        })
    }

    /// The caller's address: from the end of the list, the first that is not a trusted proxy.
    fn caller(&self, peer: IpAddr, headers: &HeaderMap) -> IpAddr {
        let mut who = peer;
        if self.cloudflare && self.has(peer) {
            if let Some(ip) = headers.get(CF_CALLER).and_then(|v| v.to_str().ok()?.trim().parse::<IpAddr>().ok()) {
                return ip.to_canonical();
            }
        }
        let list: Vec<&str> = headers.get_all("x-forwarded-for").iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(',')).collect();
        for a in list.iter().rev() {
            if !self.has(who) {
                break;
            }
            // Not an address: whoever wrote it, the last good one stands.
            let Ok(ip) = a.trim().parse() else { break };
            who = ip;
        }
        who.to_canonical()
    }
}

fn net(s: &str) -> Result<(IpAddr, u8)> {
    let (a, bits) = s.split_once('/').map_or((s, None), |(a, b)| (a, Some(b)));
    let ip: IpAddr = a.parse().with_context(|| format!("not an address: {s}"))?;
    let most = if ip.is_ipv4() { 32 } else { 128 };
    let bits = bits.map_or(Ok(most), str::parse).with_context(|| format!("not a range: {s}"))?;
    if bits > most {
        bail!("not a range: {s}");
    }
    Ok((ip, bits))
}

/// Put the caller's address in place of the proxy's, for the handlers' `ConnectInfo`.
pub(crate) async fn caller(State(t): State<Arc<Trusted>>, mut req: Request, next: Next) -> Response {
    if let Some(ConnectInfo(peer)) = req.extensions().get::<ConnectInfo<SocketAddr>>().copied() {
        let who = t.caller(peer.ip(), req.headers());
        req.extensions_mut().insert(ConnectInfo(SocketAddr::new(who, peer.port())));
    }
    next.run(req).await
}

/// What the limits per address count: an IPv6 customer has a whole /64 to choose from.
pub(crate) fn limit_key(ip: IpAddr) -> String {
    match ip.to_canonical() {
        IpAddr::V4(i) => i.to_string(),
        IpAddr::V6(i) => Ipv6Addr::from_bits(i.to_bits() >> 64 << 64).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who(t: &str, peer: &str, forwarded: &[&str]) -> String {
        let mut h = HeaderMap::new();
        for f in forwarded {
            h.append("x-forwarded-for", f.parse().unwrap());
        }
        let t = if t.is_empty() { Trusted::default() } else { Trusted::parse(t).unwrap() };
        t.caller(peer.parse().unwrap(), &h).to_string()
    }

    #[test]
    fn only_a_trusted_proxy_says_who_calls() {
        assert_eq!(who("", "203.0.113.9", &["198.51.100.1"]), "203.0.113.9");
        assert_eq!(who("private", "203.0.113.9", &["198.51.100.1"]), "203.0.113.9");
        assert_eq!(who("private", "172.18.0.2", &["198.51.100.1"]), "198.51.100.1");
        assert_eq!(who("private", "::ffff:172.18.0.2", &["198.51.100.1"]), "198.51.100.1");
        // What the caller wrote itself comes before what the proxy added.
        assert_eq!(who("private", "127.0.0.1", &["1.1.1.1, 198.51.100.1"]), "198.51.100.1");
        assert_eq!(who("private", "127.0.0.1", &["1.1.1.1", "198.51.100.1, 10.0.0.3"]), "198.51.100.1");
        assert_eq!(who("private", "127.0.0.1", &["nonsense"]), "127.0.0.1");
        assert_eq!(who("private", "127.0.0.1", &[]), "127.0.0.1");
        assert_eq!(who("10.0.0.2", "10.0.0.3", &["198.51.100.1"]), "10.0.0.3");
        assert_eq!(who("0.0.0.0/0", "10.0.0.3", &["198.51.100.1"]), "198.51.100.1");
        for bad in ["", "x", "10.0.0.0/33", "10.0.0.0/x", "::/129"] {
            assert!(Trusted::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_tunnel_says_who_calls_and_only_from_this_computer() {
        let who = |peer: &str, h: &[(&'static str, &str)]| {
            let h: HeaderMap = h.iter().map(|(k, v)| (axum::http::HeaderName::from_static(k), v.parse().unwrap())).collect();
            Trusted::cloudflare().caller(peer.parse().unwrap(), &h).to_string()
        };
        assert_eq!(who("127.0.0.1", &[(CF_CALLER, "198.51.100.1"), ("x-forwarded-for", "192.168.1.2, 198.51.100.1")]), "198.51.100.1");
        assert_eq!(who("127.0.0.1", &[(CF_CALLER, "2001:db8::7")]), "2001:db8::7");
        assert_eq!(who("127.0.0.1", &[]), "127.0.0.1");
        for peer in ["192.168.1.9", "172.17.0.1", "203.0.113.9"] {
            assert_eq!(who(peer, &[(CF_CALLER, "198.51.100.1"), ("x-forwarded-for", "198.51.100.2")]), peer);
        }
    }

    #[test]
    fn a_whole_64_counts_as_one() {
        let k = |s: &str| limit_key(s.parse().unwrap());
        assert_eq!(k("2001:db8:1:2:3::4"), k("2001:db8:1:2:ffff::1"));
        assert_ne!(k("2001:db8:1:2::1"), k("2001:db8:1:3::1"));
        assert_eq!(k("::ffff:10.0.0.1"), "10.0.0.1");
    }
}
