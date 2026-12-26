//! Signing in to Spotify in the browser: authorization code with PKCE (no secret), answered on `127.0.0.1`.
//! Each person has their own Spotify application: only its public Client ID is needed.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// What is written in the person's application at Spotify. Its panel asks for a port, but the one used may be another.
pub const REDIRECT: &str = "http://127.0.0.1:43110/spotify";
const PATH: &str = "/spotify";
/// Reading the library, saving to it, and the player.
pub const SCOPES: &str = "playlist-read-private user-library-read user-library-modify user-follow-read user-read-playback-state user-modify-playback-state user-read-recently-played";
/// How long the browser may take.
pub const WAIT: Duration = Duration::from_secs(10 * 60);

fn random(n: usize) -> String {
    let mut b = Zeroizing::new(vec![0u8; n]);
    getrandom::fill(b.as_mut_slice()).expect("system random numbers");
    B64.encode(b.as_slice())
}

/// 32 hexadecimal characters.
pub fn client_id(text: &str) -> Option<String> {
    let t = text.trim();
    (t.len() == 32 && t.bytes().all(|b| b.is_ascii_hexdigit())).then(|| t.to_ascii_lowercase())
}

/// One sign-in, from the browser to the code.
pub struct SignIn {
    listener: TcpListener,
    state: String,
    pub redirect: String,
    pub verifier: Zeroizing<String>,
    /// What to open in the browser.
    pub url: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stopped {
    /// The person said no there, or closed this.
    Cancelled,
    Late,
    Failed,
}

impl SignIn {
    pub fn new(client: &str) -> std::io::Result<Self> {
        let l = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
        l.set_nonblocking(true)?;
        let redirect = format!("http://127.0.0.1:{}{PATH}", l.local_addr()?.port());
        let verifier = Zeroizing::new(random(48));
        let state = random(16);
        let mut u = url::Url::parse(&format!("{}/authorize", crate::spotify::accounts())).expect("an address");
        u.query_pairs_mut().extend_pairs([
            ("client_id", client),
            ("response_type", "code"),
            ("redirect_uri", &redirect),
            ("code_challenge_method", "S256"),
            ("code_challenge", &B64.encode(Sha256::digest(verifier.as_bytes()))),
            ("state", &state),
            ("scope", SCOPES),
        ]);
        Ok(Self { listener: l, state, redirect, verifier, url: u.into() })
    }

    /// The code Spotify gives, or why there is none.
    pub fn wait(&self, stop: &AtomicBool) -> Result<Zeroizing<String>, Stopped> {
        let until = Instant::now() + WAIT;
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err(Stopped::Cancelled);
            }
            if Instant::now() > until {
                return Err(Stopped::Late);
            }
            match self.listener.accept() {
                Ok((s, _)) => {
                    if let Some(r) = self.answer(s) {
                        folio_log::info("music: back from the browser", &[("ok", r.is_ok().into())]);
                        return r;
                    }
                }
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    }

    fn answer(&self, mut s: TcpStream) -> Option<Result<Zeroizing<String>, Stopped>> {
        s.set_nonblocking(false).ok()?;
        s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
        let (mut buf, mut part) = (Vec::new(), [0u8; 2048]);
        while buf.len() < 16 * 1024 && !buf.windows(4).any(|w| w == b"\r\n\r\n") {
            match s.read(&mut part) {
                Ok(0) | Err(_) => break,
                Ok(n) => buf.extend_from_slice(&part[..n]),
            }
        }
        let head = String::from_utf8_lossy(&buf);
        let target = head.lines().next().and_then(|l| l.split(' ').nth(1)).unwrap_or("/");
        let r = read_answer(target, &self.state);
        let (status, title, text) = match &r {
            Some(Ok(_)) => ("200 OK", folio_i18n::tr!("music-web-ok"), folio_i18n::tr!("music-web-back")),
            Some(Err(_)) => ("200 OK", folio_i18n::tr!("music-web-no"), folio_i18n::tr!("music-web-back")),
            None => ("404 Not Found", "Folio".into(), String::new()),
        };
        let page = format!(
            "<!doctype html><meta charset=\"utf-8\"><title>Folio</title><style>body{{margin:0;height:100vh;display:grid;place-content:center;text-align:center;\
background:#101211;color:#a3a8a4;font:15px/1.5 system-ui,sans-serif}}h1{{font:500 22px/1.3 Georgia,serif;color:#e6e8e6;margin:0 0 8px}}p{{margin:0}}</style><h1>{title}</h1><p>{text}</p>"
        );
        let _ = write!(s, "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{page}", page.len());
        let _ = s.flush();
        r
    }
}

/// `None`: it is not the answer to this sign-in (an icon the browser asks for, an old tab).
fn read_answer(target: &str, state: &str) -> Option<Result<Zeroizing<String>, Stopped>> {
    let u = url::Url::parse("http://127.0.0.1").ok()?.join(target).ok()?;
    let get = |k: &str| u.query_pairs().find(|p| p.0 == k).map(|p| p.1.into_owned());
    if u.path() != PATH || get("state").as_deref() != Some(state) {
        return None;
    }
    match (get("code"), get("error")) {
        (_, Some(e)) if e == "access_denied" => Some(Err(Stopped::Cancelled)),
        (_, Some(_)) => Some(Err(Stopped::Failed)),
        (Some(c), None) => Some(Ok(Zeroizing::new(c))),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_answer_to_this_sign_in_counts() {
        assert_eq!(read_answer("/spotify?code=a%2Bb&state=s", "s").unwrap().unwrap().as_str(), "a+b");
        assert_eq!(read_answer("/spotify?error=access_denied&state=s", "s"), Some(Err(Stopped::Cancelled)));
        for other in ["/favicon.ico", "/spotify?code=x&state=t", "/spotify?code=x", "/other?code=x&state=s"] {
            assert!(read_answer(other, "s").is_none(), "{other}");
        }
    }

    #[test]
    fn the_browser_is_sent_and_comes_back() {
        let s = SignIn::new("c").unwrap();
        let u = url::Url::parse(&s.url).unwrap();
        let get = |k: &str| u.query_pairs().find(|p| p.0 == k).unwrap().1.into_owned();
        assert_eq!((get("client_id").as_str(), get("code_challenge_method").as_str(), get("redirect_uri")), ("c", "S256", s.redirect.clone()));
        assert!((43..=128).contains(&s.verifier.len()));
        let (to, state) = (s.redirect.clone(), get("state"));
        let t = std::thread::spawn(move || {
            let mut c = TcpStream::connect(to.trim_start_matches("http://").trim_end_matches(PATH)).unwrap();
            write!(c, "GET /spotify?code=xyz&state={state} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
            let mut r = String::new();
            c.read_to_string(&mut r).unwrap();
            r
        });
        assert_eq!(s.wait(&AtomicBool::new(false)).unwrap().as_str(), "xyz");
        assert!(t.join().unwrap().starts_with("HTTP/1.1 200"));
        assert_eq!(s.wait(&AtomicBool::new(true)), Err(Stopped::Cancelled));
    }

    #[test]
    fn a_client_id_is_recognised() {
        assert!(client_id(&format!(" {} ", "aB3".repeat(10) + "ff")).is_some());
        assert!(client_id("short").is_none() && client_id(&"z".repeat(32)).is_none());
    }
}
