//! Integration tests: a real `McpServer` on a free port with a fake host, spoken to over HTTP.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use folio_mcp::{ClientInfo, McpConfig, McpHost, McpServer, StartError, ToolDescriptor, ToolResult};
use serde_json::{Value, json};

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[derive(Default)]
struct FakeHost {
    deny: Mutex<Vec<String>>,
    approvals: AtomicUsize,
    /// While true, the `slow` tool blocks.
    hold_slow: AtomicBool,
    slow_entered: AtomicBool,
    calls: Mutex<Vec<(String, String, Value)>>,
}

impl McpHost for FakeHost {
    fn approve_client(&self, client: &ClientInfo) -> bool {
        self.approvals.fetch_add(1, Ordering::SeqCst);
        !self.deny.lock().unwrap().contains(&client.name)
    }

    fn list_tools(&self, _client: &ClientInfo) -> Vec<ToolDescriptor> {
        let schema = json!({ "type": "object", "properties": { "q": { "type": "string" } } });
        ["echo", "fails", "slow"]
            .iter()
            .map(|n| ToolDescriptor {
                name: n.to_string(),
                title: Some(format!("Tool {n}")),
                description: format!("The {n} tool"),
                input_schema: schema.clone(),
                annotations: None,
            })
            .collect()
    }

    fn call_tool(&self, client: &ClientInfo, name: &str, args: Value) -> ToolResult {
        self.calls.lock().unwrap().push((client.name.clone(), name.to_string(), args.clone()));
        match name {
            "echo" => ToolResult::ok(args["q"].as_str().unwrap_or("").to_string()),
            "slow" => {
                self.slow_entered.store(true, Ordering::SeqCst);
                let start = Instant::now();
                while self.hold_slow.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(20) {
                    std::thread::sleep(Duration::from_millis(10));
                }
                ToolResult::ok("done")
            }
            _ => ToolResult::error("La libreta está bloqueada"),
        }
    }
}

fn start_with(host: Arc<FakeHost>, f: impl FnOnce(&mut McpConfig)) -> McpServer {
    let mut cfg = McpConfig::new(TOKEN);
    cfg.port = 0;
    cfg.max_body_bytes = 64 * 1024;
    cfg.allowed_origins = vec!["http://localhost:6274".into()];
    f(&mut cfg);
    McpServer::start(cfg, host).expect("server starts")
}

fn start(host: Arc<FakeHost>) -> McpServer {
    start_with(host, |_| {})
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).build().into()
}

struct Reply {
    status: u16,
    session: Option<String>,
    body: String,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|_| panic!("not JSON: {:?}", self.body))
    }
}

/// POST through ureq with the given extra headers.
fn post(srv: &McpServer, headers: &[(&str, &str)], body: &str) -> Reply {
    let mut req = agent()
        .post(&srv.url())
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let mut resp = req.send(body).expect("HTTP exchange");
    let status = resp.status().as_u16();
    let session = resp.headers().get("mcp-session-id").map(|v| v.to_str().unwrap().to_string());
    let body = resp.body_mut().read_to_string().unwrap_or_default();
    Reply { status, session, body }
}

const AUTH: (&str, &str) = ("Authorization", "Bearer 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef");

fn initialize(srv: &McpServer, version: &str, client: &str) -> Reply {
    let body = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": version, "capabilities": {}, "clientInfo": { "name": client, "version": "1.0" } }
    });
    post(srv, &[AUTH], &body.to_string())
}

/// A legacy session: initialize + notifications/initialized. Returns the session id.
fn session(srv: &McpServer, version: &str) -> String {
    let r = initialize(srv, version, "test-client");
    assert_eq!(r.status, 200, "{}", r.body);
    let sid = r.session.expect("session id");
    let n = post(srv, &[AUTH, ("Mcp-Session-Id", &sid), ("MCP-Protocol-Version", version)], r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    assert_eq!(n.status, 202);
    assert!(n.body.is_empty());
    sid
}

fn in_session(srv: &McpServer, sid: &str, body: Value) -> Reply {
    post(srv, &[AUTH, ("Mcp-Session-Id", sid), ("MCP-Protocol-Version", "2025-11-25")], &body.to_string())
}

/// Raw HTTP for what ureq would not send (bad Host, broken framing…). Returns (status, body).
fn raw(srv: &McpServer, request: &[u8]) -> (u16, String) {
    let mut s = TcpStream::connect(srv.local_addr()).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(request).unwrap();
    let mut buf = Vec::new();
    let _ = s.read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf).to_string();
    let status = text.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    let body = text.split_once("\r\n\r\n").map(|(_, b)| b.to_string()).unwrap_or_default();
    (status, body)
}

fn raw_post(srv: &McpServer, host: &str, extra: &str, body: &str) -> (u16, String) {
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n{body}",
        body.len()
    );
    raw(srv, req.as_bytes())
}

// ---------------------------------------------------------------------------------------------------

#[test]
fn initialize_negotiates_supported_and_unsupported_versions() {
    let srv = start(Arc::new(FakeHost::default()));
    for v in ["2025-11-25", "2025-06-18", "2025-03-26"] {
        let r = initialize(&srv, v, "c");
        assert_eq!(r.status, 200);
        let j = r.json();
        assert_eq!(j["id"], 1);
        assert_eq!(j["result"]["protocolVersion"], v);
        assert_eq!(j["result"]["serverInfo"]["name"], "folio");
        assert!(j["result"]["capabilities"]["tools"].is_object());
        assert!(r.session.is_some());
    }
    // Unknown (older or future) version: the server answers with its latest legacy version.
    for v in ["2024-11-05", "1999-01-01"] {
        let r = initialize(&srv, v, "c");
        assert_eq!(r.json()["result"]["protocolVersion"], "2025-11-25");
    }
    // Missing protocolVersion → invalid params.
    let r = post(&srv, &[AUTH], r#"{"jsonrpc":"2.0","id":7,"method":"initialize","params":{}}"#);
    assert_eq!(r.json()["error"]["code"], -32602);
}

#[test]
fn token_is_required() {
    let srv = start(Arc::new(FakeHost::default()));
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}"#;
    let missing = post(&srv, &[], body);
    assert_eq!(missing.status, 401);
    assert_eq!(missing.json()["error"]["code"], -32001);
    let wrong = post(&srv, &[("Authorization", "Bearer nope")], body);
    assert_eq!(wrong.status, 401);
    let wrong_scheme = post(&srv, &[("Authorization", &format!("Basic {TOKEN}"))], body);
    assert_eq!(wrong_scheme.status, 401);
}

#[test]
fn origin_and_host_are_checked() {
    let srv = start(Arc::new(FakeHost::default()));
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}"#;
    let bad = post(&srv, &[AUTH, ("Origin", "https://evil.example")], body);
    assert_eq!(bad.status, 403);
    assert!(bad.json().get("id").is_none());
    let ok = post(&srv, &[AUTH, ("Origin", "http://localhost:6274")], body);
    assert_eq!(ok.status, 200);

    let port = srv.local_addr().port();
    let (s, _) = raw_post(&srv, &format!("evil.example:{port}"), "", body);
    assert_eq!(s, 403, "DNS-rebinding Host");
    let (s, _) = raw_post(&srv, "127.0.0.1:1", "", body);
    assert_eq!(s, 403, "wrong port in Host");
    let (s, _) = raw_post(&srv, &format!("localhost:{port}"), "", body);
    assert_eq!(s, 200);
    let req = format!("POST /mcp HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    assert_eq!(raw(&srv, req.as_bytes()).0, 400, "missing Host");
}

#[test]
fn tools_list_and_call_in_a_legacy_session() {
    let host = Arc::new(FakeHost::default());
    let srv = start(host.clone());
    let sid = session(&srv, "2025-11-25");
    let ping = in_session(&srv, &sid, json!({"jsonrpc":"2.0","id":"p","method":"ping"}));
    assert_eq!(ping.json(), json!({"jsonrpc":"2.0","id":"p","result":{}}));

    let list = in_session(&srv, &sid, json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).json();
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 3);
    assert_eq!(tools[0]["name"], "echo");
    assert_eq!(tools[0]["title"], "Tool echo");
    assert_eq!(tools[0]["inputSchema"]["type"], "object");

    let ok = in_session(&srv, &sid, json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"echo","arguments":{"q":"hola"}}})).json();
    assert_eq!(ok["result"], json!({"content":[{"type":"text","text":"hola"}],"isError":false}));
    let calls = host.calls.lock().unwrap().clone();
    assert_eq!(calls[0], ("test-client".into(), "echo".into(), json!({"q":"hola"})));

    let err = in_session(&srv, &sid, json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"fails"}})).json();
    assert_eq!(err["result"]["isError"], true);
    assert_eq!(err["result"]["content"][0]["text"], "La libreta está bloqueada");

    let unknown_tool = in_session(&srv, &sid, json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"nope"}})).json();
    assert_eq!(unknown_tool["error"]["code"], -32602);

    // A session is required, and an unknown one is 404 (client must initialize again).
    let none = post(&srv, &[AUTH], r#"{"jsonrpc":"2.0","id":6,"method":"tools/list"}"#);
    assert_eq!(none.status, 400);
    let gone = in_session(&srv, "deadbeef", json!({"jsonrpc":"2.0","id":6,"method":"tools/list"}));
    assert_eq!(gone.status, 404);
    // Unsupported MCP-Protocol-Version header → 400.
    let bad_v = post(&srv, &[AUTH, ("Mcp-Session-Id", &sid), ("MCP-Protocol-Version", "1999-01-01")], r#"{"jsonrpc":"2.0","id":8,"method":"ping"}"#);
    assert_eq!(bad_v.status, 400);
}

#[test]
fn json_rpc_errors() {
    let srv = start(Arc::new(FakeHost::default()));
    let sid = session(&srv, "2025-11-25");
    let unknown = in_session(&srv, &sid, json!({"jsonrpc":"2.0","id":9,"method":"resources/list"}));
    assert_eq!(unknown.status, 200);
    assert_eq!(unknown.json()["error"]["code"], -32601);
    assert_eq!(unknown.json()["id"], 9);

    let parse = post(&srv, &[AUTH, ("Mcp-Session-Id", &sid)], "{not json");
    assert_eq!(parse.status, 400);
    assert_eq!(parse.json()["error"]["code"], -32700);

    let invalid = post(&srv, &[AUTH, ("Mcp-Session-Id", &sid)], r#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#);
    assert_eq!(invalid.json()["error"]["code"], -32600);

    // Batches are not allowed after 2025-03-26.
    let batch = in_session(&srv, &sid, json!([{"jsonrpc":"2.0","id":1,"method":"ping"}]));
    assert_eq!(batch.status, 400);
    assert_eq!(batch.json()["error"]["code"], -32600);
}

#[test]
fn notifications_get_202_without_body() {
    let srv = start(Arc::new(FakeHost::default()));
    let sid = session(&srv, "2025-06-18");
    let r = in_session(&srv, &sid, json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}));
    assert_eq!(r.status, 202);
    assert!(r.body.is_empty());
}

#[test]
fn batch_in_a_2025_03_26_session() {
    let srv = start(Arc::new(FakeHost::default()));
    let sid = session(&srv, "2025-03-26");
    let r = post(
        &srv,
        &[AUTH, ("Mcp-Session-Id", &sid)],
        &json!([
            {"jsonrpc":"2.0","id":1,"method":"ping"},
            {"jsonrpc":"2.0","method":"notifications/initialized"},
            {"jsonrpc":"2.0","id":2,"method":"tools/list"}
        ])
        .to_string(),
    );
    assert_eq!(r.status, 200);
    let arr = r.json();
    let arr = arr.as_array().unwrap();
    assert_eq!(arr.len(), 2);
    assert_eq!(arr[0]["id"], 1);
    // 2025-03-26 has no `title` on tools.
    assert!(arr[1]["result"]["tools"][0].get("title").is_none());
    let only_notes = post(&srv, &[AUTH, ("Mcp-Session-Id", &sid)], r#"[{"jsonrpc":"2.0","method":"notifications/initialized"}]"#);
    assert_eq!(only_notes.status, 202);
}

#[test]
fn client_denied_gets_an_error_and_no_session() {
    let host = Arc::new(FakeHost::default());
    host.deny.lock().unwrap().push("bad-client".into());
    let srv = start(host.clone());
    let r = initialize(&srv, "2025-11-25", "bad-client");
    assert!(r.session.is_none());
    let j = r.json();
    assert_eq!(j["error"]["code"], folio_mcp::ERR_CLIENT_DENIED);
    assert!(j["error"]["message"].as_str().unwrap().contains("bad-client"));
}

#[test]
fn forget_client_ends_its_sessions() {
    let srv = start(Arc::new(FakeHost::default()));
    let sid = session(&srv, "2025-11-25");
    srv.forget_client("test-client");
    let r = in_session(&srv, &sid, json!({"jsonrpc":"2.0","id":1,"method":"ping"}));
    assert_eq!(r.status, 404);
}

#[test]
fn delete_ends_a_session_and_get_is_405() {
    let srv = start(Arc::new(FakeHost::default()));
    let sid = session(&srv, "2025-11-25");
    let mut resp = agent()
        .delete(&srv.url())
        .header("Authorization", format!("Bearer {TOKEN}"))
        .header("Mcp-Session-Id", &sid)
        .call()
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let _ = resp.body_mut().read_to_string();
    assert_eq!(in_session(&srv, &sid, json!({"jsonrpc":"2.0","id":1,"method":"ping"})).status, 404);
    let get = agent().get(&srv.url()).header("Authorization", format!("Bearer {TOKEN}")).call().unwrap();
    assert_eq!(get.status().as_u16(), 405);
}

#[test]
fn slow_tool_call_does_not_block_other_requests() {
    let host = Arc::new(FakeHost::default());
    host.hold_slow.store(true, Ordering::SeqCst);
    let srv = Arc::new(start(host.clone()));
    let sid = session(&srv, "2025-11-25");
    let (srv2, sid2) = (srv.clone(), sid.clone());
    let slow = std::thread::spawn(move || {
        in_session(&srv2, &sid2, json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"slow"}})).json()
    });
    let t0 = Instant::now();
    while !host.slow_entered.load(Ordering::SeqCst) {
        assert!(t0.elapsed() < Duration::from_secs(10), "slow call never reached the host");
        std::thread::sleep(Duration::from_millis(5));
    }
    let t = Instant::now();
    let ping = in_session(&srv, &sid, json!({"jsonrpc":"2.0","id":2,"method":"ping"}));
    assert_eq!(ping.status, 200);
    assert!(t.elapsed() < Duration::from_secs(2), "ping waited for the slow call");
    assert!(!slow.is_finished(), "the slow call should still be running");
    host.hold_slow.store(false, Ordering::SeqCst);
    assert_eq!(slow.join().unwrap()["result"]["content"][0]["text"], "done");
}

#[test]
fn stop_frees_the_port_and_busy_port_is_an_error() {
    // Busy port → clear error, never another port.
    let blocker = TcpListener::bind("127.0.0.1:0").unwrap();
    let busy = blocker.local_addr().unwrap().port();
    let mut cfg = McpConfig::new(TOKEN);
    cfg.port = busy;
    match McpServer::start(cfg, Arc::new(FakeHost::default())) {
        Err(StartError::PortInUse(p)) => assert_eq!(p, busy),
        Err(e) => panic!("unexpected error: {e:?}"),
        Ok(_) => panic!("started on a busy port"),
    }
    drop(blocker);

    let mut srv = start(Arc::new(FakeHost::default()));
    let addr = srv.local_addr();
    let _sid = session(&srv, "2025-11-25");
    srv.stop();
    srv.stop(); // idempotent
    TcpListener::bind(addr).expect("port is free after stop");
    // And it can be started again on the same port.
    let srv2 = start_with(Arc::new(FakeHost::default()), |c| c.port = addr.port());
    assert_eq!(srv2.local_addr(), addr);
}

#[test]
fn short_token_is_refused() {
    let mut cfg = McpConfig::new("short");
    cfg.port = 0;
    assert!(matches!(McpServer::start(cfg, Arc::new(FakeHost::default())), Err(StartError::InvalidToken)));
}

#[test]
fn body_limits_and_framing() {
    let srv = start(Arc::new(FakeHost::default()));
    let host = format!("127.0.0.1:{}", srv.local_addr().port());
    // Declared too large: refused before reading.
    let big = "x".repeat(70 * 1024);
    let (s, _) = raw_post(&srv, &host, "", &big);
    assert_eq!(s, 413);
    // Chunked over the limit.
    let chunk = "y".repeat(40 * 1024);
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{chunk}\r\n{:x}\r\n{chunk}\r\n0\r\n\r\n",
        chunk.len(),
        chunk.len()
    );
    assert_eq!(raw(&srv, req.as_bytes()).0, 413);
    // A small chunked body is fine.
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}"#;
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n",
        body.len()
    );
    let (s, b) = raw(&srv, req.as_bytes());
    assert_eq!(s, 200, "{b}");
    // Wrong media type.
    let r = agent().post(&srv.url()).header("Authorization", format!("Bearer {TOKEN}")).header("Content-Type", "text/plain").send(body).unwrap();
    assert_eq!(r.status().as_u16(), 415);
    // Garbage that is not HTTP.
    assert_eq!(raw(&srv, b"HELLO\r\n\r\n").0, 400);
}

#[test]
fn keep_alive_serves_several_requests_on_one_connection() {
    let srv = start(Arc::new(FakeHost::default()));
    let host = format!("127.0.0.1:{}", srv.local_addr().port());
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}"#;
    let one = format!(
        "POST /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let last = one.replace("\r\n\r\n", "\r\nConnection: close\r\n\r\n");
    let mut s = TcpStream::connect(srv.local_addr()).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(format!("{one}{last}").as_bytes()).unwrap();
    let mut buf = String::new();
    s.read_to_string(&mut buf).unwrap();
    assert_eq!(buf.matches("HTTP/1.1 200 OK").count(), 2);
}

// --- modern era (2026-07-28) ------------------------------------------------------------------------

fn modern_body(id: i64, method: &str, params: Value, client: &str) -> String {
    let mut p = params;
    p["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": { "name": client, "version": "1" },
        "io.modelcontextprotocol/clientCapabilities": {}
    });
    json!({"jsonrpc":"2.0","id":id,"method":method,"params":p}).to_string()
}

fn modern_post(srv: &McpServer, method: &str, name: Option<&str>, body: &str) -> Reply {
    let mut h = vec![AUTH, ("MCP-Protocol-Version", "2026-07-28"), ("Mcp-Method", method)];
    if let Some(n) = name {
        h.push(("Mcp-Name", n));
    }
    post(srv, &h, body)
}

#[test]
fn modern_discover_list_and_call() {
    let host = Arc::new(FakeHost::default());
    let srv = start(host.clone());
    let d = modern_post(&srv, "server/discover", None, &modern_body(1, "server/discover", json!({}), "m")).json();
    assert_eq!(d["result"]["resultType"], "complete");
    assert_eq!(d["result"]["supportedVersions"][0], "2026-07-28");
    assert!(d["result"]["supportedVersions"].as_array().unwrap().contains(&json!("2025-11-25")));
    assert_eq!(d["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"], "folio");
    assert!(d["result"]["ttlMs"].is_number());
    assert_eq!(host.approvals.load(Ordering::SeqCst), 0, "discover does not ask the user");

    let l = modern_post(&srv, "tools/list", None, &modern_body(2, "tools/list", json!({}), "m")).json();
    assert_eq!(l["result"]["tools"].as_array().unwrap().len(), 3);
    assert_eq!(l["result"]["cacheScope"], "private");

    let c = modern_post(&srv, "tools/call", Some("echo"), &modern_body(3, "tools/call", json!({"name":"echo","arguments":{"q":"hi"}}), "m"));
    assert_eq!(c.status, 200);
    assert!(c.session.is_none(), "no sessions in the modern era");
    let c = c.json();
    assert_eq!(c["result"]["content"][0]["text"], "hi");
    assert_eq!(c["result"]["isError"], false);
    assert_eq!(c["result"]["resultType"], "complete");

    // Base64-encoded Mcp-Name.
    let b = modern_post(&srv, "tools/call", Some("=?base64?ZWNobw==?="), &modern_body(4, "tools/call", json!({"name":"echo","arguments":{"q":"b"}}), "m"));
    assert_eq!(b.status, 200, "{}", b.body);
}

#[test]
fn modern_version_and_header_errors() {
    let srv = start(Arc::new(FakeHost::default()));
    // Unsupported version → 400 + -32022 with the supported list.
    let body = modern_body(1, "tools/list", json!({}), "m").replace("2026-07-28", "2099-01-01");
    let r = post(&srv, &[AUTH, ("MCP-Protocol-Version", "2099-01-01"), ("Mcp-Method", "tools/list")], &body);
    assert_eq!(r.status, 400);
    let j = r.json();
    assert_eq!(j["error"]["code"], -32022);
    assert_eq!(j["error"]["data"]["requested"], "2099-01-01");
    assert!(j["error"]["data"]["supported"].as_array().unwrap().contains(&json!("2026-07-28")));

    // Header/body mismatches → 400 + -32020.
    let r = post(&srv, &[AUTH, ("MCP-Protocol-Version", "2026-07-28"), ("Mcp-Method", "tools/call")], &modern_body(2, "tools/list", json!({}), "m"));
    assert_eq!((r.status, r.json()["error"]["code"].clone()), (400, json!(-32020)));
    let r = post(&srv, &[AUTH, ("Mcp-Method", "tools/list")], &modern_body(3, "tools/list", json!({}), "m"));
    assert_eq!(r.json()["error"]["code"], -32020, "missing MCP-Protocol-Version");
    let r = modern_post(&srv, "tools/call", Some("fails"), &modern_body(4, "tools/call", json!({"name":"echo"}), "m"));
    assert_eq!(r.json()["error"]["code"], -32020, "Mcp-Name mismatch");

    // Missing clientCapabilities → -32602.
    let body = json!({"jsonrpc":"2.0","id":5,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28"}}});
    let r = post(&srv, &[AUTH, ("MCP-Protocol-Version", "2026-07-28"), ("Mcp-Method", "tools/list")], &body.to_string());
    assert_eq!((r.status, r.json()["error"]["code"].clone()), (400, json!(-32602)));

    // Unknown method (ping was removed in 2026-07-28) → 404 + -32601.
    let r = modern_post(&srv, "ping", None, &modern_body(6, "ping", json!({}), "m"));
    assert_eq!(r.status, 404);
    assert_eq!(r.json()["error"]["code"], -32601);
}

#[test]
fn modern_client_denied() {
    let host = Arc::new(FakeHost::default());
    host.deny.lock().unwrap().push("bad".into());
    let srv = start(host);
    let r = modern_post(&srv, "tools/list", None, &modern_body(1, "tools/list", json!({}), "bad"));
    assert_eq!(r.status, 403);
    assert_eq!(r.json()["error"]["code"], folio_mcp::ERR_CLIENT_DENIED);
}

#[test]
fn mcp_remote_probe_and_via_suffix() {
    let host = Arc::new(FakeHost::default());
    host.deny.lock().unwrap().push("mcp-remote-fallback-test".into());
    let srv = start(host.clone());
    // The transport probe gets a session without asking the user…
    let r = initialize(&srv, "2025-11-25", "mcp-remote-fallback-test");
    assert_eq!(r.status, 200);
    let sid = r.session.expect("probe session");
    assert_eq!(host.approvals.load(Ordering::SeqCst), 0);
    assert_eq!(in_session(&srv, &sid, json!({"jsonrpc":"2.0","id":1,"method":"ping"})).status, 200);
    // …but its tools still need approval (denied here).
    let l = in_session(&srv, &sid, json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).json();
    assert_eq!(l["error"]["code"], folio_mcp::ERR_CLIENT_DENIED);
    assert_eq!(host.approvals.load(Ordering::SeqCst), 1);

    // The real client's name arrives without the bridge suffix.
    let r = initialize(&srv, "2025-06-18", "claude-ai (via mcp-remote 0.18.3)");
    let sid = r.session.unwrap();
    in_session(&srv, &sid, json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"echo","arguments":{"q":"x"}}}));
    assert_eq!(host.calls.lock().unwrap()[0].0, "claude-ai");
}
