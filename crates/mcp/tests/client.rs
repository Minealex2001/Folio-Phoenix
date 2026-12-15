//! Integration tests of the MCP client: a stand-in stdio server (this same test binary, started again with
//! `FOLIO_MCP_STAND_IN` set), Folio's own `McpServer` over HTTP in both eras, and a stand-in HTTP server that answers
//! with SSE streams, keeps a legacy session and asks for OAuth (protected resource metadata, authorization server
//! metadata, dynamic registration, PKCE, refresh token rotation).

use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use folio_mcp::client::oauth::{self, OAuthTokens, StoredAuth};
use folio_mcp::client::{ClientOptions, Content, Era, ErrorKind, HttpAuth, McpClient, ServerSpec};
use folio_mcp::{ClientInfo, McpConfig, McpHost, McpServer, ToolDescriptor, ToolResult};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

fn never() -> bool {
    false
}

// ------------------------------------------------------------------ the stand-in stdio server

const STAND_IN: &str = "FOLIO_MCP_STAND_IN";
const STAND_IN_LOG: &str = "FOLIO_MCP_STAND_IN_LOG";

/// Not a test: the stand-in stdio MCP server, when this binary is started with `FOLIO_MCP_STAND_IN=<mode>`.
/// Modes: `legacy` (answers `server/discover` with -32601), `modern`, `mute` (legacy that never answers discover).
#[test]
fn stand_in_stdio_server() {
    let Ok(mode) = std::env::var(STAND_IN) else { return };
    let log = std::env::var(STAND_IN_LOG).ok();
    let note = |s: &str| {
        if let Some(p) = &log {
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(p).unwrap();
            writeln!(f, "{s}").unwrap();
        }
    };
    let mut out = std::io::stdout();
    let mut send = |v: Value| {
        let mut l = v.to_string();
        l.push('\n');
        out.write_all(l.as_bytes()).unwrap();
        out.flush().unwrap();
    };
    send(json!("a banner line that is not JSON-RPC")); // noise must be skipped
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    while let Some(Ok(line)) = lines.next() {
        let Ok(m) = serde_json::from_str::<Value>(&line) else { continue };
        let id = m.get("id").cloned();
        let method = m["method"].as_str().unwrap_or("").to_string();
        note(&format!("got {method}"));
        let Some(id) = id else { continue };
        let modern = mode == "modern";
        if modern && method != "server/discover" && m.pointer("/params/_meta/io.modelcontextprotocol~1protocolVersion").is_none() {
            send(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32602, "message": "no _meta" } }));
            continue;
        }
        let result = match method.as_str() {
            "server/discover" if modern => json!({ "supportedVersions": ["2026-07-28"], "capabilities": { "tools": {} },
                "_meta": { "io.modelcontextprotocol/serverInfo": { "name": "stand-in", "version": "1" } } }),
            "server/discover" if mode == "mute" => continue,
            "server/discover" => {
                send(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "Method not found" } }));
                continue;
            }
            "initialize" => json!({ "protocolVersion": "2025-06-18", "capabilities": { "tools": {} }, "serverInfo": { "name": "stand-in", "version": "1" }, "instructions": "hola" }),
            "tools/list" => {
                // two pages; the server also pings the client in between
                send(json!({ "jsonrpc": "2.0", "id": "srv-1", "method": "ping" }));
                if m.pointer("/params/cursor").is_none() {
                    json!({ "tools": [{ "name": "echo", "description": "Echo", "inputSchema": { "type": "object", "properties": { "q": { "type": "string" } } }, "annotations": { "readOnlyHint": true } }], "nextCursor": "p2" })
                } else {
                    json!({ "tools": [{ "name": "picture", "inputSchema": { "type": "object" } }, { "name": "slow", "inputSchema": { "type": "object" } }] })
                }
            }
            "tools/call" => match m.pointer("/params/name").and_then(Value::as_str) {
                Some("echo") => json!({ "content": [{ "type": "text", "text": format!("eco: {}", m.pointer("/params/arguments/q").and_then(Value::as_str).unwrap_or("")) }] }),
                Some("picture") => json!({ "content": [{ "type": "text", "text": "una imagen:" }, { "type": "image", "data": "AAAA", "mimeType": "image/png" }], "isError": false }),
                Some("slow") => {
                    // wait for the cancellation; never answer
                    while let Some(Ok(l)) = lines.next() {
                        if l.contains("notifications/cancelled") {
                            note("cancelled");
                            break;
                        }
                    }
                    continue;
                }
                _ => json!({ "content": [{ "type": "text", "text": "no existe" }], "isError": true }),
            },
            _ => {
                send(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "Method not found" } }));
                continue;
            }
        };
        send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }
    std::process::exit(0);
}

fn stdio_spec(mode: &str, log: Option<&std::path::Path>) -> ServerSpec {
    let exe = std::env::current_exe().unwrap();
    let mut env = vec![(STAND_IN.to_string(), Zeroizing::new(mode.to_string()))];
    if let Some(l) = log {
        env.push((STAND_IN_LOG.to_string(), Zeroizing::new(l.display().to_string())));
    }
    ServerSpec::Stdio {
        command: exe.display().to_string(),
        args: ["stand_in_stdio_server", "--exact", "--nocapture", "--test-threads", "1", "-q"].iter().map(|s| s.to_string()).collect(),
        env,
        cwd: None,
    }
}

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("folio-mcp-client-{}-{name}", std::process::id()));
    let _ = std::fs::remove_file(&d);
    d
}

#[test]
fn stdio_legacy_server_lists_and_calls() {
    let c = McpClient::connect(stdio_spec("legacy", None), ClientOptions::default(), &never).expect("connects");
    assert_eq!(c.era(), Era::Legacy);
    assert_eq!(c.version(), "2025-06-18");
    assert_eq!(c.server_info().name, "stand-in");
    let tools = c.list_tools(&never).unwrap();
    assert_eq!(tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["echo", "picture", "slow"]);
    assert!(tools[0].read_only_hint());
    let r = c.call_tool("echo", json!({ "q": "hola" }), &never).unwrap();
    assert!(!r.is_error);
    assert_eq!(r.to_text(1000), "eco: hola");
    let r = c.call_tool("picture", json!({}), &never).unwrap();
    assert!(matches!(r.content[1], Content::Image(_)));
    assert!(r.to_text(1000).contains("(imagen no incluida"), "{}", r.to_text(1000));
    let r = c.call_tool("nope", json!({}), &never).unwrap();
    assert!(r.is_error);
}

#[test]
fn stdio_modern_server_uses_meta() {
    let c = McpClient::connect(stdio_spec("modern", None), ClientOptions::default(), &never).expect("connects");
    assert_eq!(c.era(), Era::Modern);
    assert_eq!(c.version(), "2026-07-28");
    assert_eq!(c.list_tools(&never).unwrap().len(), 3);
    assert_eq!(c.call_tool("echo", json!({ "q": "x" }), &never).unwrap().to_text(100), "eco: x");
}

#[test]
fn stdio_server_that_ignores_discover_falls_back_to_initialize() {
    let opts = ClientOptions { probe_timeout: Duration::from_millis(400), ..Default::default() };
    let t = Instant::now();
    let c = McpClient::connect(stdio_spec("mute", None), opts, &never).expect("connects");
    assert_eq!(c.era(), Era::Legacy);
    assert!(t.elapsed() < Duration::from_secs(10));
    // the hint skips the probe next time
    let opts = ClientOptions { era_hint: Some(Era::Legacy), probe_timeout: Duration::from_secs(30), ..Default::default() };
    let t = Instant::now();
    let c = McpClient::connect(stdio_spec("mute", None), opts, &never).expect("connects");
    assert_eq!(c.era(), Era::Legacy);
    assert!(t.elapsed() < Duration::from_secs(5));
}

#[test]
fn stdio_cancellation_notifies_the_server() {
    let log = scratch("cancel.log");
    let c = McpClient::connect(stdio_spec("legacy", Some(&log)), ClientOptions::default(), &never).unwrap();
    let start = Instant::now();
    let stop = move || start.elapsed() > Duration::from_millis(300);
    let e = c.call_tool("slow", json!({}), &stop).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Cancelled);
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until && !std::fs::read_to_string(&log).unwrap_or_default().contains("cancelled") {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(std::fs::read_to_string(&log).unwrap().contains("cancelled"));
    let _ = std::fs::remove_file(&log);
}

#[test]
fn stdio_timeout_and_missing_program() {
    let opts = ClientOptions { timeout: Duration::from_millis(300), ..Default::default() };
    let c = McpClient::connect(stdio_spec("legacy", None), opts, &never).unwrap();
    assert_eq!(c.call_tool("slow", json!({}), &never).unwrap_err().kind, ErrorKind::Timeout);
    let spec = ServerSpec::Stdio { command: "folio-no-such-program-xyz".into(), args: vec![], env: vec![], cwd: None };
    assert_eq!(McpClient::connect(spec, ClientOptions::default(), &never).unwrap_err().kind, ErrorKind::Spawn);
}

// ------------------------------------------------------------------ Folio's own server over HTTP

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[derive(Default)]
struct Host {
    hold: AtomicBool,
    entered: AtomicBool,
}

impl McpHost for Host {
    fn approve_client(&self, _: &ClientInfo) -> bool {
        true
    }
    fn list_tools(&self, _: &ClientInfo) -> Vec<ToolDescriptor> {
        ["echo", "slow"]
            .iter()
            .map(|n| ToolDescriptor {
                name: n.to_string(),
                title: None,
                description: format!("The {n} tool"),
                input_schema: json!({ "type": "object", "properties": { "q": { "type": "string" } } }),
                annotations: None,
            })
            .collect()
    }
    fn call_tool(&self, _: &ClientInfo, name: &str, args: Value) -> ToolResult {
        if name == "slow" {
            self.entered.store(true, Ordering::SeqCst);
            let t = Instant::now();
            while self.hold.load(Ordering::SeqCst) && t.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(10));
            }
            return ToolResult::ok("done");
        }
        ToolResult::ok(format!("eco: {}", args["q"].as_str().unwrap_or("")))
    }
}

fn folio_server(host: Arc<Host>) -> McpServer {
    let mut cfg = McpConfig::new(TOKEN);
    cfg.port = 0;
    McpServer::start(cfg, host).unwrap()
}

fn bearer() -> HttpAuth {
    HttpAuth::Header { name: "Authorization".into(), value: Zeroizing::new(format!("Bearer {TOKEN}")) }
}

#[test]
fn http_against_folio_server_both_eras() {
    let host = Arc::new(Host::default());
    let srv = folio_server(host.clone());
    let url = format!("http://127.0.0.1:{}/mcp", srv.local_addr().port());
    for hint in [None, Some(Era::Legacy)] {
        let opts = ClientOptions { era_hint: hint, ..Default::default() };
        let c = McpClient::connect(ServerSpec::Http { url: url.clone(), auth: bearer() }, opts, &never).expect("connects");
        assert_eq!(c.era(), hint.unwrap_or(Era::Modern), "hint {hint:?}");
        let tools = c.list_tools(&never).unwrap();
        assert_eq!(tools.len(), 2);
        assert_eq!(c.call_tool("echo", json!({ "q": "hola" }), &never).unwrap().to_text(100), "eco: hola");
    }
    // wrong token: an authorisation error, never a fallback
    let bad = HttpAuth::Header { name: "Authorization".into(), value: Zeroizing::new("Bearer nope".into()) };
    let e = McpClient::connect(ServerSpec::Http { url: url.clone(), auth: bad }, ClientOptions::default(), &never).err().unwrap();
    assert_eq!(e.kind, ErrorKind::Auth);
    // cancellation closes the request
    host.hold.store(true, Ordering::SeqCst);
    let c = McpClient::connect(ServerSpec::Http { url, auth: bearer() }, ClientOptions::default(), &never).unwrap();
    let h = host.clone();
    let stop = move || h.entered.load(Ordering::SeqCst);
    let t = Instant::now();
    assert_eq!(c.call_tool("slow", json!({}), &stop).unwrap_err().kind, ErrorKind::Cancelled);
    assert!(t.elapsed() < Duration::from_secs(5));
    host.hold.store(false, Ordering::SeqCst);
}

// ------------------------------------------------------------------ a stand-in HTTP server: SSE, legacy session, OAuth

struct Req {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: String,
}

struct Resp {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

fn resp(status: u16, ctype: &str, body: impl Into<String>) -> Resp {
    Resp { status, headers: vec![("Content-Type".into(), ctype.into())], body: body.into() }
}

fn query(q: &str) -> HashMap<String, String> {
    let dec = |s: &str| {
        let s = s.replace('+', " ");
        let b = s.as_bytes();
        let mut o = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' && i + 2 < b.len() {
                o.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
                i += 3;
            } else {
                o.push(b[i]);
                i += 1;
            }
        }
        String::from_utf8(o).unwrap()
    };
    q.split('&').filter(|p| !p.is_empty()).map(|p| p.split_once('=').unwrap_or((p, ""))).map(|(k, v)| (dec(k), dec(v))).collect()
}

fn read_req(s: &mut TcpStream) -> Option<Req> {
    let mut buf = Vec::new();
    let mut b = [0u8; 4096];
    let head_end = loop {
        let n = s.read(&mut b).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&b[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let first: Vec<&str> = lines.next()?.split(' ').collect();
    let headers: HashMap<String, String> = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
    let len: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    while buf.len() < head_end + len {
        let n = s.read(&mut b).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&b[..n]);
    }
    let (path, q) = first.get(1)?.split_once('?').unwrap_or((first[1], ""));
    Some(Req { method: first[0].into(), path: path.into(), query: query(q), headers, body: String::from_utf8_lossy(&buf[head_end..]).into_owned() })
}

fn serve(handler: impl Fn(Req) -> Resp + Send + Sync + 'static) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let handler = Arc::new(handler);
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let h = handler.clone();
            std::thread::spawn(move || {
                let Some(r) = read_req(&mut s) else { return };
                let out = h(r);
                let mut head = format!("HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n", out.status, out.body.len());
                for (k, v) in &out.headers {
                    head.push_str(&format!("{k}: {v}\r\n"));
                }
                head.push_str("\r\n");
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(out.body.as_bytes());
            });
        }
    });
    port
}

#[derive(Default)]
struct Auth {
    clients: Mutex<Vec<String>>,
    codes: Mutex<HashMap<String, (String, String)>>, // code -> (challenge, resource)
    access: Mutex<Vec<String>>,
    refresh: Mutex<String>,
    refreshes: AtomicUsize,
    sessions: Mutex<Vec<String>>,
    seen_sse: AtomicUsize,
    calls_with_token: AtomicUsize,
}

fn sse(v: Value) -> Resp {
    // a progress notification first, then the answer, as SDK servers do
    let body = format!(
        "event: message\ndata: {}\n\n: comment\n\nevent: message\ndata: {}\n\n",
        json!({ "jsonrpc": "2.0", "method": "notifications/message", "params": { "level": "info", "data": "x" } }),
        v
    );
    resp(200, "text/event-stream", body)
}

fn stand_in_oauth_server(a: Arc<Auth>) -> String {
    let port_cell = Arc::new(Mutex::new(0u16));
    let pc = port_cell.clone();
    let port = serve(move |r| {
        let port = *pc.lock().unwrap();
        let origin = format!("http://127.0.0.1:{port}");
        let unauthorised = || {
            let mut x = resp(401, "application/json", "{}");
            x.headers.push(("WWW-Authenticate".into(), format!("Bearer resource_metadata=\"{origin}/.well-known/oauth-protected-resource/mcp\", scope=\"tools\"")));
            x
        };
        match (r.method.as_str(), r.path.as_str()) {
            ("GET", "/.well-known/oauth-protected-resource/mcp") => {
                resp(200, "application/json", json!({ "resource": format!("{origin}/mcp"), "authorization_servers": [origin], "scopes_supported": ["tools"] }).to_string())
            }
            ("GET", "/.well-known/oauth-authorization-server") => resp(
                200,
                "application/json",
                json!({
                    "issuer": origin,
                    "authorization_endpoint": format!("{origin}/authorize"),
                    "token_endpoint": format!("{origin}/token"),
                    "registration_endpoint": format!("{origin}/register"),
                    "code_challenge_methods_supported": ["S256"],
                    "scopes_supported": ["tools", "offline_access"],
                    "authorization_response_iss_parameter_supported": true,
                })
                .to_string(),
            ),
            ("POST", "/register") => {
                let v: Value = serde_json::from_str(&r.body).unwrap();
                assert_eq!(v["token_endpoint_auth_method"], "none");
                assert_eq!(v["application_type"], "native");
                assert!(v["redirect_uris"][0].as_str().unwrap().starts_with("http://127.0.0.1:"));
                let id = format!("client-{}", a.clients.lock().unwrap().len());
                a.clients.lock().unwrap().push(id.clone());
                resp(201, "application/json", json!({ "client_id": id }).to_string())
            }
            ("GET", "/authorize") => {
                let q = &r.query;
                assert_eq!(q["response_type"], "code");
                assert_eq!(q["code_challenge_method"], "S256");
                assert_eq!(q["resource"], format!("{origin}/mcp"));
                assert_eq!(q["scope"], "tools offline_access");
                assert!(a.clients.lock().unwrap().contains(&q["client_id"]));
                a.codes.lock().unwrap().insert("code-1".into(), (q["code_challenge"].clone(), q["resource"].clone()));
                let loc = format!("{}?code=code-1&state={}&iss={}", q["redirect_uri"], q["state"], origin.replace(':', "%3A").replace('/', "%2F"));
                Resp { status: 302, headers: vec![("Location".into(), loc)], body: String::new() }
            }
            ("POST", "/token") => {
                let q = query(&r.body);
                let (access, refresh) = match q["grant_type"].as_str() {
                    "authorization_code" => {
                        let (ch, res) = a.codes.lock().unwrap().remove(&q["code"]).expect("known code");
                        let mine = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(q["code_verifier"].as_bytes()));
                        assert_eq!(mine, ch, "PKCE");
                        assert_eq!(q["resource"], res);
                        ("at-1".to_string(), "rt-1".to_string())
                    }
                    "refresh_token" => {
                        if q["refresh_token"] != *a.refresh.lock().unwrap() {
                            return resp(400, "application/json", json!({ "error": "invalid_grant" }).to_string());
                        }
                        let n = a.refreshes.fetch_add(1, Ordering::SeqCst) + 2;
                        (format!("at-{n}"), format!("rt-{n}"))
                    }
                    _ => panic!("grant"),
                };
                a.access.lock().unwrap().push(access.clone());
                *a.refresh.lock().unwrap() = refresh.clone();
                resp(200, "application/json", json!({ "access_token": access, "token_type": "Bearer", "expires_in": 3600, "refresh_token": refresh }).to_string())
            }
            ("POST", "/mcp") => {
                let tok = r.headers.get("authorization").and_then(|h| h.strip_prefix("Bearer ")).unwrap_or("").to_string();
                let valid = a.access.lock().unwrap().last() == Some(&tok);
                if !valid {
                    return unauthorised();
                }
                let n = a.calls_with_token.fetch_add(1, Ordering::SeqCst);
                let m: Value = serde_json::from_str(&r.body).unwrap();
                let method = m["method"].as_str().unwrap_or("");
                let id = m["id"].clone();
                if method == "server/discover" {
                    // what the TypeScript SDK answers before initialize
                    return resp(400, "application/json", json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32000, "message": "Bad Request: Server not initialized" } }).to_string());
                }
                if method == "initialize" {
                    let sid = format!("sess-{n}");
                    a.sessions.lock().unwrap().push(sid.clone());
                    let mut x = resp(200, "application/json", json!({ "jsonrpc": "2.0", "id": id, "result": { "protocolVersion": "2025-11-25", "capabilities": { "tools": {} }, "serverInfo": { "name": "sse-stand-in", "version": "1" } } }).to_string());
                    x.headers.push(("Mcp-Session-Id".into(), sid));
                    return x;
                }
                let sid = r.headers.get("mcp-session-id").cloned().unwrap_or_default();
                if !a.sessions.lock().unwrap().contains(&sid) {
                    return resp(400, "application/json", "{}");
                }
                assert_eq!(r.headers.get("mcp-protocol-version").map(String::as_str), Some("2025-11-25"));
                if m.get("id").is_none() {
                    return resp(202, "application/json", "");
                }
                a.seen_sse.fetch_add(1, Ordering::SeqCst);
                match method {
                    "tools/list" => {
                        // the token "expires" after the list: the next call gets a 401 and must refresh
                        a.access.lock().unwrap().push("expired".into());
                        sse(json!({ "jsonrpc": "2.0", "id": id, "result": { "tools": [{ "name": "search_issues", "description": "Busca incidencias", "inputSchema": { "type": "object" } }] } }))
                    }
                    "tools/call" => sse(json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": "PROJ-1 abierta" }] } })),
                    _ => resp(200, "application/json", json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "no" } }).to_string()),
                }
            }
            _ => resp(404, "text/plain", "no"),
        }
    });
    *port_cell.lock().unwrap() = port;
    format!("http://127.0.0.1:{port}/mcp")
}

#[test]
fn http_oauth_sign_in_sse_and_refresh() {
    let a = Arc::new(Auth::default());
    let url = stand_in_oauth_server(a.clone());

    // without a token: an authorisation error that carries the challenge
    let e = McpClient::connect(ServerSpec::Http { url: url.clone(), auth: HttpAuth::None }, ClientOptions::default(), &never).err().unwrap();
    assert_eq!(e.kind, ErrorKind::Auth);
    assert!(e.challenge.as_ref().unwrap().resource_metadata.as_deref().unwrap().ends_with("/.well-known/oauth-protected-resource/mcp"));

    // the browser: follow the authorization redirect to Folio's loopback page
    let browser = |u: &str| {
        let u = u.to_string();
        std::thread::spawn(move || {
            let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
            let r = agent.get(&u).call().unwrap();
            let page = r.into_body().read_to_string().unwrap();
            assert!(page.contains("Sesión iniciada"), "{page}");
        });
    };
    let stored = oauth::sign_in(&url, e.challenge.as_ref(), "Folio", None, &browser, &never, Duration::from_secs(20)).expect("signs in");
    assert_eq!(stored.client.client_id, "client-0");
    assert_eq!(stored.access.as_deref().map(|s| s.as_str()), Some("at-1"));
    assert!(StoredAuth::from_json(&stored.to_json()).is_some());

    let saved: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let s2 = saved.clone();
    let tokens = OAuthTokens::new(Some(stored), move |s| *s2.lock().unwrap() = s.and_then(|s| s.refresh.as_ref().map(|r| r.to_string())));
    let c = McpClient::connect(ServerSpec::Http { url: url.clone(), auth: HttpAuth::Bearer(tokens.clone()) }, ClientOptions::default(), &never).expect("connects");
    assert_eq!(c.era(), Era::Legacy);
    assert_eq!(c.server_info().name, "sse-stand-in");
    let tools = c.list_tools(&never).unwrap();
    assert_eq!(tools[0].name, "search_issues");
    // 401 → refresh (rotated refresh token kept) → the same call again
    let r = c.call_tool("search_issues", json!({ "q": "abiertas" }), &never).unwrap();
    assert_eq!(r.to_text(100), "PROJ-1 abierta");
    assert_eq!(a.refreshes.load(Ordering::SeqCst), 1);
    assert_eq!(saved.lock().unwrap().as_deref(), Some("rt-2"));
    assert!(a.seen_sse.load(Ordering::SeqCst) >= 2);

    // a dead refresh token: the sign-in is forgotten and the client says so
    *a.refresh.lock().unwrap() = "other".into();
    a.access.lock().unwrap().push("expired-again".into());
    let e = c.call_tool("search_issues", json!({}), &never).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Auth);
    assert_eq!(*saved.lock().unwrap(), None);
}
