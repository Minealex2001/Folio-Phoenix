//! A tiny local HTTP stand-in for the provider tests: a `TcpListener` on 127.0.0.1:0 that answers each
//! connection with the next canned [`Reply`] and records what the client sent. No real network.

#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use folio_llm::*;
use zeroize::Zeroizing;

pub const KEY: &str = "sk-test-SECRET-1234567890";

#[derive(Clone, Debug)]
pub enum End {
    /// Finish the chunked body and close.
    Close,
    /// Keep the connection open sending nothing, until the client closes it.
    Stall,
    /// Announce a chunk and close before sending it all (connection cut mid-stream).
    Cut,
}

#[derive(Clone, Debug)]
pub struct Reply {
    pub status: u16,
    pub content_type: &'static str,
    /// Body pieces, each written (as one HTTP chunk) after its delay.
    pub pieces: Vec<(Duration, String)>,
    pub end: End,
}

impl Reply {
    /// A 200 SSE stream from SSE text, split into one piece per event (blank-line separated).
    pub fn sse(text: &str) -> Self {
        let pieces = text
            .split_inclusive("\n\n")
            .map(|p| (Duration::from_millis(5), p.to_string()))
            .collect();
        Self { status: 200, content_type: "text/event-stream", pieces, end: End::Close }
    }
    /// A 200 NDJSON stream (Ollama's native API): one JSON object per line, one HTTP chunk each.
    pub fn ndjson(lines: &[&str]) -> Self {
        let pieces = lines.iter().map(|l| (Duration::from_millis(5), format!("{l}\n"))).collect();
        Self { status: 200, content_type: "application/x-ndjson", pieces, end: End::Close }
    }
    pub fn json(status: u16, body: &str) -> Self {
        Self { status, content_type: "application/json", pieces: vec![(Duration::ZERO, body.to_string())], end: End::Close }
    }
    pub fn then(mut self, end: End) -> Self {
        self.end = end;
        self
    }
}

#[derive(Clone, Debug)]
pub struct Recorded {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Recorded {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).expect("request body is JSON")
    }
}

pub struct Server {
    pub base: String,
    pub requests: Arc<Mutex<Vec<Recorded>>>,
    /// When the client closed a stalled connection.
    pub closed_at: Arc<Mutex<Option<Instant>>>,
}

impl Server {
    pub fn start(replies: Vec<Reply>) -> Self {
        Self::start_with_prefix(replies, "/v1")
    }

    pub fn start_with_prefix(replies: Vec<Reply>, prefix: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}{}", listener.local_addr().unwrap(), prefix);
        let requests = Arc::new(Mutex::new(Vec::new()));
        let closed_at = Arc::new(Mutex::new(None));
        let (rq, ca) = (requests.clone(), closed_at.clone());
        std::thread::spawn(move || {
            for reply in replies {
                let Ok((stream, _)) = listener.accept() else { return };
                let (rq, ca) = (rq.clone(), ca.clone());
                std::thread::spawn(move || handle(stream, reply, rq, ca));
            }
        });
        Self { base, requests, closed_at }
    }

    pub fn request(&self, i: usize) -> Recorded {
        self.requests.lock().unwrap()[i].clone()
    }
}

fn handle(mut s: TcpStream, reply: Reply, requests: Arc<Mutex<Vec<Recorded>>>, closed_at: Arc<Mutex<Option<Instant>>>) {
    let Some(rec) = read_request(&mut s) else { return };
    requests.lock().unwrap().push(rec);
    let reason = match reply.status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        429 => "Too Many Requests",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
        reply.status, reply.content_type
    );
    if s.write_all(head.as_bytes()).is_err() {
        return;
    }
    for (delay, piece) in &reply.pieces {
        std::thread::sleep(*delay);
        let chunk = format!("{:x}\r\n{piece}\r\n", piece.len());
        if s.write_all(chunk.as_bytes()).is_err() || s.flush().is_err() {
            return;
        }
    }
    match reply.end {
        End::Close => {
            let _ = s.write_all(b"0\r\n\r\n");
            let _ = s.flush();
        }
        End::Cut => {
            let _ = s.write_all(b"64\r\ndata: {\"partial\"");
            let _ = s.flush();
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
        End::Stall => {
            let _ = s.set_read_timeout(Some(Duration::from_millis(20)));
            let start = Instant::now();
            let mut buf = [0u8; 64];
            while start.elapsed() < Duration::from_secs(20) {
                match s.read(&mut buf) {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                    Err(_) => break,
                }
            }
            *closed_at.lock().unwrap() = Some(Instant::now());
        }
    }
}

fn read_request(s: &mut TcpStream) -> Option<Recorded> {
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    let head_end = loop {
        if let Some(p) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break p;
        }
        let n = s.read(&mut buf).ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&buf[..n]);
    };
    let head = String::from_utf8_lossy(&data[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_string();
    let path = first.next()?.to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let len: usize = headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
    let mut body = data[head_end + 4..].to_vec();
    while body.len() < len {
        let n = s.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&buf[..n]);
    }
    Some(Recorded { method, path, headers, body: String::from_utf8_lossy(&body).into_owned() })
}

pub fn config(kind: ProviderKind, base: &str, model: &str, key: Option<&str>) -> ProviderConfig {
    ProviderConfig {
        kind,
        base_url: base.to_string(),
        model: model.to_string(),
        api_key: key.map(|k| Zeroizing::new(k.to_string())),
        timeout: Duration::from_secs(5),
    }
}

pub fn request() -> ChatRequest {
    ChatRequest {
        messages: vec![Message::system("Eres Quill."), Message::user("¿Qué dice la nota?")],
        max_tokens: 256,
        temperature: 0.2,
        ..Default::default()
    }
}

/// Two tools: `buscar` (one required string) and `listar` (no parameters).
pub fn tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "buscar".into(),
            description: "Busca en la libreta.".into(),
            parameters: serde_json::json!({"type":"object","properties":{"consulta":{"type":"string","description":"Qué buscar"}},"required":["consulta"]}),
        },
        ToolSpec {
            name: "listar".into(),
            description: "Lista las páginas.".into(),
            parameters: serde_json::json!({"type":"object","properties":{}}),
        },
    ]
}

/// `request()` with [`tools`].
pub fn tools_request() -> ChatRequest {
    ChatRequest { tools: tools(), ..request() }
}

/// Runs a chat collecting tokens and reasoning.
pub fn run(p: &dyn ChatProvider, cancel: &CancelToken) -> (Result<ChatDone, LlmError>, String, String) {
    run_req(p, &request(), cancel)
}

/// Runs a given request collecting tokens and reasoning.
pub fn run_req(p: &dyn ChatProvider, req: &ChatRequest, cancel: &CancelToken) -> (Result<ChatDone, LlmError>, String, String) {
    let (mut text, mut reasoning) = (String::new(), String::new());
    let r = p.chat(req, cancel, &mut |ev| match ev {
        ChatEvent::Token(t) => text.push_str(&t),
        ChatEvent::Reasoning(t) => reasoning.push_str(&t),
    });
    (r, text, reasoning)
}

/// Cancels mid-stream once the first token arrived and checks the call returns quickly and the server sees the
/// connection closed.
pub fn assert_cancel_mid_stream(p: &dyn ChatProvider, server: &Server) {
    assert_cancel_mid_stream_with(p, server, &request())
}

/// [`assert_cancel_mid_stream`] with a given request (e.g. one with tools, stalled in the middle of a call).
pub fn assert_cancel_mid_stream_with(p: &dyn ChatProvider, server: &Server, req: &ChatRequest) {
    let cancel = CancelToken::new();
    let c2 = cancel.clone();
    // When the cancel really happened (set by the thread that cancels: a sleeping thread can wake late on a
    // loaded CI runner, so the time is taken after `cancel()`, not predicted).
    let cancelled_at: std::sync::Arc<std::sync::Mutex<Option<Instant>>> = Default::default();
    let mut started = false;
    let mut got = String::new();
    let r = p.chat(req, &cancel, &mut |ev| {
        if let ChatEvent::Token(t) = ev {
            got.push_str(&t);
            if !started {
                started = true;
                // Cancel from another thread a bit later, while the server is stalled.
                let c3 = c2.clone();
                let at = cancelled_at.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(150));
                    let now = Instant::now();
                    c3.cancel();
                    *at.lock().unwrap() = Some(now);
                });
            }
        }
    });
    let returned = Instant::now();
    assert_eq!(r.unwrap_err().kind, ErrorKind::Cancelled);
    assert!(!got.is_empty());
    let latency = returned.saturating_duration_since(cancelled_at.lock().unwrap().expect("cancelled"));
    assert!(latency < Duration::from_millis(200), "cancel took {latency:?}");
    // The server must see the connection closed soon after (that is what stops llama-server / Ollama).
    let deadline = Instant::now() + Duration::from_secs(2);
    while server.closed_at.lock().unwrap().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let closed = server.closed_at.lock().unwrap().expect("server never saw the connection closed");
    assert!(closed.saturating_duration_since(returned) < Duration::from_millis(500));
}

/// The error says nothing about the key, neither in its message nor in Debug.
pub fn assert_no_key(e: &LlmError) {
    assert!(!e.message.contains(KEY) && !format!("{e:?}").contains(KEY) && !e.to_string().contains(KEY), "{e:?}");
    assert!(!e.message.contains("SECRET"));
}
