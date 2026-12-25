//! The HTTPS of a server of one's own, with nothing in front: a certificate of its own that Folio knows by its
//! fingerprint, and the one of Let's Encrypt when the server has a name. The key of the first comes from the
//! server's key file, so a server restored with it is still the same one for everybody's Folio.

use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, RwLock};
use std::task::{Context as Cx, Poll};
use std::time::Duration;

use anyhow::{Context, Result};
use axum::extract::connect_info::Connected;
use axum::serve::{IncomingStream, Listener};
use rcgen::{CertificateParams, CustomExtension, DnType, KeyPair, PublicKeyData as _};
use tokio::io::{AsyncRead, AsyncWrite, AsyncReadExt as _, AsyncWriteExt as _, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::crypto::ring;
use tokio_rustls::rustls::pki_types::pem::PemObject as _;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio_rustls::rustls::server::{ClientHello, ResolvesServerCert};
use tokio_rustls::rustls::sign::CertifiedKey;
use tokio_rustls::server::TlsStream;

use crate::setup_key::SetupKey;

/// The protocol of the connections Let's Encrypt makes to see that the name is ours (RFC 8737).
const ACME: &[u8] = b"acme-tls/1";
/// To say hello, and for the handshake.
const PATIENCE: Duration = Duration::from_secs(10);
const WAITING: usize = 256;

/// A certificate of Let's Encrypt.
struct Named {
    domain: String,
    key: Arc<CertifiedKey>,
    until_ms: i64,
}

/// The certificates of the server, which change while it runs.
pub struct Certs {
    own: Arc<CertifiedKey>,
    fingerprint: String,
    /// Of the server's name and of the pages'.
    named: RwLock<Vec<Named>>,
    challenges: RwLock<HashMap<String, Arc<CertifiedKey>>>,
    dir: PathBuf,
}

impl std::fmt::Debug for Certs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Certs")
    }
}

fn certified(chain: Vec<CertificateDer<'static>>, key: PrivateKeyDer<'static>) -> Result<Arc<CertifiedKey>> {
    Ok(Arc::new(CertifiedKey::new(chain, ring::sign::any_supported_type(&key).context("the certificate's key")?)))
}

fn self_signed(name: &str, key: &KeyPair, ext: Option<CustomExtension>) -> Result<Arc<CertifiedKey>> {
    let mut p = CertificateParams::new(vec![name.to_string()])?;
    p.distinguished_name.push(DnType::CommonName, name);
    p.not_before = rcgen::date_time_ymd(2026, 1, 1);
    p.not_after = rcgen::date_time_ymd(4096, 1, 1);
    p.custom_extensions.extend(ext);
    let cert = p.self_signed(key)?;
    certified(vec![cert.der().clone()], PrivatePkcs8KeyDer::from(key.serialize_der()).into())
}

/// The server's own TLS key: always the same from the same key file.
fn own_key(setup: &SetupKey) -> Result<KeyPair> {
    use p256::pkcs8::EncodePrivateKey as _;
    for n in 0u8..=255 {
        let secret = folio_cloud_proto::crypto::hkdf32(&setup.code_key[..], b"folio-cloud home", &[b"tls key", &[n]]);
        // One in 2^32 is not a key.
        if let Ok(k) = p256::SecretKey::from_slice(&secret[..]) {
            let der = k.to_pkcs8_der().map_err(|e| anyhow::anyhow!("{e}"))?;
            return Ok(KeyPair::try_from(der.as_bytes())?);
        }
    }
    anyhow::bail!("no key")
}

impl Certs {
    /// `dir`: where the certificate of the name is kept.
    pub fn new(setup: &SetupKey, dir: PathBuf) -> Result<Arc<Certs>> {
        let key = own_key(setup)?;
        let c = Certs {
            own: self_signed("folio.local", &key, None)?,
            fingerprint: folio_cloud_proto::pin::fingerprint(&key.subject_public_key_info()),
            named: RwLock::new(Vec::new()),
            challenges: RwLock::new(HashMap::new()),
            dir,
        };
        Ok(Arc::new(c))
    }

    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    fn files(&self, domain: &str) -> (PathBuf, PathBuf) {
        (self.dir.join(format!("{domain}.crt")), self.dir.join(format!("{domain}.key")))
    }

    /// Use the certificate kept for `domain`, if there is one.
    pub fn load(&self, domain: &str) -> Result<()> {
        let (crt, key) = self.files(domain);
        if crt.exists() && key.exists() {
            self.use_named(domain, &std::fs::read_to_string(crt)?, &std::fs::read_to_string(key)?)?;
        }
        Ok(())
    }

    fn use_named(&self, domain: &str, chain: &str, key: &str) -> Result<()> {
        let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(chain.as_bytes()).collect::<Result<_, _>>().map_err(|e| anyhow::anyhow!("the certificate: {e}"))?;
        let until_ms = not_after_ms(chain.first().context("an empty certificate")?).context("the certificate has no end")?;
        let key = PrivateKeyDer::from_pem_slice(key.as_bytes()).map_err(|e| anyhow::anyhow!("the certificate's key: {e}"))?;
        let new = Named { domain: domain.into(), key: certified(chain, key)?, until_ms };
        let mut named = self.named.write().unwrap_or_else(|e| e.into_inner());
        named.retain(|n| n.domain != domain);
        named.push(new);
        Ok(())
    }

    /// Keep and use a certificate just given.
    pub fn keep(&self, domain: &str, chain: &str, key: &str) -> Result<()> {
        self.use_named(domain, chain, key)?;
        let (crt, k) = self.files(domain);
        write_private(&k, key.as_bytes())?;
        write_private(&crt, chain.as_bytes())
    }

    /// Until when the certificate of `domain` is good.
    pub fn until(&self, domain: &str) -> Option<i64> {
        self.named.read().unwrap_or_else(|e| e.into_inner()).iter().find(|n| n.domain == domain).map(|n| n.until_ms)
    }

    /// Answer Let's Encrypt for `domain` until [`Certs::unprove`].
    pub fn prove(&self, domain: &str, digest: &[u8]) -> Result<()> {
        let c = self_signed(domain, &KeyPair::generate()?, Some(CustomExtension::new_acme_identifier(digest)))?;
        self.challenges.write().unwrap_or_else(|e| e.into_inner()).insert(domain.into(), c);
        Ok(())
    }

    pub fn unprove(&self, domain: &str) {
        self.challenges.write().unwrap_or_else(|e| e.into_inner()).remove(domain);
    }
}

impl ResolvesServerCert for Certs {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let name = hello.server_name().map(str::to_ascii_lowercase);
        if hello.alpn().is_some_and(|mut a| a.any(|p| p == ACME)) {
            return self.challenges.read().unwrap_or_else(|e| e.into_inner()).get(&name?).cloned();
        }
        let named = self.named.read().unwrap_or_else(|e| e.into_inner());
        Some(named.iter().find(|n| Some(&n.domain) == name.as_ref()).map_or_else(|| self.own.clone(), |n| n.key.clone()))
    }
}

/// A file only the server reads, whole or not at all.
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write as _;
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        o.mode(0o600);
    }
    let mut f = o.open(&tmp).with_context(|| format!("writing {}", path.display()))?;
    f.write_all(bytes)?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// The end of a certificate's validity. Read by hand: it is the only thing wanted of it.
fn not_after_ms(der: &[u8]) -> Option<i64> {
    /// (tag, what is in it, what follows).
    fn tlv(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
        let (&tag, b) = b.split_first()?;
        let (&n, mut b) = b.split_first()?;
        let mut len = n as usize;
        if n & 0x80 != 0 {
            let (size, rest) = b.split_at_checked((n & 0x7f) as usize)?;
            if size.is_empty() || size.len() > 3 {
                return None;
            }
            len = size.iter().fold(0, |l, x| l << 8 | *x as usize);
            b = rest;
        }
        let (v, rest) = b.split_at_checked(len)?;
        Some((tag, v, rest))
    }
    let cert = tlv(der)?.1;
    let mut b = tlv(cert)?.1;
    if b.first() == Some(&0xa0) {
        b = tlv(b)?.2; // version
    }
    for _ in 0..3 {
        b = tlv(b)?.2; // serial, signature, issuer
    }
    let validity = tlv(b)?.1;
    let (tag, t, _) = tlv(tlv(validity)?.2)?;
    let t = std::str::from_utf8(t).ok()?;
    // UTCTime `YYMMDDhhmmssZ`, GeneralizedTime `YYYYMMDDhhmmssZ`.
    let (year, t) = if tag == 0x17 { (2000 + t.get(..2)?.parse::<i64>().ok()?, t.get(2..)?) } else { (t.get(..4)?.parse().ok()?, t.get(4..)?) };
    let n = |i: usize| t.get(i..i + 2)?.parse::<i64>().ok();
    let (m, d, h, min, s) = (n(0)?, n(2)?, n(4)?, n(6)?, n(8)?);
    // Days from 1970, counting the years from March.
    let (y, mp) = if m > 2 { (year, m - 3) } else { (year - 1, m + 9) };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (153 * mp + 2) / 5 + d - 1 - 719_468;
    Some((((days * 24 + h) * 60 + min) * 60 + s) * 1000)
}

// ------------------------------------------------------------------ listening

/// A connection, with TLS or without.
pub enum Io {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

macro_rules! each {
    ($self:ident, $s:ident => $e:expr) => {
        match $self.get_mut() {
            Io::Plain($s) => $e,
            Io::Tls($s) => $e,
        }
    };
}

impl AsyncRead for Io {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Cx<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        each!(self, s => Pin::new(s).poll_read(cx, buf))
    }
}

impl AsyncWrite for Io {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Cx<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        each!(self, s => Pin::new(s).poll_write(cx, buf))
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Cx<'_>) -> Poll<io::Result<()>> {
        each!(self, s => Pin::new(s).poll_flush(cx))
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Cx<'_>) -> Poll<io::Result<()>> {
        each!(self, s => Pin::new(s).poll_shutdown(cx))
    }
}

/// Connections that are ready to speak HTTP: a slow handshake holds nobody else.
pub struct Ready {
    rx: mpsc::Receiver<(Io, SocketAddr)>,
    at: SocketAddr,
}

impl Ready {
    /// `certs`: `None`, plain HTTP (a proxy in front has the certificate). `panel`: its port, for the browsers that
    /// come to this one.
    pub fn new(l: TcpListener, certs: Option<Arc<Certs>>, panel: Option<u16>) -> Result<Ready> {
        let at = l.local_addr()?;
        // Ring, and not aws-lc: it builds for the image (musl, x86-64 and ARM) without more tools.
        #[allow(deprecated)]
        let provider = Arc::new(ring::default_provider());
        let tls = certs
            .map(|c| -> Result<TlsAcceptor> {
                let mut s = ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions()?.with_no_client_auth().with_cert_resolver(c);
                s.alpn_protocols = vec![b"http/1.1".to_vec(), ACME.to_vec()];
                Ok(TlsAcceptor::from(Arc::new(s)))
            })
            .transpose()?;
        let (tx, rx) = mpsc::channel(WAITING);
        tokio::spawn(async move {
            let mut l = l;
            loop {
                let (s, peer) = tokio::select! {
                    c = Listener::accept(&mut l) => c,
                    () = tx.closed() => return,
                };
                let (tx, tls) = (tx.clone(), tls.clone());
                tokio::spawn(async move {
                    if let Ok(Some(io)) = tokio::time::timeout(PATIENCE, greet(s, peer, tls, panel)).await {
                        let _ = tx.send((io, peer)).await;
                    }
                });
            }
        });
        Ok(Ready { rx, at })
    }
}

/// The handshake, or `None` if there is nothing to serve.
async fn greet(mut s: TcpStream, peer: SocketAddr, tls: Option<TlsAcceptor>, panel: Option<u16>) -> Option<Io> {
    let _ = s.set_nodelay(true);
    let Some(tls) = tls else { return Some(Io::Plain(s)) };
    let mut first = [0u8; 1];
    if s.peek(&mut first).await.ok()? == 0 {
        return None;
    }
    // A TLS handshake begins with 22. Without TLS, only this computer: the container's health check.
    if first[0] != 22 {
        if peer.ip().to_canonical().is_loopback() {
            return Some(Io::Plain(s));
        }
        let mut head = [0u8; 1024];
        let n = s.read(&mut head).await.ok()?;
        if let Some(to) = panel.filter(|_| super::routes::from_home(peer.ip())).and_then(|p| to_panel(&head[..n], p)) {
            let _ = s.write_all(format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await;
            let _ = s.shutdown().await;
            return None;
        }
        let _ = s.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: 39\r\nConnection: close\r\n\r\nFolio Cloud: this address needs https.\n").await;
        let _ = s.shutdown().await;
        return None;
    }
    let s = tls.accept(s).await.ok()?;
    if s.get_ref().1.alpn_protocol() == Some(ACME) {
        return None; // Seeing the certificate was all.
    }
    Some(Io::Tls(Box::new(s)))
}

/// Somebody wrote Folio's port in a browser and meant the panel: where it is, if this is the front page.
fn to_panel(head: &[u8], port: u16) -> Option<String> {
    let mut lines = std::str::from_utf8(head).ok()?.split("\r\n");
    if !lines.next()?.starts_with("GET / ") {
        return None;
    }
    let host = lines.find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("host")))?.1.trim();
    let name = if host.starts_with('[') { &host[..=host.find(']')?] } else { host.split(':').next()? };
    (super::routes::may_open(host, "") && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.:[]".contains(&b))).then(|| format!("http://{name}:{port}/"))
}

impl Listener for Ready {
    type Io = Io;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Io, SocketAddr) {
        match self.rx.recv().await {
            Some(c) => c,
            // The task that accepts never ends before this.
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok(self.at)
    }
}

/// Who is at the other end.
#[derive(Clone, Copy, Debug)]
pub struct Peer(pub SocketAddr);

impl Connected<IncomingStream<'_, Ready>> for Peer {
    fn connect_info(s: IncomingStream<'_, Ready>) -> Peer {
        Peer(*s.remote_addr())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_key_file_gives_the_same_fingerprint() {
        let dir = tempfile::tempdir().unwrap();
        let k = |f: &str| SetupKey::load_or_create(&dir.path().join(f)).unwrap();
        let c = |k: &SetupKey| Certs::new(k, dir.path().into()).unwrap().fingerprint().to_string();
        assert_eq!(c(&k("a")), c(&k("a")));
        assert_ne!(c(&k("a")), c(&k("b")));
    }

    #[test]
    fn a_browser_at_folios_port_goes_to_the_panel() {
        let ask = |path: &str, host: &str| to_panel(format!("GET {path} HTTP/1.1\r\nAccept: */*\r\nHost: {host}\r\n\r\n").as_bytes(), 23651);
        assert_eq!(ask("/", "192.168.1.20:23650").as_deref(), Some("http://192.168.1.20:23651/"));
        assert_eq!(ask("/", "[fd00::1]:23650").as_deref(), Some("http://[fd00::1]:23651/"));
        for (p, h) in [("/status", "192.168.1.20"), ("/", "evil.example.com"), ("/", "a\"b"), ("/", "")] {
            assert_eq!(ask(p, h), None, "{p} {h}");
        }
    }

    #[test]
    fn a_kept_certificate_is_used_and_its_end_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let setup = SetupKey::load_or_create(&dir.path().join("k")).unwrap();
        let c = Certs::new(&setup, dir.path().join("tls")).unwrap();
        for (year, ms) in [(2027, 1_803_859_200_000i64), (2051, 2_561_241_600_000)] {
            let key = KeyPair::generate().unwrap();
            let mut p = CertificateParams::new(vec!["folio.example.org".to_string()]).unwrap();
            p.not_after = rcgen::date_time_ymd(year, 3, 1);
            let pem = p.self_signed(&key).unwrap().pem();
            c.keep("folio.example.org", &pem, &key.serialize_pem()).unwrap();
            assert_eq!(c.until("folio.example.org"), Some(ms));
        }
        assert_eq!(c.until("other.example.org"), None);
        let again = Certs::new(&setup, dir.path().join("tls")).unwrap();
        again.load("folio.example.org").unwrap();
        again.load("other.example.org").unwrap();
        assert_eq!(again.until("folio.example.org"), Some(2_561_241_600_000));
        assert_eq!(not_after_ms(b"\x30\x80"), None);
    }
}
