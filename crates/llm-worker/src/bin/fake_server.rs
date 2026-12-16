//! A stand-in for llama-server, for the tests of the worker and of `folio_llm::engine` (copied as
//! `llama/llama-server[.exe]` into a temporary folder). Never shipped.
//!
//! The "model" is a text file of `key=value` lines: `dim=768` (embedding size), `slow_ms=N` (time before
//! `/health` says ok), `oom=1` (fails to load as out of memory), `crash_after_ms=N` (dies after it was ready),
//! `tokenize=0` (no `/tokenize`, like an older server), `undercount=1` (`/tokenize` says half the tokens, so
//! the client's cut is refused), `poison=<text>` (any input containing it is refused as too large).
//!
//! Tokens: one per character, plus two (BOS/EOS) with `add_special`, as the embedding counts them. Like
//! llama-server b12977 (`tools/server/server-context.cpp`), an embedding input longer than the micro-batch
//! (`-ub`) fails the **whole** request with HTTP 500 and
//! `{"error":{"code":500,"message":"input (N tokens) is too large to process. increase the physical batch size (current batch size: B)","type":"server_error"}}`.
//! It refuses to start if any `LLAMA_ARG_*` variable reached it (the worker must scrub them), checks the API
//! key from `LLAMA_API_KEY`, and serves `/health`, `/v1/embeddings` (`--embedding` only) and a streamed
//! `/v1/chat/completions` (one token every 20 ms, `max_tokens` of them).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.iter().any(|x| x == "--list-devices") {
        println!("Available devices:\n  FAKE0: Fake GPU (8000 MiB, 6000 MiB free)");
        return;
    }
    if std::env::vars().any(|(k, _)| k.starts_with("LLAMA_ARG_")) {
        eprintln!("fake: a LLAMA_ARG_ variable reached the server");
        std::process::exit(3);
    }
    let arg = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
    let model = arg("-m").unwrap_or_default();
    let Ok(text) = std::fs::read_to_string(&model) else {
        eprintln!("llama_model_load: error loading model: cannot open");
        std::process::exit(1);
    };
    let cfg: HashMap<String, String> = text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().into(), v.trim().into())).collect();
    let num = |k: &str| cfg.get(k).and_then(|v| v.parse::<u64>().ok());
    if cfg.contains_key("oom") {
        std::thread::sleep(Duration::from_millis(100));
        eprintln!("ggml_vulkan: Device memory allocation of size 1 failed: ErrorOutOfDeviceMemory");
        std::process::exit(1);
    }
    let port: u16 = arg("--port").and_then(|p| p.parse().ok()).expect("--port");
    let host = arg("--host").unwrap_or_default();
    assert_eq!(host, "127.0.0.1", "binds loopback only");
    let key = std::env::var("LLAMA_API_KEY").expect("key in the environment");
    let embedding = a.iter().any(|x| x == "--embedding");
    let dim = num("dim").unwrap_or(8) as usize;
    let ubatch: usize = arg("-ub").and_then(|v| v.parse().ok()).unwrap_or(512);
    let tok = Tok { enabled: num("tokenize") != Some(0), undercount: num("undercount") == Some(1), poison: cfg.get("poison").cloned(), ubatch };
    let ready_at = Instant::now() + Duration::from_millis(num("slow_ms").unwrap_or(0));
    if let Some(ms) = num("crash_after_ms") {
        std::thread::spawn(move || {
            while Instant::now() < ready_at {
                std::thread::sleep(Duration::from_millis(10));
            }
            std::thread::sleep(Duration::from_millis(ms));
            std::process::exit(9);
        });
    }
    let l = TcpListener::bind(("127.0.0.1", port)).unwrap_or_else(|_| {
        eprintln!("couldn't bind HTTP server socket");
        std::process::exit(1)
    });
    for s in l.incoming().flatten() {
        let key = key.clone();
        let tok = tok.clone();
        std::thread::spawn(move || {
            let _ = serve(s, &key, embedding, dim, ready_at, &tok);
        });
    }
}

#[derive(Clone)]
struct Tok {
    enabled: bool,
    undercount: bool,
    poison: Option<String>,
    ubatch: usize,
}

fn respond(s: &mut TcpStream, code: u16, body: &str) -> std::io::Result<()> {
    write!(s, "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

fn serve(mut s: TcpStream, key: &str, embedding: bool, dim: usize, ready_at: Instant, tok: &Tok) -> std::io::Result<()> {
    let mut r = BufReader::new(s.try_clone()?);
    let mut first = String::new();
    r.read_line(&mut first)?;
    let mut len = 0usize;
    let mut auth = String::new();
    loop {
        let mut h = String::new();
        r.read_line(&mut h)?;
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        let low = h.to_ascii_lowercase();
        if let Some(v) = low.strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
        if low.starts_with("authorization:") {
            auth = h["authorization:".len()..].trim().to_string();
        }
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
    let path = first.split(' ').nth(1).unwrap_or("");
    if path == "/health" {
        return if Instant::now() < ready_at { respond(&mut s, 503, r#"{"error":"loading"}"#) } else { respond(&mut s, 200, r#"{"status":"ok"}"#) };
    }
    if auth != format!("Bearer {key}") {
        return respond(&mut s, 401, r#"{"error":{"message":"Invalid API Key"}}"#);
    }
    match path {
        "/v1/embeddings" if embedding => {
            let inputs: Vec<String> = match &body["input"] {
                serde_json::Value::String(t) => vec![t.clone()],
                serde_json::Value::Array(v) => v.iter().map(|x| x.as_str().unwrap_or("").to_string()).collect(),
                _ => vec![],
            };
            for t in &inputs {
                let n = t.chars().count() + 2;
                if n > tok.ubatch || tok.poison.as_deref().is_some_and(|p| t.contains(p)) {
                    let msg = format!("input ({n} tokens) is too large to process. increase the physical batch size (current batch size: {})", tok.ubatch);
                    return respond(&mut s, 500, &serde_json::json!({"error": {"code": 500, "message": msg, "type": "server_error"}}).to_string());
                }
            }
            let data: Vec<serde_json::Value> = inputs
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    // deterministic, unit length; the first component says whether a query prefix came
                    let mut v: Vec<f32> = (0..dim).map(|j| ((t.len() * 31 + j * 7) % 13) as f32 + 1.0).collect();
                    v[0] = if t.starts_with("task: search result | query: ") || t.starts_with("Instruct: ") { 100.0 } else { 1.0 };
                    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
                    serde_json::json!({"object": "embedding", "index": i, "embedding": v.iter().map(|x| x / n).collect::<Vec<_>>()})
                })
                .rev() // out of order on purpose: clients must sort by index
                .collect();
            respond(&mut s, 200, &serde_json::json!({"object": "list", "data": data, "model": "fake"}).to_string())
        }
        "/v1/chat/completions" if !embedding => {
            let n = body["max_tokens"].as_u64().unwrap_or(16);
            write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n")?;
            for i in 0..n {
                let chunk = serde_json::json!({"choices": [{"index": 0, "delta": {"content": format!("t{i} ")}, "finish_reason": null}]});
                write!(s, "data: {chunk}\n\n")?;
                s.flush()?;
                std::thread::sleep(Duration::from_millis(20));
            }
            let end = serde_json::json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "length"}], "usage": {"prompt_tokens": 5, "completion_tokens": n}});
            write!(s, "data: {end}\n\ndata: [DONE]\n\n")?;
            s.flush()
        }
        "/tokenize" if tok.enabled => {
            let t = body["content"].as_str().unwrap_or("");
            let mut n = t.chars().count() + if body["add_special"].as_bool().unwrap_or(false) { 2 } else { 0 };
            if tok.undercount {
                n /= 2;
            }
            respond(&mut s, 200, &serde_json::json!({"tokens": vec![1; n]}).to_string())
        }
        "/v1/models" => respond(&mut s, 200, r#"{"object":"list","data":[{"id":"fake","object":"model"}]}"#),
        _ => respond(&mut s, 404, r#"{"error":{"message":"not found"}}"#),
    }
}
