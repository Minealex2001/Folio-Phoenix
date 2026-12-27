//! Listener, connection threads and the HTTP-level checks (Host, Origin, token, method, media type,
//! size). The JSON-RPC part is in `protocol.rs`.

use std::collections::HashMap;
use std::io::{BufReader, ErrorKind, Read as _};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use web_time::{Duration, Instant};

use serde_json::json;

use crate::http::{self, BodyError, Head, HeadError, Response};
use crate::protocol::{self, Sessions};
use crate::{ERR_UNAUTHORIZED, McpConfig, McpHost, RequestEvent, StartError};

/// Simultaneous connections; more get 503 and are closed.
const MAX_CONNECTIONS: usize = 32;
/// How long a connection may sit idle between requests, or stall while sending one.
const READ_TIMEOUT: Duration = Duration::from_secs(60);
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) struct Shared {
    /// `/mcp` is answered here (otherwise only the pages other apps send).
    mcp: bool,
    pub config: McpConfig,
    pub host: Arc<dyn McpHost>,
    pub port: u16,
    pub sessions: Sessions,
    /// One mutex per client name: concurrent first requests of a new client ask the user once.
    pub approval_gates: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    stopping: AtomicBool,
    conns: Mutex<HashMap<u64, TcpStream>>,
    next_conn: AtomicU64,
    active: AtomicUsize,
}

/// The running server. Dropping it stops it.
pub struct McpServer {
    shared: Arc<Shared>,
    addr: SocketAddr,
    accept: Option<JoinHandle<()>>,
}

impl McpServer {
    /// Binds `127.0.0.1:<config.port>` and starts serving on background threads.
    pub fn start(config: McpConfig, host: Arc<dyn McpHost>) -> Result<McpServer, StartError> {
        if config.token.len() < 32 || !config.token.bytes().all(|b| b.is_ascii_graphic()) {
            folio_log::warn("mcp: server did not start: invalid access key", &[("length", config.token.len().into())]);
            return Err(StartError::InvalidToken);
        }
        Self::run(config, host, true)
    }

    /// Only for the pages other apps send (`bridge`), at its fixed port: `/mcp` is not there.
    pub fn start_bridge() -> Result<McpServer, StartError> {
        Self::run(McpConfig::new(""), Arc::new(crate::bridge::Nobody), false)
    }

    fn run(config: McpConfig, host: Arc<dyn McpHost>, mcp: bool) -> Result<McpServer, StartError> {
        let want = SocketAddrV4::new(Ipv4Addr::LOCALHOST, config.port);
        let listener = TcpListener::bind(want).map_err(|e| {
            folio_log::warn("mcp: server could not open its port", &[("port", config.port.into()), ("io_error", folio_log::text(format!("{:?}: {e}", e.kind())))]);
            match e.kind() {
                ErrorKind::AddrInUse => StartError::PortInUse(config.port),
                // Windows: WSAEACCES for ports in an excluded range (Hyper-V, WinNAT); Unix: privileged ports.
                ErrorKind::PermissionDenied => StartError::PortNotAllowed(config.port),
                _ => StartError::Io(e),
            }
        })?;
        let addr = listener.local_addr().map_err(StartError::Io)?;
        let shared = Arc::new(Shared {
            mcp,
            config,
            host,
            port: addr.port(),
            sessions: Sessions::default(),
            approval_gates: Mutex::new(HashMap::new()),
            stopping: AtomicBool::new(false),
            conns: Mutex::new(HashMap::new()),
            next_conn: AtomicU64::new(1),
            active: AtomicUsize::new(0),
        });
        let s = shared.clone();
        let accept = std::thread::Builder::new()
            .name("folio-mcp-accept".into())
            .spawn(move || accept_loop(listener, s))
            .map_err(StartError::Io)?;
        folio_log::info(
            "mcp: Folio server running",
            &[
                ("transport", "http on loopback".into()),
                ("address", folio_log::text(addr.to_string())),
                ("port_requested", want.port().into()),
                ("allowed_origins", shared.config.allowed_origins.len().into()),
                ("modern_versions", folio_log::text(crate::MODERN_VERSIONS.join(","))),
                ("old_versions", folio_log::text(crate::LEGACY_VERSIONS.join(","))),
            ],
        );
        Ok(McpServer { shared, addr, accept: Some(accept) })
    }

    /// The address actually bound (useful with port 0).
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// `http://127.0.0.1:<port>/mcp`, for the client configuration snippets.
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.addr.port())
    }

    /// Ends the legacy sessions of a client (call it when the user revokes the client): its next
    /// request gets 404, it must `initialize` again and is asked for approval again.
    pub fn forget_client(&self, name: &str) {
        self.shared.sessions.remove_client(name);
    }

    /// Stops accepting, closes open connections and frees the port. Requests already inside a host
    /// call finish on their own thread; their answers are discarded. Idempotent.
    pub fn stop(&mut self) {
        let Some(handle) = self.accept.take() else { return };
        folio_log::info("mcp: Folio server stopping", &[("address", folio_log::text(self.addr.to_string())), ("open_connections", self.shared.active.load(Ordering::SeqCst).into())]);
        self.shared.stopping.store(true, Ordering::SeqCst);
        // Wake the blocking accept with a throwaway connection.
        let woke = TcpStream::connect_timeout(&self.addr, Duration::from_secs(1)).is_ok();
        if woke {
            let _ = handle.join();
        }
        for (_, c) in self.shared.conns.lock().unwrap().drain() {
            let _ = c.shutdown(Shutdown::Both);
        }
        self.shared.sessions.clear();
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn accept_loop(listener: TcpListener, shared: Arc<Shared>) {
    for stream in listener.incoming() {
        if shared.stopping.load(Ordering::SeqCst) {
            break;
        }
        let mut stream = match stream {
            Ok(s) => s,
            Err(e) => {
                folio_log::warn("mcp: error accepting a connection", &[("io_error", folio_log::text(format!("{:?}: {e}", e.kind())))]);
                continue;
            }
        };
        let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
        let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
        let _ = stream.set_nodelay(true);
        if shared.active.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
            folio_log::warn("mcp: too many connections, one rejected (503)", &[("limit", MAX_CONNECTIONS.into())]);
            let _ = http::write_response(&mut stream, &Response::empty(503).closing());
            continue;
        }
        let id = shared.next_conn.fetch_add(1, Ordering::SeqCst);
        if let Ok(clone) = stream.try_clone() {
            shared.conns.lock().unwrap().insert(id, clone);
        }
        shared.active.fetch_add(1, Ordering::SeqCst);
        let s = shared.clone();
        let spawned = std::thread::Builder::new().name("folio-mcp-conn".into()).spawn(move || {
            serve_connection(stream, &s);
            s.conns.lock().unwrap().remove(&id);
            s.active.fetch_sub(1, Ordering::SeqCst);
        });
        if let Err(e) = &spawned {
            folio_log::error("mcp: could not spawn a connection thread", &[("io_error", folio_log::err(e))]);
            shared.conns.lock().unwrap().remove(&id);
            shared.active.fetch_sub(1, Ordering::SeqCst);
        }
    }
    // `listener` drops here: the port is free.
}

fn serve_connection(stream: TcpStream, shared: &Shared) {
    let Ok(mut writer) = stream.try_clone() else { return };
    let mut reader = BufReader::new(stream);
    loop {
        if shared.stopping.load(Ordering::SeqCst) {
            return;
        }
        let head = match http::read_head(&mut reader) {
            Ok(h) => h,
            Err(HeadError::Closed) => return,
            Err(HeadError::TooLarge) => {
                folio_log::warn("mcp: request rejected", &[("status", 431u16.into()), ("reason", "header too large".into())]);
                let _ = http::write_response(&mut writer, &Response::empty(431).closing());
                linger(&mut reader);
                return;
            }
            Err(HeadError::Malformed) => {
                folio_log::warn("mcp: request rejected", &[("status", 400u16.into()), ("reason", "malformed header".into())]);
                let _ = http::write_response(&mut writer, &Response::empty(400).closing());
                linger(&mut reader);
                return;
            }
        };
        let started = Instant::now();
        let (mut resp, method, tool) = handle(&head, &mut reader, &mut writer, shared);
        if !head.keep_alive() {
            resp.close = true;
        }
        if let Some(origin) = head.header("origin").filter(|o| origin_allowed(shared, o)) {
            resp = resp
                .with("Access-Control-Allow-Origin", origin)
                .with("Vary", "Origin")
                .with("Access-Control-Expose-Headers", "Mcp-Session-Id");
        }
        if resp.status >= 400 {
            // Which check refused it: the status and the method say it; the host or the origin are not secrets
            // of the user (they are what a client or a web page sent to a loopback port).
            folio_log::warn(
                "mcp: request rejected",
                &[
                    ("status", resp.status.into()),
                    ("http_method", folio_log::text(&head.method)),
                    ("path", folio_log::text(&head.path)),
                    ("rpc_method", folio_log::text(&method)),
                    ("has_origin", head.header("origin").is_some().into()),
                    ("origin_allowed", head.header("origin").map(|o| origin_allowed(shared, o)).into()),
                    ("has_key", head.header("authorization").is_some().into()),
                    ("ms", started.elapsed().into()),
                ],
            );
        }
        shared.host.on_request(&RequestEvent { method, tool, status: resp.status, elapsed: started.elapsed() });
        if http::write_response(&mut writer, &resp).is_err() {
            return;
        }
        if resp.close {
            linger(&mut reader);
            return;
        }
    }
}

/// Before closing: a request refused by its header still has its body on the way, and closing with something
/// unread resets the connection (on Windows the client then loses the answer). What is left is read and
/// thrown away, for a moment and up to a limit.
fn linger(reader: &mut BufReader<TcpStream>) {
    let _ = reader.get_ref().shutdown(Shutdown::Write);
    let _ = reader.get_ref().set_read_timeout(Some(Duration::from_millis(250)));
    let (until, mut left, mut buf) = (Instant::now() + Duration::from_secs(1), 1usize << 20, [0u8; 8192]);
    while left > 0 && Instant::now() < until {
        match reader.read(&mut buf) {
            Ok(n) if n > 0 => left = left.saturating_sub(n),
            _ => return,
        }
    }
}

fn rpc_error_no_id(code: i64, message: &str) -> serde_json::Value {
    json!({ "jsonrpc": "2.0", "error": { "code": code, "message": message } })
}

/// The whole HTTP exchange except writing: returns the response, the JSON-RPC method and the tool name.
fn handle(
    head: &Head,
    reader: &mut BufReader<TcpStream>,
    writer: &mut TcpStream,
    shared: &Shared,
) -> (Response, String, Option<String>) {
    let http_method = head.method.clone();
    let done = |r: Response| (r, http_method.clone(), None);

    // 1. DNS rebinding: Host must name our loopback address and port.
    match head.header("host") {
        None => return done(Response::json(400, &rpc_error_no_id(-32600, "Missing Host header")).closing()),
        Some(h) if !host_allowed(h, shared.port) => {
            return done(Response::json(403, &rpc_error_no_id(-32600, "Host not allowed")).closing());
        }
        _ => {}
    }
    // 2. Origin: absent for desktop clients; when present it must be allowed (spec: 403).
    if let Some(o) = head.header("origin")
        && !origin_allowed(shared, o)
    {
        return done(Response::json(403, &rpc_error_no_id(-32600, "Origin not allowed")).closing());
    }
    // 3. Endpoint.
    if head.path != "/mcp" {
        // The contract of the pages other apps send is only at its port, and never for a web page.
        if shared.port == crate::DEFAULT_PORT
            && head.header("origin").is_none()
            && let Some(b) = crate::bridge::current()
        {
            let max = crate::bridge::MAX_BODY;
            let body = match http::declared_length(head, max) {
                Ok(l) => {
                    if head.header("expect").is_some_and(|e| e.eq_ignore_ascii_case("100-continue")) && http::write_continue(writer).is_err() {
                        return done(Response::empty(400).closing());
                    }
                    http::read_body(reader, l, max)
                }
                Err(e) => Err(e),
            };
            let (status, v) = match body {
                Ok(body) => b.answer(&head.method, &head.path, &head.query, &|n| head.header(n), &body),
                Err(BodyError::TooLarge) => return done(Response::json(413, &crate::bridge::no("PAYLOAD_TOO_LARGE", "Payload exceeds the maximum allowed size.")).closing()),
                Err(_) => return done(Response::empty(400).closing()),
            };
            return done(Response::json(status, &v));
        }
        return done(Response::empty(404).closing());
    }
    if !shared.mcp {
        return done(Response::empty(404).closing());
    }
    // CORS preflight for an allowed browser origin (no token: browsers never send one in a preflight).
    if head.method == "OPTIONS" {
        let mut r = Response::empty(204).with("Allow", "POST, DELETE, OPTIONS");
        if head.header("origin").is_some() {
            r = r
                .with("Access-Control-Allow-Methods", "POST, DELETE")
                .with(
                    "Access-Control-Allow-Headers",
                    "Authorization, Content-Type, Accept, Mcp-Session-Id, MCP-Protocol-Version, Mcp-Method, Mcp-Name",
                )
                .with("Access-Control-Max-Age", "600");
        }
        return done(r);
    }
    // 4. Token, before anything else is revealed.
    if !token_ok(head.header("authorization"), &shared.config.token) {
        let r = Response::json(401, &rpc_error_no_id(ERR_UNAUTHORIZED, "Unauthorized: missing or invalid bearer token"))
            .with("WWW-Authenticate", "Bearer realm=\"folio\"");
        return done(drain_or_close(r, head, reader, shared));
    }
    match head.method.as_str() {
        "POST" => {}
        // No standalone SSE stream (2025-11-25 allows 405; 2026-07-28 removed GET).
        "GET" => return done(drain_or_close(Response::empty(405).with("Allow", "POST, DELETE"), head, reader, shared)),
        "DELETE" => {
            let r = match head.header("mcp-session-id") {
                None => Response::empty(400),
                Some(id) if shared.sessions.remove(id) => Response::empty(200),
                Some(_) => Response::empty(404),
            };
            return done(drain_or_close(r, head, reader, shared));
        }
        _ => return done(drain_or_close(Response::empty(405).with("Allow", "POST, DELETE"), head, reader, shared)),
    }
    // 5. Media types.
    let ct = head.header("content-type").unwrap_or("");
    if !ct.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/json") {
        return done(drain_or_close(Response::empty(415), head, reader, shared));
    }
    if let Some(accept) = head.header("accept") {
        let a = accept.to_ascii_lowercase();
        if !(a.contains("application/json") || a.contains("*/*") || a.contains("application/*")) {
            return done(drain_or_close(Response::empty(406), head, reader, shared));
        }
    }
    // 6. Body.
    let max = shared.config.max_body_bytes;
    let len = match http::declared_length(head, max) {
        Ok(l) => l,
        Err(BodyError::TooLarge) => return done(Response::empty(413).closing()),
        Err(_) => return done(Response::empty(400).closing()),
    };
    if head.header("expect").is_some_and(|e| e.eq_ignore_ascii_case("100-continue"))
        && http::write_continue(writer).is_err()
    {
        return done(Response::empty(400).closing());
    }
    let body = match http::read_body(reader, len, max) {
        Ok(b) => b,
        Err(BodyError::TooLarge) => return done(Response::empty(413).closing()),
        Err(BodyError::Malformed) => return done(Response::empty(400).closing()),
        Err(BodyError::Io) => return done(Response::empty(400).closing()),
    };
    let out = protocol::handle_post(shared, head, &body);
    let mut resp = match &out.body {
        Some(v) => Response::json(out.status, v),
        None => Response::empty(out.status),
    };
    if let Some(sid) = out.session_id {
        resp = resp.with("Mcp-Session-Id", sid);
    }
    (resp, out.method, out.tool)
}

/// After an early refusal the body is still on the wire: read it (if small) so the connection can be
/// reused, otherwise close.
fn drain_or_close(resp: Response, head: &Head, reader: &mut BufReader<TcpStream>, shared: &Shared) -> Response {
    match http::declared_length(head, shared.config.max_body_bytes) {
        Ok(Some(0)) => resp,
        Ok(Some(n)) if n <= 64 * 1024 => match http::read_body(reader, Some(n), n) {
            Ok(_) => resp,
            Err(_) => resp.closing(),
        },
        _ => resp.closing(),
    }
}

fn host_allowed(host: &str, port: u16) -> bool {
    let h = host.to_ascii_lowercase();
    h == format!("127.0.0.1:{port}") || h == format!("localhost:{port}")
}

fn normalize_origin(o: &str) -> String {
    o.trim().trim_end_matches('/').to_ascii_lowercase()
}

fn origin_allowed(shared: &Shared, origin: &str) -> bool {
    let o = normalize_origin(origin);
    shared.config.allowed_origins.iter().any(|a| normalize_origin(a) == o)
}

fn token_ok(header: Option<&str>, token: &str) -> bool {
    let Some(h) = header else { return false };
    let h = h.trim();
    let Some((scheme, rest)) = h.split_once(' ') else { return false };
    if !scheme.eq_ignore_ascii_case("bearer") {
        return false;
    }
    constant_time_eq(rest.trim().as_bytes(), token.as_bytes())
}

/// Compares without an early exit on the first different byte (the length is not secret: it is fixed).
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    std::hint::black_box(diff) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_check() {
        assert!(host_allowed("127.0.0.1:45831", 45831));
        assert!(host_allowed("LOCALHOST:45831", 45831));
        assert!(!host_allowed("127.0.0.1:1", 45831));
        assert!(!host_allowed("evil.example:45831", 45831));
        assert!(!host_allowed("127.0.0.1", 45831));
    }

    #[test]
    fn token_check() {
        let t = "a".repeat(64);
        assert!(token_ok(Some(&format!("Bearer {t}")), &t));
        assert!(token_ok(Some(&format!("bearer  {t}")), &t));
        assert!(!token_ok(Some(&format!("Basic {t}")), &t));
        assert!(!token_ok(Some("Bearer x"), &t));
        assert!(!token_ok(None, &t));
    }
}
