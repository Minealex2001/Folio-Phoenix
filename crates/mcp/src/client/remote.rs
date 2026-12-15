//! The Streamable HTTP transport (client side).
//!
//! - Every message is its own `POST` with `Accept: application/json, text/event-stream`; the answer is a JSON object
//!   or an SSE stream that ends with the response (notifications before it are ignored; a legacy server's own
//!   requests on the stream are answered with a `POST`: `ping` → `{}`, anything else «method not found»).
//! - Legacy sessions: the `Mcp-Session-Id` of the `initialize` answer goes on every later request, with
//!   `MCP-Protocol-Version`; dropping the client sends `DELETE` (best effort).
//! - Modern requests carry `MCP-Protocol-Version`, `Mcp-Method`, `Mcp-Name` (encoded if needed) and `Mcp-Param-*`.
//! - Each request runs on a helper thread with its own `ureq` agent: cancelling calls `Agent::shutdown`, which closes
//!   the connection (the cancellation signal of the modern transport); a legacy session also gets
//!   `notifications/cancelled`.
//! - `401` with an OAuth [`TokenSource`](super::TokenSource): the token is refreshed once and the request sent again;
//!   otherwise `401`/`403` come back as [`ErrorKind::Auth`] with the `WWW-Authenticate` challenge.
//! - A loopback address never goes through a proxy from the environment.

use std::io::{BufRead, BufReader, Read};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::oauth::{Challenge, is_loopback_url};
use super::{ErrorKind, HttpAuth, McpError, Mirror, Wire, encode_header_value};

/// Largest JSON body or SSE event read (16 MB).
const MAX_BODY: u64 = 16 * 1024 * 1024;

pub(crate) struct HttpWire {
    url: String,
    auth: HttpAuth,
    session: Option<String>,
    legacy_version: Option<String>,
    connect_timeout: Duration,
}

impl HttpWire {
    pub fn new(url: &str, auth: HttpAuth, timeout: Duration) -> Result<Self, McpError> {
        let u = url.trim();
        if !(u.starts_with("https://") || u.starts_with("http://")) {
            return Err(McpError::new(ErrorKind::Transport, "La dirección del servidor tiene que empezar por https://."));
        }
        Ok(HttpWire { url: u.to_string(), auth, session: None, legacy_version: None, connect_timeout: timeout.min(Duration::from_secs(30)) })
    }

    fn headers(&self, mirror: &Mirror, token: Option<&str>) -> Vec<(String, String)> {
        let mut h: Vec<(String, String)> = vec![
            ("Content-Type".into(), "application/json".into()),
            ("Accept".into(), "application/json, text/event-stream".into()),
        ];
        if let Some(v) = mirror.version.clone().or_else(|| self.legacy_version.clone()) {
            h.push(("MCP-Protocol-Version".into(), v));
        }
        if let Some(m) = &mirror.method {
            h.push(("Mcp-Method".into(), m.clone()));
        }
        if let Some(n) = &mirror.name {
            h.push(("Mcp-Name".into(), encode_header_value(n)));
        }
        h.extend(mirror.params.iter().cloned());
        if mirror.method.is_none()
            && let Some(s) = &self.session
        {
            h.push(("Mcp-Session-Id".into(), s.clone()));
        }
        match &self.auth {
            HttpAuth::None => {}
            HttpAuth::Header { name, value } => h.push((name.clone(), value.to_string())),
            HttpAuth::Bearer(_) => {
                if let Some(t) = token {
                    h.push(("Authorization".into(), format!("Bearer {t}")));
                }
            }
        }
        h
    }

    fn token(&self, refresh: bool) -> Result<Option<zeroize::Zeroizing<String>>, McpError> {
        match &self.auth {
            HttpAuth::Bearer(src) => src.token(refresh),
            _ => Ok(None),
        }
    }

    /// One POST, with the auth retry. `Ok(None)`: 202 Accepted (a notification).
    fn post(&mut self, msg: &Value, mirror: &Mirror, timeout: Duration, cancel: &dyn Fn() -> bool) -> Result<Option<Value>, McpError> {
        let mut token = self.token(false)?;
        let mut refreshed = false;
        loop {
            let headers = self.headers(mirror, token.as_deref().map(|s| s.as_str()));
            let out = send(&self.url, headers, msg.to_string().into_bytes(), self.connect_timeout, timeout, msg.get("id").cloned(), cancel);
            match out {
                Err(e) if e.status == Some(401) && matches!(self.auth, HttpAuth::Bearer(_)) && !refreshed => {
                    refreshed = true;
                    token = self.token(true)?;
                    if token.is_none() {
                        return Err(e);
                    }
                }
                Err(e) => {
                    if e.kind == ErrorKind::Cancelled && self.session.is_some() && mirror.method.is_none() {
                        // legacy: tell the server too (the closed connection may not be enough for it)
                        if let Some(id) = msg.get("id") {
                            let note = json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": id, "reason": "Cancelado por el usuario" } });
                            let h = self.headers(&Mirror::default(), token.as_deref().map(|s| s.as_str()));
                            let _ = send(&self.url, h, note.to_string().into_bytes(), self.connect_timeout, Duration::from_secs(3), None, &|| false);
                        }
                    }
                    return Err(e);
                }
                Ok(Answer { body, session }) => {
                    if let Some(s) = session
                        && msg.get("method").and_then(Value::as_str) == Some("initialize")
                    {
                        self.session = Some(s);
                    }
                    return Ok(body);
                }
            }
        }
    }
}

impl Wire for HttpWire {
    fn request(&mut self, msg: &Value, mirror: &Mirror, timeout: Duration, cancel: &dyn Fn() -> bool) -> Result<Value, McpError> {
        match self.post(msg, mirror, timeout, cancel)? {
            Some(v) => Ok(v),
            None => Err(McpError::protocol("202 a una petición")),
        }
    }

    fn notify(&mut self, msg: &Value, mirror: &Mirror) -> Result<(), McpError> {
        self.post(msg, mirror, Duration::from_secs(10), &|| false).map(|_| ())
    }

    fn legacy_session(&mut self, version: &str) {
        self.legacy_version = Some(version.to_string());
    }

    fn reset(&mut self) {
        self.end_session();
        self.legacy_version = None;
    }
}

impl HttpWire {
    fn end_session(&mut self) {
        let Some(s) = self.session.take() else { return };
        let mut h = vec![("Mcp-Session-Id".to_string(), s)];
        if let Some(v) = &self.legacy_version {
            h.push(("MCP-Protocol-Version".into(), v.clone()));
        }
        if let Ok(Some(t)) = self.token(false) {
            h.push(("Authorization".into(), format!("Bearer {}", t.as_str())));
        } else if let HttpAuth::Header { name, value } = &self.auth {
            h.push((name.clone(), value.to_string()));
        }
        let agent = agent(&self.url, Duration::from_secs(3), Duration::from_secs(3));
        let mut req = agent.delete(&self.url);
        for (k, v) in &h {
            req = req.header(k.as_str(), v.as_str());
        }
        let _ = req.call();
    }
}

impl Drop for HttpWire {
    fn drop(&mut self) {
        self.end_session();
    }
}

struct Answer {
    body: Option<Value>,
    session: Option<String>,
}

pub(crate) fn agent(url: &str, connect: Duration, read: Duration) -> ureq::Agent {
    let builder = ureq::Agent::config_builder();
    let builder = if is_loopback_url(url) { builder.proxy(None) } else { builder };
    builder
        .http_status_as_error(false)
        .user_agent(concat!("Folio/", env!("CARGO_PKG_VERSION")))
        .timeout_resolve(Some(connect))
        .timeout_connect(Some(connect))
        .timeout_send_request(Some(connect))
        .timeout_send_body(Some(connect))
        .timeout_recv_response(Some(read))
        .timeout_per_read(Some(read))
        .max_idle_connections(0)
        .build()
        .new_agent()
}

/// Send one POST on a helper thread; the calling thread checks `cancel` and the overall `timeout`.
fn send(url: &str, headers: Vec<(String, String)>, body: Vec<u8>, connect: Duration, timeout: Duration, id: Option<Value>, cancel: &dyn Fn() -> bool) -> Result<Answer, McpError> {
    let agent = agent(url, connect, timeout);
    let (tx, rx) = channel();
    let a = agent.clone();
    let url2 = url.to_string();
    let h2 = headers.clone();
    std::thread::Builder::new()
        .name("folio-mcp-http".into())
        .spawn(move || {
            let r = exchange(&a, &url2, &h2, body, id.as_ref());
            let _ = tx.send(r);
        })
        .map_err(|_| McpError::new(ErrorKind::Transport, "No se pudo preparar la conexión."))?;
    let until = Instant::now() + timeout;
    loop {
        match rx.recv_timeout(Duration::from_millis(30)) {
            Ok(r) => return r,
            Err(RecvTimeoutError::Timeout) => {
                if cancel() {
                    agent.shutdown();
                    return Err(McpError::cancelled());
                }
                if Instant::now() > until {
                    agent.shutdown();
                    return Err(McpError::timeout());
                }
            }
            Err(RecvTimeoutError::Disconnected) => return Err(McpError::new(ErrorKind::Transport, "Se perdió la conexión con el servidor MCP.")),
        }
    }
}

fn exchange(agent: &ureq::Agent, url: &str, headers: &[(String, String)], body: Vec<u8>, id: Option<&Value>) -> Result<Answer, McpError> {
    let mut req = agent.post(url);
    for (k, v) in headers {
        req = req.header(k.as_str(), v.as_str());
    }
    let resp = req.send(body).map_err(|e| match e {
        ureq::Error::Timeout(_) => McpError::timeout(),
        _ => McpError::new(ErrorKind::Transport, "No se pudo conectar con el servidor MCP. Comprueba la dirección y la red."),
    })?;
    let status = resp.status().as_u16();
    let header = |n: &str| resp.headers().get(n).and_then(|v| v.to_str().ok()).map(str::to_string);
    let session = header("mcp-session-id");
    let ctype = header("content-type").unwrap_or_default().to_ascii_lowercase();
    let www = header("www-authenticate");
    if status == 202 {
        return Ok(Answer { body: None, session });
    }
    if !(200..300).contains(&status) {
        let text = resp.into_body().with_config().limit(64 * 1024).lossy_utf8(true).read_to_string().unwrap_or_default();
        return Err(http_error(status, &text, www.as_deref()));
    }
    if ctype.starts_with("text/event-stream") {
        let reader = BufReader::new(resp.into_body().into_reader());
        let v = read_sse(reader, id, &|reply: Value| {
            // the answer to a server request goes in its own POST (legacy servers only send these)
            let mut req = agent.post(url);
            for (k, v) in headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("mcp-method") && !k.eq_ignore_ascii_case("mcp-name")) {
                req = req.header(k.as_str(), v.as_str());
            }
            let _ = req.send(reply.to_string().into_bytes());
        })?;
        return Ok(Answer { body: Some(v), session });
    }
    let bytes = resp.into_body().with_config().limit(MAX_BODY).read_to_vec().map_err(|_| McpError::new(ErrorKind::Transport, "La respuesta del servidor MCP es demasiado grande o se cortó."))?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| McpError::protocol("JSON no válido"))?;
    Ok(Answer { body: Some(v), session })
}

/// An HTTP error with its JSON-RPC body and challenge.
fn http_error(status: u16, body: &str, www: Option<&str>) -> McpError {
    let rpc = serde_json::from_str::<Value>(body).ok().and_then(|v| v.get("error").cloned());
    let mut e = match status {
        401 => McpError::new(ErrorKind::Auth, "El servidor MCP pide iniciar sesión."),
        403 => McpError::new(ErrorKind::Auth, "El servidor MCP no da permiso para esto con la sesión actual."),
        404 => McpError::new(ErrorKind::Transport, "El servidor MCP no reconoce esa dirección (404)."),
        405 => McpError::new(ErrorKind::Unsupported, "El servidor no acepta peticiones MCP en esa dirección (405)."),
        429 => McpError::new(ErrorKind::Transport, "El servidor MCP pide esperar un poco (429)."),
        s if s >= 500 => McpError::new(ErrorKind::Transport, format!("El servidor MCP falló (HTTP {s}).")),
        s => match rpc.as_ref() {
            Some(r) => super::rpc_error(r),
            None => McpError::new(ErrorKind::Protocol, format!("El servidor MCP rechazó la petición (HTTP {s}).")),
        },
    };
    if status == 403 && !www.is_some_and(|w| w.contains("insufficient_scope")) && rpc.is_some() {
        // a 403 that is not about OAuth scope (e.g. a JSON-RPC «not allowed»): its own message
        e = super::rpc_error(rpc.as_ref().unwrap());
        e.kind = ErrorKind::Auth;
    }
    e.status = Some(status);
    e.rpc = rpc;
    e.challenge = www.and_then(Challenge::parse);
    e
}

/// Read an SSE response until the JSON-RPC response with `id` (or any response, when `id` is `None`).
fn read_sse<R: Read>(mut reader: BufReader<R>, id: Option<&Value>, answer: &dyn Fn(Value)) -> Result<Value, McpError> {
    let mut data = String::new();
    let mut line = String::new();
    let mut total: u64 = 0;
    loop {
        line.clear();
        let n = reader.read_line(&mut line).map_err(|e| match e.kind() {
            std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => McpError::timeout(),
            _ => McpError::new(ErrorKind::Transport, "Se cortó la respuesta del servidor MCP."),
        })?;
        total += n as u64;
        if total > MAX_BODY {
            return Err(McpError::new(ErrorKind::Transport, "La respuesta del servidor MCP es demasiado grande."));
        }
        let eof = n == 0;
        let l = line.trim_end_matches(['\n', '\r']);
        if !eof && !l.is_empty() {
            if let Some(v) = l.strip_prefix("data:") {
                data.push_str(v.strip_prefix(' ').unwrap_or(v));
                data.push('\n');
            }
            // `event:`, `id:`, `retry:` and comments: nothing to do
            continue;
        }
        if !data.is_empty() {
            let ev = std::mem::take(&mut data);
            if let Ok(m) = serde_json::from_str::<Value>(ev.trim_end()) {
                let is_response = m.get("method").is_none() && (m.get("result").is_some() || m.get("error").is_some());
                if is_response && (id.is_none() || m.get("id") == id) {
                    return Ok(m);
                }
                if let (Some(rid), Some(meth)) = (m.get("id"), m.get("method").and_then(Value::as_str)) {
                    let reply = if meth == "ping" {
                        json!({ "jsonrpc": "2.0", "id": rid, "result": {} })
                    } else {
                        json!({ "jsonrpc": "2.0", "id": rid, "error": { "code": -32601, "message": "Method not found" } })
                    };
                    answer(reply);
                }
            }
        }
        if eof {
            return Err(McpError::new(ErrorKind::Transport, "El servidor MCP cerró la respuesta sin terminarla."));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_skips_notifications_and_finds_the_response() {
        let s = ": keep-alive\n\nevent: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\",\"params\":{}}\n\n\
data: {\"jsonrpc\":\"2.0\",\n\
data: \"id\":7,\"result\":{\"ok\":true}}\n\n";
        let v = read_sse(BufReader::new(s.as_bytes()), Some(&json!(7)), &|_| {}).unwrap();
        assert_eq!(v["result"]["ok"], true);
        let cut = "data: {\"jsonrpc\":\"2.0\",\"method\":\"x\"}\n\n";
        assert_eq!(read_sse(BufReader::new(cut.as_bytes()), Some(&json!(1)), &|_| {}).unwrap_err().kind, ErrorKind::Transport);
    }

    #[test]
    fn http_errors_keep_the_challenge() {
        let e = http_error(401, "", Some(r#"Bearer resource_metadata="https://x/.well-known/oauth-protected-resource", scope="read""#));
        assert_eq!(e.kind, ErrorKind::Auth);
        let c = e.challenge.unwrap();
        assert_eq!(c.resource_metadata.as_deref(), Some("https://x/.well-known/oauth-protected-resource"));
        assert_eq!(c.scope.as_deref(), Some("read"));
        let e = http_error(400, r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32022,"message":"Unsupported protocol version","data":{"supported":["2099-01-01"]}}}"#, None);
        assert_eq!(e.kind, ErrorKind::Rpc(-32022));
        assert_eq!(e.status, Some(400));
    }
}
