//! Finding a server of one's own (Ajustes › Folio Cloud › Servidor › «Propio»): in the network of the house, or at
//! what somebody typed, which may be just `192.168.1.2`. The first time, nobody vouches for a server at home: it is
//! asked who it is with nothing of ours in the request, and its fingerprint is shown for the person to compare with
//! the one in its panel. From then on it is that fingerprint or nothing (`pinned.rs`).

use std::net::IpAddr;
#[cfg(not(target_arch = "wasm32"))]
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use anyhow::{Result, bail};
use folio_cloud_proto::pin::parse_fingerprint;
#[cfg(not(target_arch = "wasm32"))]
use folio_cloud_proto::wire::{self, Status};

use crate::account::AccountError;
use crate::manage::{ServerInfo, probe_server};

/// Where Folio answers, and where its panel is: whoever copies the panel's address from the browser means the first.
const PORT: u16 = 23650;
const PANEL: u16 = 23651;
#[cfg(not(target_arch = "wasm32"))]
/// A machine of the same house answers in much less, also over Wi-Fi.
const KNOCK: Duration = Duration::from_millis(700);
#[cfg(not(target_arch = "wasm32"))]
const AT_ONCE: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// As a person writes it: `192.168.1.2`.
    pub address: String,
    /// What Folio keeps, with the fingerprint if it is known by it.
    pub base: String,
    /// To be compared with the panel's. `None`: somebody else vouches for the server, or the address already said it.
    pub confirm: Option<String>,
    pub name: Option<String>,
    pub info: ServerInfo,
}

/// Why there is nothing to connect to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindError {
    /// It is not an address.
    Address,
    /// Nobody answers there.
    Nobody,
    /// Something answers, and it is not Folio.
    Other,
    /// Folio, but it has no HTTPS of its own: an old one, or one made to be behind a proxy.
    Bare,
}

impl std::fmt::Display for FindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            FindError::Address => "not an address",
            FindError::Nobody => "nobody answers there",
            FindError::Other => "that is not Folio Cloud",
            FindError::Bare => "that server has no HTTPS of its own",
        })
    }
}

impl std::error::Error for FindError {}

/// The address of a server as it is shown: without what is always the same.
pub fn shown(base: &str) -> &str {
    let b = base.split_once('#').map_or(base, |(b, _)| b).trim_end_matches('/');
    let b = b.strip_prefix("https://").unwrap_or(b);
    b.strip_suffix(":23650").unwrap_or(b)
}

struct Typed {
    host: String,
    port: Option<u16>,
    print: Option<String>,
}

fn typed(text: &str) -> Option<Typed> {
    let t = text.trim();
    let (t, print) = match t.split_once('#') {
        // The panel's own address is `http://…:23651/#/home`.
        Some((a, f)) if f.starts_with('/') || f.is_empty() => (a, None),
        Some((a, f)) => (a, Some(parse_fingerprint(f)?)),
        None => (t, None),
    };
    let t = t.trim();
    let t = t.strip_prefix("https://").or_else(|| t.strip_prefix("http://")).unwrap_or(t).trim_end_matches('/');
    let (host, port) = match t.rsplit_once(':') {
        Some((h, p)) if !p.contains(']') && (!h.contains(':') || h.ends_with(']')) => (h, Some(p.parse().ok()?)),
        _ => (t, None),
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let good = |c: char| c.is_alphanumeric() || matches!(c, '-' | '.' | '_' | ':' | '[' | ']');
    // An IPv6 address goes in brackets, or its last part would be a port.
    (!host.is_empty() && host.chars().all(good) && (!host.contains(':') || host.starts_with('['))).then_some(Typed { host, port, print })
}

/// `https://` and the name in what somebody typed: enough to know whose it is without asking. `None`: not an address.
pub fn base_of(text: &str) -> Option<String> {
    typed(text).map(|t| format!("https://{}", t.host))
}

/// A machine of the house, for which no authority gives certificates.
fn at_home(host: &str) -> bool {
    match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(_) => true,
        Err(_) => !host.contains('.') || [".local", ".lan", ".internal", ".home.arpa"].iter().any(|e| host.ends_with(e)),
    }
}

/// Who is at what somebody typed.
pub async fn look(text: &str) -> Result<Found> {
    let Some(t) = typed(text) else { bail!(FindError::Address) };
    if !at_home(&t.host) && t.print.is_none() {
        let address = t.port.filter(|p| *p != 443).map_or_else(|| t.host.clone(), |p| format!("{}:{p}", t.host));
        let base = format!("https://{address}");
        let info = probe_server(&base).await?;
        return Ok(Found { address, base, confirm: None, name: None, info });
    }
    let port = t.port.filter(|p| *p != PANEL).unwrap_or(PORT);
    let plain = format!("{}:{port}", t.host);
    let mut f = peek(&plain).await?;
    if let Some(p) = t.print {
        if f.confirm.as_deref() != Some(&p) {
            bail!(AccountError::Unproven);
        }
        f.confirm = None;
    }
    Ok(f)
}

/// The browser is the one that vouches here: with a certificate it does not know it says nothing, neither to us.
#[cfg(target_arch = "wasm32")]
async fn peek(at: &str) -> Result<Found> {
    let base = if ["localhost:", "127.0.0.1:"].iter().any(|h| at.starts_with(h)) { format!("http://{at}") } else { format!("https://{at}") };
    let info = probe_server(&base).await?;
    Ok(Found { address: shown(&base).to_string(), base, confirm: None, name: None, info })
}

/// A page cannot look around in the network.
#[cfg(target_arch = "wasm32")]
pub async fn search() -> Vec<Found> {
    Vec::new()
}

#[cfg(not(target_arch = "wasm32"))]
/// Ask `host:port` who it is, whoever it is.
async fn peek(at: &str) -> Result<Found> {
    let (at2, got) = (at.to_string(), crate::transport::peek(at).await?);
    let (print, status, body) = match got {
        Some(v) => v,
        None => {
            // Something is there without TLS: is it Folio?
            let base = format!("http://{at2}");
            let Ok(info) = probe_server(&base).await else { bail!(FindError::Other) };
            // Without TLS it could be anyone: only on this computer (development).
            if !["localhost:", "127.0.0.1:", "[::1]:"].iter().any(|h| at2.starts_with(h)) {
                bail!(FindError::Bare);
            }
            return Ok(Found { address: at2, base, confirm: None, name: None, info });
        }
    };
    let s = match serde_json::from_slice::<Status>(&body) {
        Ok(s) if status == 200 && s.service == "folio-cloud" => s,
        _ => bail!(FindError::Other),
    };
    if s.proto_major != wire::PROTO_MAJOR {
        bail!(AccountError::version(s.proto_major));
    }
    let base = format!("https://{at2}#{print}");
    Ok(Found { address: shown(&base).to_string(), base, confirm: Some(print), name: s.name, info: ServerInfo { version: s.version, passkeys: s.passkeys, android: s.android, passkeys_at: s.passkeys_at } })
}

#[cfg(not(target_arch = "wasm32"))]
/// The addresses this computer has in networks of a house. Nothing is sent: it is only asked which way a packet
/// would leave.
fn ours() -> Vec<Ipv4Addr> {
    let mut v: Vec<Ipv4Addr> = Vec::new();
    for to in ["192.168.1.1:9", "192.168.0.1:9", "10.0.0.1:9", "172.16.0.1:9", "192.0.2.1:9"] {
        let me = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect(to).and_then(|()| s.local_addr()));
        if let Ok(SocketAddr::V4(a)) = me {
            if a.ip().is_private() && !v.contains(a.ip()) {
                v.push(*a.ip());
            }
        }
    }
    v
}

#[cfg(not(target_arch = "wasm32"))]
/// The servers of the house: whoever answers as Folio in its port, among the 254 neighbours of this computer.
pub async fn search() -> Vec<Found> {
    let all = ours().into_iter().flat_map(|me| {
        let [a, b, c, _] = me.octets();
        (1..=254).map(move |d| Ipv4Addr::new(a, b, c, d))
    });
    search_in(all.collect(), PORT).await
}

#[cfg(not(target_arch = "wasm32"))]
async fn search_in(mut all: Vec<Ipv4Addr>, port: u16) -> Vec<Found> {
    all.sort();
    all.dedup();
    let (turn, mut set) = (std::sync::Arc::new(tokio::sync::Semaphore::new(AT_ONCE)), tokio::task::JoinSet::new());
    for ip in all {
        let turn = turn.clone();
        set.spawn(async move {
            let _t = turn.acquire_owned().await.ok()?;
            tokio::time::timeout(KNOCK, tokio::net::TcpStream::connect((ip, port))).await.ok()?.ok()?;
            peek(&format!("{ip}:{port}")).await.ok().map(|f| (ip, f))
        });
    }
    let mut found: Vec<(Ipv4Addr, Found)> = Vec::new();
    while let Some(r) = set.join_next().await {
        found.extend(r.ok().flatten());
    }
    found.sort_by_key(|(ip, _)| *ip);
    // One machine may have two addresses.
    let mut seen = std::collections::HashSet::new();
    found.into_iter().map(|(_, f)| f).filter(|f| seen.insert(f.confirm.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_people_type() {
        let t = |s: &str| typed(s).map(|t| (t.host, t.port, t.print.is_some()));
        let ip = || "192.168.1.2".to_string();
        assert_eq!(t(" 192.168.1.2 "), Some((ip(), None, false)));
        assert_eq!(t("http://192.168.1.2:23651/#/home"), Some((ip(), Some(23651), false)));
        assert_eq!(t("https://192.168.1.2:23650#abcd-efgh-jklm-npqr"), Some((ip(), Some(23650), true)));
        assert_eq!(t("NAS.local"), Some(("nas.local".into(), None, false)));
        assert_eq!(t("[fd00::1]:9"), Some(("[fd00::1]".into(), Some(9), false)));
        assert_eq!(t("[fd00::1]"), Some(("[fd00::1]".into(), None, false)));
        for bad in ["", "a b", "u@h", "h/path", "h:99999", "192.168.1.2#x", "fd00::1", "ftp://x"] {
            assert_eq!(t(bad), None, "{bad}");
        }
        assert!(["10.0.0.1", "nas", "nas.lan", "[fd00::1]", "203.0.113.9"].iter().all(|h| at_home(h)));
        assert!(!at_home("folio.example.org"));
        assert_eq!(base_of("Folio.example.org.:443").as_deref(), Some("https://folio.example.org"));
        assert_eq!(shown("https://192.168.1.2:23650#ABCD"), "192.168.1.2");
        assert_eq!(shown("https://folio.example.org"), "folio.example.org");
        assert_eq!(shown("https://192.168.1.2:9#ABCD"), "192.168.1.2:9");
    }

    #[tokio::test]
    async fn nobody_there_is_said() {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let e = look(&format!("127.0.0.1:{free}")).await.unwrap_err();
        assert_eq!(e.downcast_ref(), Some(&FindError::Nobody));
        assert_eq!(look("a b").await.unwrap_err().downcast_ref(), Some(&FindError::Address));
        assert!(search_in(vec![Ipv4Addr::LOCALHOST], free).await.is_empty());
    }
}
