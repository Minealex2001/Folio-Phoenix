//! The words of the log and the clients the providers talk through.

use folio_core::calendar::{FetchError, FetchErrorKind, HttpClient, HttpGet, HttpRequest, HttpResponse};
use folio_i18n::tr;
use web_time::Duration;

fn is_http_url(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    u.starts_with("http://") || u.starts_with("https://")
}

/// The host of an address, for the log: a calendar address may carry a token in its path.
pub fn host_of(url: &str) -> folio_log::Value {
    let host = url.trim().parse::<ureq::http::Uri>().ok().and_then(|u| u.host().map(str::to_string));
    folio_log::text(host.unwrap_or_else(|| "-".into()))
}

/// A calendar provider as a fixed word.
pub fn provider_word(p: &str) -> &'static str {
    match p {
        "ics" => "ics",
        "caldav" => "caldav",
        "icloud" => "icloud",
        "microsoft" => "microsoft",
        "google" => "google",
        "system" | "syscal" => "system",
        folio_store::CAL_SYSTEM_FAR => "system of another computer",
        _ => "other",
    }
}

/// A fetch error's class as a fixed word.
pub fn kind_word(k: FetchErrorKind) -> folio_log::Value {
    match k {
        FetchErrorKind::Offline => "offline",
        FetchErrorKind::NotFound => "not found",
        FetchErrorKind::Auth => "access denied",
        FetchErrorKind::BadData => "bad data",
        FetchErrorKind::Config => "config",
        FetchErrorKind::Other => "other",
        FetchErrorKind::AuthExpired => "session expired",
        FetchErrorKind::Conflict => "conflict",
        FetchErrorKind::Throttled { .. } => "throttled by the server",
        FetchErrorKind::SyncTokenInvalid => "invalid sync token",
    }
    .into()
}

const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
const HTTP_CONNECT: Duration = Duration::from_secs(10);
const HTTP_MAX: u64 = 50 * 1024 * 1024;

/// The providers' HTTP client: any method, no automatic redirects (the CalDAV code follows them and
/// decides where the credentials may go), every status is an answer, a time-out and a size cap.
/// Nothing about a request (body, `Authorization`) is ever logged.
pub struct UreqClient {
    agent: ureq::Agent,
}

impl UreqClient {
    pub fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .timeout_global(Some(HTTP_TIMEOUT))
            .timeout_connect(Some(HTTP_CONNECT))
            .user_agent("Folio")
            .build()
            .into();
        Self { agent }
    }
}

impl HttpClient for UreqClient {
    fn send(&self, req: HttpRequest) -> Result<HttpResponse, FetchError> {
        if !is_http_url(&req.url) {
            folio_log::warn("accounts: address rejected (not http or https)", &[]);
            return Err(FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-http-only")));
        }
        let t0 = web_time::Instant::now();
        let (method, host) = (req.method.clone(), host_of(&req.url));
        let mut b = ureq::http::Request::builder().method(req.method.as_str()).uri(req.url.as_str());
        for (k, v) in &req.headers {
            b = b.header(k.as_str(), v.as_str());
        }
        let r = b.body(req.body).map_err(|_| FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-bad-url")))?;
        let mut resp = self.agent.run(r).map_err(|e| {
            use ureq::Error as E;
            let detail = if matches!(e, E::BadUri(_)) { folio_log::text("invalid address") } else { folio_log::err(&e) };
            folio_log::warn("accounts: HTTP request failed", &[("method", folio_log::text(&method)), ("host", host.clone()), ("error", detail), ("ms", folio_log::since(t0))]);
            match e {
                E::Timeout(_) => FetchError::new(FetchErrorKind::Offline, tr!("cal-accounts-timeout")),
                E::BadUri(_) => FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-bad-url")),
                E::HostNotFound => FetchError::new(FetchErrorKind::Offline, tr!("cal-accounts-no-host")),
                _ => FetchError::new(FetchErrorKind::Offline, tr!("cal-accounts-offline")),
            }
        })?;
        let status = resp.status().as_u16();
        let headers = resp.headers().iter().map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string())).collect();
        let body = resp
            .body_mut()
            .with_config()
            .limit(HTTP_MAX)
            .read_to_vec()
            .map_err(|e| {
                folio_log::warn("accounts: HTTP response cut off or too large", &[("method", folio_log::text(&method)), ("host", host.clone()), ("status", status.into()), ("error", folio_log::err(&e))]);
                FetchError::new(FetchErrorKind::Offline, tr!("cal-accounts-cut-off"))
            })?;
        if status >= 400 {
            // The server's own words about the failure (never a calendar: those answer 2xx).
            let said = String::from_utf8_lossy(&body[..body.len().min(600)]).into_owned();
            folio_log::warn("accounts: server answered with an error", &[("method", folio_log::text(&method)), ("host", host), ("status", status.into()), ("bytes", body.len().into()), ("ms", folio_log::since(t0)), ("server_text", folio_log::text(said))]);
        } else {
            folio_log::debug("accounts: HTTP request", &[("method", folio_log::text(&method)), ("host", host), ("status", status.into()), ("bytes", body.len().into()), ("ms", folio_log::since(t0))]);
        }
        Ok(HttpResponse { status, headers, body })
    }
}

/// The biggest `.ics` file a subscription may download.
pub const MAX_ICS_BYTES: u64 = 8 * 1024 * 1024;
const GET_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);

/// Downloads an `.ics` address with the same rules as remote pictures: http or https only, a plain
/// GET (nothing else is ever sent: no body, no cookies, no credentials), a time-out, a size cap.
pub struct UreqGet {
    max: u64,
    timeout: Duration,
}

impl UreqGet {
    pub fn new() -> Self {
        Self { max: MAX_ICS_BYTES, timeout: GET_TIMEOUT }
    }
    #[cfg(test)]
    fn with(max: u64, timeout: Duration) -> Self {
        Self { max, timeout }
    }
}

impl HttpGet for UreqGet {
    fn get_text(&self, url: &str) -> Result<String, FetchError> {
        if !is_http_url(url) {
            return Err(FetchError::new(FetchErrorKind::Config, tr!("cal-data-http-only")));
        }
        let agent = ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                .timeout_global(Some(self.timeout))
                .timeout_connect(Some(CONNECT_TIMEOUT))
                .max_redirects(4)
                .user_agent("Folio")
                .build(),
        );
        let t0 = web_time::Instant::now();
        let resp = agent.get(url).header("Accept", "text/calendar, text/plain, */*").call().map_err(|e| {
            let (estado, detalle) = match &e {
                ureq::Error::StatusCode(c) => (Some(*c), folio_log::text("respuesta con error")),
                ureq::Error::BadUri(_) => (None, folio_log::text("dirección no válida")),
                other => (None, folio_log::err(other)),
            };
            folio_log::warn("calendar: subscription download failed", &[("host", host_of(url)), ("status", estado.into()), ("detail", detalle), ("ms", folio_log::since(t0))]);
            map_ureq(e)
        })?;
        if resp.body().content_length().is_some_and(|n| n > self.max) {
            folio_log::warn("calendar: subscription file is too large", &[("host", host_of(url)), ("announced_bytes", resp.body().content_length().into()), ("limit", self.max.into())]);
            return Err(FetchError::new(FetchErrorKind::BadData, tr!("cal-data-too-big")));
        }
        let bytes = resp
            .into_body()
            .with_config()
            .limit(self.max)
            .read_to_vec()
            .map_err(|e| {
                folio_log::warn("calendar: could not read the subscription response", &[("host", host_of(url)), ("error", folio_log::err(&e))]);
                FetchError::new(FetchErrorKind::BadData, tr!("cal-data-read-failed", detail = e.to_string()))
            })?;
        folio_log::debug("calendar: subscription downloaded", &[("host", host_of(url)), ("bytes", bytes.len().into()), ("ms", folio_log::since(t0))]);
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

fn map_ureq(e: ureq::Error) -> FetchError {
    use ureq::Error as E;
    match e {
        E::StatusCode(code @ (404 | 410)) => FetchError::new(FetchErrorKind::NotFound, tr!("cal-data-gone-url", code = code.to_string())),
        E::StatusCode(code @ (401 | 403)) => FetchError::new(FetchErrorKind::Auth, tr!("cal-data-private", code = code.to_string())),
        E::StatusCode(code) => FetchError::new(FetchErrorKind::Other, tr!("cal-data-server-error", code = code.to_string())),
        E::BadUri(_) => FetchError::new(FetchErrorKind::Config, tr!("cal-data-bad-url")),
        E::Timeout(_) => FetchError::new(FetchErrorKind::Offline, tr!("cal-data-timeout")),
        E::HostNotFound | E::ConnectionFailed | E::Io(_) => FetchError::new(FetchErrorKind::Offline, tr!("cal-data-offline")),
        other => FetchError::new(FetchErrorKind::Other, tr!("cal-data-download-failed", detail = other.to_string())),
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Serve one canned HTTP response on localhost and return its address.
    fn serve(response: Vec<u8>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = l.accept() {
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                let _ = s.write_all(&response);
            }
        });
        format!("http://{addr}/cal.ics")
    }

    fn http(status: &str, body: &str) -> Vec<u8> {
        format!("HTTP/1.1 {status}\r\nContent-Type: text/calendar\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).into_bytes()
    }

    #[test]
    fn http_client_maps_statuses_and_enforces_the_cap() {
        let g = UreqGet::new();
        assert_eq!(g.get_text(&serve(http("200 OK", "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n"))).unwrap(), "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n");
        assert_eq!(g.get_text(&serve(http("404 Not Found", "nope"))).unwrap_err().kind, FetchErrorKind::NotFound);
        assert_eq!(g.get_text(&serve(http("403 Forbidden", "nope"))).unwrap_err().kind, FetchErrorKind::Auth);
        assert_eq!(g.get_text(&serve(http("500 Server Error", "x"))).unwrap_err().kind, FetchErrorKind::Other);
        let small = UreqGet::with(100, Duration::from_secs(5));
        assert_eq!(small.get_text(&serve(http("200 OK", &"x".repeat(500)))).unwrap_err().kind, FetchErrorKind::BadData);
        // not http at all
        assert_eq!(g.get_text("file:///c:/x.ics").unwrap_err().kind, FetchErrorKind::Config);
        // nobody listening: offline
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x.ics", l.local_addr().unwrap());
        drop(l);
        assert_eq!(g.get_text(&url).unwrap_err().kind, FetchErrorKind::Offline);
    }

    #[test]
    fn http_client_times_out() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x.ics", l.local_addr().unwrap());
        // accepts and never answers
        let _hold = std::thread::spawn(move || {
            let _c = l.accept();
            std::thread::sleep(Duration::from_secs(3));
        });
        let g = UreqGet::with(1000, Duration::from_millis(400));
        let t0 = web_time::Instant::now();
        let e = g.get_text(&url).unwrap_err();
        assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
        assert_eq!(e.kind, FetchErrorKind::Offline);
    }
}
