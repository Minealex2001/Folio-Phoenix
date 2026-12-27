//! JSON over HTTPS. The key goes only to the address it was given for: redirects are not followed.

use serde_json::Value;
use web_time::{Duration, Instant};

use crate::{Error, Result};

const MAX: u64 = 32 << 20;

/// `https://host[:port][/path]`, without a final `/`. `http` only for a machine of the house.
pub fn base(text: &str) -> Result<String> {
    let t = text.trim().trim_end_matches('/');
    let t = if t.contains("://") { t.to_string() } else { format!("https://{t}") };
    let u = url::Url::parse(&t).map_err(|_| Error::Address)?;
    if t.ends_with(':') {
        return Err(Error::Address);
    }
    let host = u.host_str().filter(|h| !h.is_empty()).ok_or(Error::Address)?;
    if !u.username().is_empty() || u.password().is_some() || !(u.scheme() == "https" || u.scheme() == "http" && at_home(host)) {
        return Err(Error::Address);
    }
    let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
    Ok(format!("{}://{host}{port}{}", u.scheme(), u.path().trim_end_matches('/')))
}

/// A machine of the house: where `http` is all there is.
fn at_home(host: &str) -> bool {
    match host.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(a)) => a.is_private() || a.is_loopback() || a.is_link_local(),
        Ok(std::net::IpAddr::V6(a)) => a.is_loopback() || a.is_unique_local() || a.is_unicast_link_local(),
        Err(_) => !host.contains('.') || [".local", ".lan", ".internal", ".home.arpa"].iter().any(|e| host.ends_with(e)),
    }
}

pub struct Http {
    agent: ureq::Agent,
    service: &'static str,
    base: String,
    /// Sent with every request (the key among them).
    headers: Vec<(&'static str, zeroize::Zeroizing<String>)>,
}

pub struct Answer {
    pub body: Value,
    pub next: Option<String>,
}

impl Http {
    pub fn new(service: &'static str, base: &str, headers: Vec<(&'static str, zeroize::Zeroizing<String>)>) -> Self {
        let agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(40)))
            .user_agent("Folio")
            .build()
            .into();
        Self { agent, service, base: base.to_string(), headers }
    }

    pub fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        self.send("GET", path, query, None).map(|a| a.body)
    }

    pub fn send(&self, method: &str, path: &str, query: &[(&str, &str)], body: Option<&Value>) -> Result<Answer> {
        let mut u = url::Url::parse(&format!("{}{path}", self.base)).map_err(|_| Error::Address)?;
        if !query.is_empty() {
            u.query_pairs_mut().extend_pairs(query);
        }
        let started = Instant::now();
        let mut b = ureq::http::Request::builder().method(method).uri(u.as_str()).header("Accept", "application/json");
        for (k, v) in &self.headers {
            // (GitHub has its own `Accept`)
            if k.eq_ignore_ascii_case("accept") {
                if let Some(h) = b.headers_mut() {
                    h.remove("accept");
                }
            }
            b = b.header(*k, v.as_str());
        }
        let text = body.map(Value::to_string);
        if let Some(t) = &text {
            b = b.header("Content-Type", "application/json").header("Content-Length", t.len().to_string());
        }
        let sent = match text {
            Some(t) => b.body(ureq::SendBody::from_owned_reader(std::io::Cursor::new(t.into_bytes()))).map_err(|_| Error::Address).and_then(|r| self.agent.run(r).map_err(|_| Error::Network)),
            None => b.body(ureq::SendBody::none()).map_err(|_| Error::Address).and_then(|r| self.agent.run(r).map_err(|_| Error::Network)),
        };
        let ms = folio_log::ms(started.elapsed());
        let mut r = match sent {
            Ok(r) => r,
            Err(e) => {
                folio_log::warn("connect: no answer", &[("service", self.service.into()), ("reason", folio_log::err(&e)), ("ms", ms)]);
                return Err(e);
            }
        };
        let status = r.status().as_u16();
        let head = |k: &str| r.headers().get(k).and_then(|v| v.to_str().ok()).map(str::to_string);
        let next = head("x-next-page").filter(|n| !n.is_empty()).or_else(|| head("link").and_then(|l| next_page(&l)));
        let wait = head("retry-after").and_then(|v| v.parse::<u64>().ok());
        let spent = head("x-ratelimit-remaining").as_deref() == Some("0");
        let text = r.body_mut().with_config().limit(MAX).read_to_string().map_err(|_| Error::Network)?;
        let e = match status {
            200..=299 => {
                let body = if text.trim().is_empty() { Value::Null } else { serde_json::from_str(&text).map_err(|_| Error::Odd("not JSON"))? };
                return Ok(Answer { body, next });
            }
            429 => Error::Busy(wait.unwrap_or(60)),
            403 if spent || wait.is_some() => Error::Busy(wait.unwrap_or(300)),
            401 | 403 => Error::Key,
            404 => Error::Gone,
            s => Error::Refused(s, reason(&text)),
        };
        folio_log::warn("connect: refused", &[("service", self.service.into()), ("status", status.into()), ("ms", ms)]);
        Err(e)
    }
}

/// The page of `rel="next"` in a `Link` header.
fn next_page(link: &str) -> Option<String> {
    let l = link.split(',').find(|p| p.contains("rel=\"next\""))?;
    let u = url::Url::parse(l.split_once('<')?.1.split_once('>')?.0).ok()?;
    u.query_pairs().find(|(k, _)| k == "page").map(|(_, v)| v.into_owned())
}

/// What the service says went wrong, however it spells it.
fn reason(text: &str) -> String {
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        // Trello answers in plain words.
        let t = text.trim();
        return if t.len() <= 160 && !t.starts_with('<') { t.to_string() } else { String::new() };
    };
    let first = |v: &Value| match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(a) => a.iter().find_map(|x| x.as_str().map(str::to_string).or_else(|| x.get("message").and_then(Value::as_str).map(str::to_string))),
        Value::Object(o) => o.values().find_map(|x| x.as_str().map(str::to_string).or_else(|| x.get(0).and_then(Value::as_str).map(str::to_string))),
        _ => None,
    };
    let s = ["errorMessages", "errors", "error_description", "message", "error"].iter().filter_map(|k| v.get(k)).find_map(first).unwrap_or_default();
    s.chars().take(200).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_tidied_and_http_stays_at_home() {
        assert_eq!(base(" acme.atlassian.net/ ").unwrap(), "https://acme.atlassian.net");
        assert_eq!(base("https://git.acme.com:8443/gitlab/").unwrap(), "https://git.acme.com:8443/gitlab");
        assert_eq!(base("http://192.168.1.20:8080").unwrap(), "http://192.168.1.20:8080");
        assert_eq!(base("http://youtrack.lan").unwrap(), "http://youtrack.lan");
        for bad in ["http://git.acme.com", "http://8.8.8.8", "ftp://x.com", "https://me:pw@x.com", "", "https://"] {
            assert_eq!(base(bad), Err(Error::Address), "{bad}");
        }
    }

    #[test]
    fn the_next_page_and_the_reasons_are_read() {
        assert_eq!(next_page(r#"<https://api.github.com/x?page=2&per_page=100>; rel="next", <https://api.github.com/x?page=9>; rel="last""#).as_deref(), Some("2"));
        assert_eq!(next_page(r#"<https://api.github.com/x?page=1>; rel="prev""#), None);
        assert_eq!(reason(r#"{"errorMessages":[],"errors":{"summary":"You must specify a summary"}}"#), "You must specify a summary");
        assert_eq!(reason(r#"{"message":"Validation Failed","errors":[{"message":"title is too long"}]}"#), "title is too long");
        assert_eq!(reason("invalid id"), "invalid id");
        assert_eq!(reason("<html>…"), "");
    }
}
