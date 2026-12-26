//! Signing in to Microsoft (Outlook.com, Microsoft 365) and to Google in the system browser: OAuth 2.0
//! authorization code with PKCE for a public client, answered on a loopback address.
//!
//! - Flow and parameters: https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow
//!   (read 2026-12-12). `response_mode=query`; the code lasts about a minute; the refresh token comes
//!   only with `offline_access` and is replaced by a new one at every refresh («Replace the old refresh
//!   token with this newly acquired refresh token»).
//! - Loopback (RFC 8252 §7.3): the registration has `http://localhost` and Microsoft ignores the port
//!   of `localhost` addresses (https://learn.microsoft.com/en-us/entra/identity-platform/reply-url), so
//!   Folio listens on a free port of `127.0.0.1` (and of `::1` when it can, because a browser may
//!   resolve `localhost` to either) and sends `http://localhost:<port>`.
//! - PKCE (RFC 7636): 32 random bytes as the verifier (43 base64url characters), `S256` challenge.
//!   `state`: 16 random bytes, checked on the answer.
//! - Public client: no client secret exists or is sent. The client id is public
//!   (`docs/REGISTRO_MICROSOFT.md`).
//! - Google (https://developers.google.com/identity/protocols/oauth2/native-app, read 2026-12-26): the same flow, with
//!   `http://127.0.0.1:<port>`. A «Desktop app» client gets a `client_secret` that is not one («installed apps … cannot
//!   keep secrets»); it is sent when the build has it. The refresh token stays the same. The person may leave out a
//!   permission, so the `scope` of the answer is looked at. Registration: `docs/REGISTRO_GOOGLE.md`.
//!
//! Nothing here logs a code or a token. The tokens live in zeroizing buffers; the refresh token goes
//! to the account's secret store (`cal_accounts`), the access token only to an in-memory cache.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use web_time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use folio_core::calendar::{FetchError, FetchErrorKind, HttpClient, HttpRequest};
use serde_json::Value;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// Who signs the person in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Microsoft,
    Google,
}

/// Folio's registration in Google Cloud, given when it is built (`docs/REGISTRO_GOOGLE.md`). Without it Google is not offered.
const GOOGLE_ID: Option<&str> = option_env!("FOLIO_GOOGLE_CLIENT_ID");
const GOOGLE_SECRET: Option<&str> = option_env!("FOLIO_GOOGLE_CLIENT_SECRET");
const GOOGLE_EVENTS: &str = "https://www.googleapis.com/auth/calendar.events";
const GOOGLE_LIST: &str = "https://www.googleapis.com/auth/calendar.calendarlist.readonly";

/// Google's sign-in and token addresses; debug builds may use a local fake (`FOLIO_GOOGLE_TEST_AUTHORITY`).
#[cfg(debug_assertions)]
fn google_fake() -> Option<String> {
    std::env::var("FOLIO_GOOGLE_TEST_AUTHORITY").ok().filter(|v| !v.is_empty()).map(|v| v.trim_end_matches('/').to_string())
}
#[cfg(not(debug_assertions))]
fn google_fake() -> Option<String> {
    None
}

impl Service {
    pub fn of(provider: &str) -> Option<Service> {
        match provider {
            "microsoft" => Some(Service::Microsoft),
            "google" => Some(Service::Google),
            _ => None,
        }
    }

    /// Whether this build can sign in to it.
    pub fn ready(self) -> bool {
        self == Service::Microsoft || google_fake().is_some() || !self.client().is_empty()
    }

    fn client(self) -> &'static str {
        match self {
            Service::Microsoft => CLIENT_ID,
            Service::Google => GOOGLE_ID.unwrap_or(""),
        }
    }

    fn scopes(self) -> String {
        match self {
            Service::Microsoft => SCOPES.into(),
            Service::Google => format!("{GOOGLE_EVENTS} {GOOGLE_LIST}"),
        }
    }

    fn sign_in_url(self) -> String {
        match (self, google_fake()) {
            (Service::Microsoft, _) => format!("{}/authorize", authority()),
            (_, Some(f)) => format!("{f}/auth"),
            _ => "https://accounts.google.com/o/oauth2/v2/auth".into(),
        }
    }

    fn token_url(self) -> String {
        match (self, google_fake()) {
            (Service::Microsoft, _) => format!("{}/token", authority()),
            (_, Some(f)) => format!("{f}/token"),
            _ => "https://oauth2.googleapis.com/token".into(),
        }
    }

    /// For the log.
    pub fn word(self) -> &'static str {
        match self {
            Service::Microsoft => "microsoft",
            Service::Google => "google",
        }
    }
}

/// Folio's registration (Entra ID, «Any Entra ID Tenant + Personal Microsoft accounts»). Public.
pub const CLIENT_ID: &str = "cbe7786e-52fb-4087-9c46-01c83e3008ca";
const AUTHORITY: &str = "https://login.microsoftonline.com/common/oauth2/v2.0";

/// Microsoft's sign-in address; debug builds may point it at a local fake with
/// `FOLIO_MS_TEST_AUTHORITY=http://127.0.0.1:<port>` (tests of the whole flow in the app).
fn authority() -> String {
    #[cfg(debug_assertions)]
    if let Some(a) = std::env::var("FOLIO_MS_TEST_AUTHORITY").ok().filter(|v| !v.is_empty()) {
        return a.trim_end_matches('/').to_string();
    }
    AUTHORITY.to_string()
}
/// What Folio asks for: keep the session, who the user is, read and write calendars.
pub const SCOPES: &str = "offline_access User.Read Calendars.ReadWrite";
/// How long the browser part may take before Folio stops waiting.
pub const WAIT: Duration = Duration::from_secs(10 * 60);
/// An access token is renewed this long before it expires.
const MARGIN_MS: i64 = 5 * 60 * 1000;

// ------------------------------------------------------------------ pieces

fn random_b64(n: usize) -> String {
    let mut b = Zeroizing::new(vec![0u8; n]);
    getrandom::fill(b.as_mut_slice()).expect("system random numbers");
    B64URL.encode(b.as_slice())
}

/// A fresh `state` for one sign-in.
pub fn random_state() -> String {
    random_b64(16)
}

/// A PKCE pair.
pub struct Pkce {
    pub verifier: Zeroizing<String>,
    pub challenge: String,
}

impl Pkce {
    pub fn new() -> Self {
        Self::from_verifier(random_b64(32))
    }
    fn from_verifier(v: String) -> Self {
        let challenge = B64URL.encode(Sha256::digest(v.as_bytes()));
        Self { verifier: Zeroizing::new(v), challenge }
    }
}

fn enc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn dec(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `a=b&c=d` (form or query) into pairs, decoded.
pub fn parse_pairs(s: &str) -> HashMap<String, String> {
    s.split('&').filter(|p| !p.is_empty()).map(|p| p.split_once('=').unwrap_or((p, ""))).map(|(k, v)| (dec(k), dec(v))).collect()
}

fn form(pairs: &[(&str, &str)]) -> String {
    pairs.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect::<Vec<_>>().join("&")
}

/// The address of the service's sign-in page.
pub fn authorize_url(service: Service, redirect: &str, state: &str, challenge: &str, login_hint: Option<&str>) -> String {
    let scopes = service.scopes();
    let mut p = vec![
        ("client_id", service.client()),
        ("response_type", "code"),
        ("redirect_uri", redirect),
        ("scope", &scopes),
        ("state", state),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
    ];
    if service == Service::Microsoft {
        p.push(("response_mode", "query"));
    }
    match login_hint {
        Some(h) if !h.trim().is_empty() => p.push(("login_hint", h.trim())),
        _ => p.push(("prompt", "select_account")),
    }
    format!("{}?{}", service.sign_in_url(), form(&p))
}

/// The link an administrator opens to approve Folio for a whole organisation
/// (https://learn.microsoft.com/en-us/entra/identity-platform/v2-admin-consent: `organizations` when
/// the tenant is not known). It carries no data of the user.
pub fn admin_consent_url() -> String {
    let scope = "https://graph.microsoft.com/User.Read https://graph.microsoft.com/Calendars.ReadWrite";
    format!(
        "https://login.microsoftonline.com/organizations/v2.0/adminconsent?{}",
        form(&[("client_id", CLIENT_ID), ("scope", scope), ("redirect_uri", "http://localhost")])
    )
}

/// What a sign-in gave.
pub struct Tokens {
    pub access: Zeroizing<String>,
    /// A new refresh token (Microsoft rotates them); `None` if the answer had none.
    pub refresh: Option<Zeroizing<String>>,
    /// Unix ms when the access token stops working.
    pub expires_ms: i64,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tokens").field("expires_ms", &self.expires_ms).finish_non_exhaustive()
    }
}

/// How a browser sign-in ended without a code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignInError {
    /// The user closed or refused it.
    Cancelled,
    /// The user's organisation asks an administrator to approve Folio first.
    AdminApproval,
    /// Folio stopped waiting ([`WAIT`]) or the user pressed «Cancelar».
    Stopped,
    /// Anything else, worded for the dialog.
    Failed(String),
}

impl SignInError {
    pub fn message(&self, service: Service) -> String {
        match self {
            SignInError::Cancelled if service == Service::Google => folio_i18n::tr!("cal-msoauth-google-cancelled"),
            SignInError::Cancelled => folio_i18n::tr!("cal-msoauth-cancelled"),
            SignInError::AdminApproval => folio_i18n::tr!("cal-msoauth-admin"),
            SignInError::Stopped => folio_i18n::tr!("cal-msoauth-stopped"),
            SignInError::Failed(m) => m.clone(),
        }
    }
}

/// Read the answer the service sent to the loopback address (`code`/`state` or `error`).
pub fn read_answer(service: Service, params: &HashMap<String, String>, state: &str) -> Option<Result<Zeroizing<String>, SignInError>> {
    if let Some(err) = params.get("error") {
        let desc = params.get("error_description").map(String::as_str).unwrap_or("");
        // AADSTS65001 (no consent), 90094/90095 (admin approval required/requested).
        let admin = err == "consent_required" || ["AADSTS90094", "AADSTS90095", "AADSTS65001"].iter().any(|c| desc.contains(c));
        return Some(Err(if admin {
            SignInError::AdminApproval
        } else if err == "access_denied" {
            SignInError::Cancelled
        } else {
            SignInError::Failed(match service {
                Service::Microsoft => folio_i18n::tr!("cal-msoauth-incomplete", err = err.as_str()),
                Service::Google => folio_i18n::tr!("cal-msoauth-google-incomplete", err = err.as_str()),
            })
        }));
    }
    let code = params.get("code")?;
    if params.get("state").map(String::as_str) != Some(state) {
        // Not ours (a stale tab, another app): keep waiting.
        return None;
    }
    Some(Ok(Zeroizing::new(code.clone())))
}

fn token_call(service: Service, http: &dyn HttpClient, body: String, now_ms: i64) -> Result<Tokens, FetchError> {
    let body_is_refresh = body.contains("grant_type=refresh_token");
    let req = HttpRequest {
        method: "POST".into(),
        url: service.token_url(),
        headers: vec![("Content-Type".into(), "application/x-www-form-urlencoded".into()), ("Accept".into(), "application/json".into())],
        body: body.into_bytes(),
    };
    let t0 = Instant::now();
    let grant = if body_is_refresh { "refresh" } else { "exchange the code" };
    let resp = http.send(req).inspect_err(|e| crate::diag::warn("accounts: no answer to the token request", &[("service", service.word().into()), ("step", grant.into()), ("error", crate::diag::text(&e.message)), ("ms", crate::diag::since(t0))]))?;
    let v: Value = serde_json::from_slice(&resp.body).unwrap_or(Value::Null);
    if resp.status == 200 {
        let access = v.get("access_token").and_then(Value::as_str).ok_or_else(|| FetchError::new(FetchErrorKind::BadData, match service { Service::Microsoft => folio_i18n::tr!("cal-msoauth-no-access"), Service::Google => folio_i18n::tr!("cal-msoauth-google-no-access") }))?;
        let expires = v.get("expires_in").and_then(|e| e.as_i64().or_else(|| e.as_str().and_then(|s| s.parse().ok()))).unwrap_or(3600);
        crate::diag::info(
            "accounts: token obtained",
            &[("service", service.word().into()), ("step", grant.into()), ("expires_in_s", expires.into()), ("has_refresh_token", v.get("refresh_token").is_some().into()), ("ms", crate::diag::since(t0))],
        );
        // «Users may not grant your app access to all of them»: with only one of the two there is no calendar to show.
        if service == Service::Google
            && let Some(given) = v.get("scope").and_then(Value::as_str)
            && ![GOOGLE_EVENTS, GOOGLE_LIST].iter().all(|s| given.split(' ').any(|g| g == *s))
        {
            crate::diag::warn("accounts: a permission was left out", &[("service", service.word().into())]);
            return Err(FetchError::new(FetchErrorKind::Auth, folio_i18n::tr!("cal-accounts-google-denied")));
        }
        return Ok(Tokens {
            access: Zeroizing::new(access.to_string()),
            refresh: v.get("refresh_token").and_then(Value::as_str).map(|r| Zeroizing::new(r.to_string())),
            expires_ms: now_ms + expires * 1000,
        });
    }
    let code = v.get("error").and_then(Value::as_str).unwrap_or("");
    // `error` and `error_description` are the service's technical words (AADSTS codes), never tokens.
    crate::diag::warn(
        "accounts: the token request was rejected",
        &[
            ("service", service.word().into()),
            ("step", grant.into()),
            ("status", resp.status.into()),
            ("error", crate::diag::text(code)),
            ("description", crate::diag::text(v.get("error_description").and_then(Value::as_str).unwrap_or(""))),
            ("ms", crate::diag::since(t0)),
        ],
    );
    match (resp.status, code) {
        (_, "invalid_grant" | "interaction_required" | "consent_required") => Err(FetchError::new(FetchErrorKind::AuthExpired, match service { Service::Microsoft => folio_i18n::tr!("cal-msoauth-signed-out"), Service::Google => folio_i18n::tr!("cal-msoauth-google-signed-out") })),
        (429 | 503, _) => Err(FetchError::new(FetchErrorKind::Throttled { retry_after_s: resp.header("retry-after").and_then(|s| s.trim().parse().ok()) }, match service { Service::Microsoft => folio_i18n::tr!("cal-msoauth-throttled"), Service::Google => folio_i18n::tr!("cal-msoauth-google-throttled") })),
        (s, c) => Err(FetchError::new(FetchErrorKind::Other, match service { Service::Microsoft => folio_i18n::tr!("cal-msoauth-rejected", status = s, sep = if c.is_empty() { "" } else { ", " }, code = c), Service::Google => folio_i18n::tr!("cal-msoauth-google-rejected", status = s, sep = if c.is_empty() { "" } else { ", " }, code = c) })),
    }
}

/// Exchange the code of the browser sign-in for tokens.
pub fn exchange_code(service: Service, http: &dyn HttpClient, code: &str, verifier: &str, redirect: &str, now_ms: i64) -> Result<Tokens, FetchError> {
    ask(service, http, &[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", redirect), ("code_verifier", verifier)], now_ms)
}

/// A new access token (and, from Microsoft, refresh token) from a refresh token.
/// [`FetchErrorKind::AuthExpired`]: the session is over, sign in again.
pub fn refresh(service: Service, http: &dyn HttpClient, refresh_token: &str, now_ms: i64) -> Result<Tokens, FetchError> {
    ask(service, http, &[("grant_type", "refresh_token"), ("refresh_token", refresh_token)], now_ms)
}

fn ask(service: Service, http: &dyn HttpClient, what: &[(&str, &str)], now_ms: i64) -> Result<Tokens, FetchError> {
    let mut p = vec![("client_id", service.client())];
    match service {
        Service::Microsoft => p.push(("scope", SCOPES)),
        Service::Google => p.extend(GOOGLE_SECRET.filter(|s| !s.is_empty()).map(|s| ("client_secret", s))),
    }
    p.extend(what);
    token_call(service, http, form(&p), now_ms)
}

// ------------------------------------------------------------------ access tokens in memory

fn cache() -> &'static Mutex<HashMap<String, (Zeroizing<String>, i64)>> {
    static C: OnceLock<Mutex<HashMap<String, (Zeroizing<String>, i64)>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// The cached access token of an account, if it is good for a while yet.
pub fn cached_access(account_id: &str, now_ms: i64) -> Option<Zeroizing<String>> {
    let c = cache().lock().ok()?;
    c.get(account_id).filter(|(_, exp)| *exp - MARGIN_MS > now_ms).map(|(t, _)| t.clone())
}

pub fn remember_access(account_id: &str, t: &Tokens) {
    if let Ok(mut c) = cache().lock() {
        c.insert(account_id.to_string(), (t.access.clone(), t.expires_ms));
    }
}

pub fn forget_access(account_id: &str) {
    if let Ok(mut c) = cache().lock() {
        c.remove(account_id);
    }
}

// ------------------------------------------------------------------ loopback

/// Where the browser comes back to.
pub struct Loopback {
    v4: TcpListener,
    v6: Option<TcpListener>,
    port: u16,
}

fn page_ok() -> String {
    folio_i18n::tr!("cal-msoauth-page-ok")
}

fn page(title: &str, text: &str) -> String {
    let lang = folio_i18n::lang().code();
    format!(
        "<!doctype html><html lang=\"{lang}\"><head><meta charset=\"utf-8\"><title>Folio</title>\
<style>body{{margin:0;height:100vh;display:grid;place-items:center;background:#101211;color:#e6e8e6;\
font:15px/1.5 system-ui,sans-serif}}main{{max-width:420px;padding:32px;text-align:center}}\
h1{{font:500 22px/1.3 Georgia,serif;margin:0 0 8px}}p{{color:#a3a8a4;margin:0}}</style></head>\
<body><main><h1>{title}</h1><p>{text}</p></main></body></html>"
    )
}

impl Loopback {
    pub fn bind() -> std::io::Result<Self> {
        let v4 = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
        let port = v4.local_addr()?.port();
        let v6 = TcpListener::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, port))).ok();
        v4.set_nonblocking(true)?;
        if let Some(l) = &v6 {
            l.set_nonblocking(true)?;
        }
        Ok(Self { v4, v6, port })
    }

    /// (Google advises against `localhost`, which a firewall may stop; Microsoft has it registered so.)
    pub fn redirect_uri(&self, service: Service) -> String {
        let host = if service == Service::Google { "127.0.0.1" } else { "localhost" };
        format!("http://{host}:{}", self.port)
    }

    /// Wait for the service's answer: the code, or why there is none. Answers every browser request
    /// with a short page. Blocking; checks `stop` ten times a second.
    pub fn wait(&self, service: Service, state: &str, stop: &AtomicBool, limit: Duration) -> Result<Zeroizing<String>, SignInError> {
        let until = Instant::now() + limit;
        crate::diag::info("accounts: waiting for the browser", &[("service", service.word().into()), ("port", self.port.into()), ("limit_s", limit.as_secs().into())]);
        let t0 = Instant::now();
        loop {
            if stop.load(Ordering::Relaxed) || Instant::now() > until {
                crate::diag::info("accounts: stopped waiting for the browser", &[("timed_out", (!stop.load(Ordering::Relaxed)).into()), ("ms", crate::diag::since(t0))]);
                return Err(SignInError::Stopped);
            }
            let conn = match self.v4.accept() {
                Ok((s, _)) => Some(s),
                Err(_) => self.v6.as_ref().and_then(|l| l.accept().ok()).map(|(s, _)| s),
            };
            let Some(stream) = conn else {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            };
            if let Some(r) = Self::serve(service, stream, state) {
                match &r {
                    Ok(_) => crate::diag::info("accounts: code received on the local port", &[("ms", crate::diag::since(t0))]),
                    Err(e) => crate::diag::warn("accounts: the service returned an error in the browser", &[("result", crate::diag::text(format!("{e:?}"))), ("ms", crate::diag::since(t0))]),
                }
                return r;
            }
        }
    }

    fn serve(service: Service, mut s: TcpStream, state: &str) -> Option<Result<Zeroizing<String>, SignInError>> {
        let _ = s.set_nonblocking(false);
        let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        // Headers (and a small form body, if a browser ever posts one), at most 64 KB.
        let mut need: Option<usize> = None;
        while buf.len() < 64 * 1024 {
            match s.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
            if let Some(h) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..h]).to_ascii_lowercase();
                let len = head.lines().find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
                need = Some(h + 4 + len.min(32 * 1024));
            }
            if need.is_some_and(|n| buf.len() >= n) {
                break;
            }
        }
        let text = String::from_utf8_lossy(&buf).into_owned();
        let first = text.lines().next().unwrap_or("");
        let mut parts = first.split(' ');
        let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or("/"));
        let mut params = target.split_once('?').map(|(_, q)| parse_pairs(q)).unwrap_or_default();
        if method == "POST"
            && let Some((_, body)) = text.split_once("\r\n\r\n")
        {
            params.extend(parse_pairs(body.trim()));
        }
        let answer = read_answer(service, &params, state);
        if let Some(err) = params.get("error") {
            crate::diag::warn("accounts: the browser came back with an error", &[("error", crate::diag::text(err)), ("description", crate::diag::text(params.get("error_description").map(String::as_str).unwrap_or("")))]);
        } else if answer.is_none() && !params.is_empty() {
            crate::diag::debug("accounts: request ignored on the local port (different state or no code)", &[("params", params.len().into())]);
        }
        let (status, html) = match &answer {
            Some(Ok(_)) => ("200 OK", page(&folio_i18n::tr!("cal-msoauth-page-ok-title"), &page_ok())),
            Some(Err(SignInError::AdminApproval)) => ("200 OK", page(&folio_i18n::tr!("cal-msoauth-page-admin-title"), &folio_i18n::tr!("cal-msoauth-page-admin-text"))),
            Some(Err(_)) => ("200 OK", page(&folio_i18n::tr!("cal-msoauth-page-fail-title"), &folio_i18n::tr!("cal-msoauth-page-fail-text"))),
            None => ("404 Not Found", page("Folio", &folio_i18n::tr!("cal-msoauth-page-404"))),
        };
        let _ = write!(
            s,
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{html}",
            html.len()
        );
        let _ = s.flush();
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::calendar::HttpResponse;

    struct Fake(Mutex<Vec<HttpRequest>>, u16, &'static str);
    impl HttpClient for Fake {
        fn send(&self, req: HttpRequest) -> Result<folio_core::calendar::HttpResponse, FetchError> {
            self.0.lock().unwrap().push(req);
            Ok(HttpResponse { status: self.1, headers: vec![], body: self.2.as_bytes().to_vec() })
        }
    }

    #[test]
    fn ms_pkce_matches_the_rfc_example() {
        // RFC 7636 appendix B.
        let p = Pkce::from_verifier("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into());
        assert_eq!(p.challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(Pkce::new().verifier.len(), 43);
    }

    #[test]
    fn ms_the_sign_in_page_asks_for_calendars_with_pkce() {
        let u = authorize_url(Service::Microsoft, "http://localhost:5123", "st", "ch", None);
        assert!(u.starts_with("https://login.microsoftonline.com/common/oauth2/v2.0/authorize?client_id=cbe7786e-52fb-4087-9c46-01c83e3008ca&"));
        for part in ["redirect_uri=http%3A%2F%2Flocalhost%3A5123", "scope=offline_access%20User.Read%20Calendars.ReadWrite", "code_challenge_method=S256", "state=st", "prompt=select_account"] {
            assert!(u.contains(part), "{part} in {u}");
        }
        assert!(authorize_url(Service::Microsoft, "http://localhost:1", "s", "c", Some("ana@empresa.com")).contains("login_hint=ana%40empresa.com"));
        assert!(!admin_consent_url().contains("common"));
    }

    #[test]
    fn ms_answers_on_the_loopback_are_read() {
        let p = |q: &str| parse_pairs(q);
        assert_eq!(read_answer(Service::Microsoft, &p("code=abc%2Fd&state=s1"), "s1").unwrap().unwrap().as_str(), "abc/d");
        assert!(read_answer(Service::Microsoft, &p("code=abc&state=otro"), "s1").is_none(), "a foreign state is ignored");
        assert!(read_answer(Service::Microsoft, &p(""), "s1").is_none(), "favicon and the like");
        assert_eq!(read_answer(Service::Microsoft, &p("error=access_denied&error_description=the+user+canceled"), "s1").unwrap().unwrap_err(), SignInError::Cancelled);
        assert_eq!(
            read_answer(Service::Microsoft, &p("error=access_denied&error_description=AADSTS90094%3A+admin+approval"), "s1").unwrap().unwrap_err(),
            SignInError::AdminApproval
        );
    }

    #[test]
    fn ms_tokens_are_exchanged_and_refreshed() {
        let ok = Fake(Mutex::new(vec![]), 200, r#"{"access_token":"AT","refresh_token":"RT2","expires_in":3599,"token_type":"Bearer"}"#);
        let t = exchange_code(Service::Microsoft, &ok, "the-code", "ver", "http://localhost:9", 1000).unwrap();
        assert_eq!((t.access.as_str(), t.refresh.as_deref().map(|s| s.as_str()), t.expires_ms), ("AT", Some("RT2"), 1000 + 3_599_000));
        let req = ok.0.lock().unwrap()[0].clone();
        let body = String::from_utf8(req.body).unwrap();
        assert!(req.url.ends_with("/oauth2/v2.0/token"));
        assert!(body.contains("grant_type=authorization_code") && body.contains("code_verifier=ver") && body.contains("code=the-code"));
        assert!(!body.contains("client_secret"));
        assert!(!format!("{t:?}").contains("AT"), "tokens are never printed");

        let gone = Fake(Mutex::new(vec![]), 400, r#"{"error":"invalid_grant","error_description":"AADSTS70008: expired"}"#);
        assert_eq!(refresh(Service::Microsoft, &gone, "RT", 0).unwrap_err().kind, FetchErrorKind::AuthExpired);
        let busy = Fake(Mutex::new(vec![]), 429, "{}");
        assert!(matches!(refresh(Service::Microsoft, &busy, "RT", 0).unwrap_err().kind, FetchErrorKind::Throttled { .. }));
    }

    #[test]
    fn google_asks_for_events_and_the_list_and_minds_what_was_given() {
        let u = authorize_url(Service::Google, "http://127.0.0.1:5123", "st", "ch", None);
        assert!(u.contains("scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fcalendar.events%20https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fcalendar.calendarlist.readonly"), "{u}");
        assert!(u.contains("code_challenge_method=S256") && !u.contains("response_mode"));
        let all = Fake(Mutex::new(vec![]), 200, r#"{"access_token":"AT","refresh_token":"RT","expires_in":3599,"scope":"https://www.googleapis.com/auth/calendar.events https://www.googleapis.com/auth/calendar.calendarlist.readonly"}"#);
        assert!(exchange_code(Service::Google, &all, "c", "v", "http://127.0.0.1:9", 0).unwrap().refresh.is_some());
        let half = Fake(Mutex::new(vec![]), 200, r#"{"access_token":"AT","expires_in":3599,"scope":"https://www.googleapis.com/auth/calendar.events"}"#);
        assert_eq!(exchange_code(Service::Google, &half, "c", "v", "http://127.0.0.1:9", 0).unwrap_err().kind, FetchErrorKind::Auth);
        assert!(Service::of("google") == Some(Service::Google) && Service::of("icloud").is_none());
    }

    #[test]
    fn ms_access_tokens_are_cached_until_close_to_expiry() {
        let t = Tokens { access: Zeroizing::new("AT".into()), refresh: None, expires_ms: 10 * 60 * 1000 };
        remember_access("acc_cache_test", &t);
        assert!(cached_access("acc_cache_test", 0).is_some());
        assert!(cached_access("acc_cache_test", 6 * 60 * 1000).is_none(), "renewed 5 min before");
        forget_access("acc_cache_test");
        assert!(cached_access("acc_cache_test", 0).is_none());
    }

    #[test]
    fn ms_the_loopback_takes_the_code_and_answers_the_browser() {
        let lb = Loopback::bind().unwrap();
        let port = lb.redirect_uri(Service::Microsoft).rsplit(':').next().unwrap().parse::<u16>().unwrap();
        let client = std::thread::spawn(move || {
            let get = |path: &str| {
                let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
                write!(s, "GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
                let mut out = String::new();
                let _ = s.read_to_string(&mut out);
                out
            };
            let a = get("/favicon.ico");
            let b = get("/?code=C0DE&state=s9");
            (a, b)
        });
        let stop = AtomicBool::new(false);
        let code = lb.wait(Service::Microsoft, "s9", &stop, Duration::from_secs(10)).unwrap();
        assert_eq!(code.as_str(), "C0DE");
        let (a, b) = client.join().unwrap();
        assert!(a.starts_with("HTTP/1.1 404"));
        assert!(b.starts_with("HTTP/1.1 200") && b.contains("Ya puedes volver a Folio"));
        stop.store(true, Ordering::Relaxed);
        assert_eq!(lb.wait(Service::Microsoft, "s9", &stop, Duration::from_secs(1)).unwrap_err(), SignInError::Stopped);
    }
}
