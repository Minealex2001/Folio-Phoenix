//! Spike of Quill's local engine worker (not shipped). Folio would talk to this process exactly like to the
//! meeting worker: one JSON command per line on stdin, one JSON event per line on stdout. Underneath it runs
//! the upstream `llama-server` (llama.cpp, MIT) bundled next to it, bound to 127.0.0.1 on a free port with a
//! random API key, so its chat templates, tool-call parsers, JSON-schema grammars and embeddings are reused.
//!
//! Commands:
//!   {"cmd":"load","model":"…gguf","ctx":8192,"gpu":true,"embedding":false}
//!   {"cmd":"chat","id":"r1","messages":[…],"tools":[…]?,"json_schema":{…}?,"max_tokens":512?,"kwargs":{…}?}
//!   {"cmd":"embed","id":"e1","texts":["…"]}
//!   {"cmd":"cancel","id":"r1"}      stops a running chat (closing the connection cancels it in llama-server)
//!   {"cmd":"unload"}                frees the VRAM (kills llama-server); EOF on stdin does the same and exits
//! Events: hello, loaded, token, reasoning, tool_call, done, embeddings, unloaded, error.
//!
//! `folio-llm-worker --server <dir with llama-server.exe> [--idle-secs 300]`

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

type Out = Arc<Mutex<std::io::Stdout>>;

fn emit(out: &Out, v: Value) {
    let mut o = out.lock().unwrap();
    let _ = writeln!(o, "{v}");
    let _ = o.flush();
}

struct Engine {
    child: Child,
    base: String,
    key: String,
}

impl Engine {
    fn start(dir: &str, cmd: &Value) -> anyhow::Result<Self> {
        let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port(); // ponytail: tiny race between drop and bind
        let key: String = (0..32).map(|_| format!("{:x}", fastrand())).collect();
        let mut args = vec![
            "-m".into(), cmd["model"].as_str().unwrap_or_default().to_string(),
            "--host".into(), "127.0.0.1".into(), "--port".into(), port.to_string(),
            "--api-key".into(), key.clone(), "--no-webui".into(), "-np".into(), "1".into(),
            "-c".into(), cmd["ctx"].as_u64().unwrap_or(8192).to_string(),
            "-ngl".into(), if cmd["gpu"].as_bool().unwrap_or(true) { "999".into() } else { "0".into() },
        ];
        if cmd["embedding"].as_bool().unwrap_or(false) {
            args.extend(["--embedding".into(), "-ub".into(), "8192".into(), "-b".into(), "8192".into()]);
        } else {
            args.push("--jinja".into());
        }
        let child = Command::new(std::path::Path::new(dir).join("llama-server.exe"))
            .args(&args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let mut e = Engine { child, base: format!("http://127.0.0.1:{port}"), key };
        let t = Instant::now();
        loop {
            if let Some(s) = e.child.try_wait()? {
                anyhow::bail!("llama-server terminó al cargar ({s})");
            }
            if let Ok(mut r) = agent(5).get(format!("{}/health", e.base)).header("Authorization", &e.auth()).call() {
                if r.body_mut().read_to_string().unwrap_or_default().contains("\"ok\"") {
                    break;
                }
            }
            if t.elapsed() > Duration::from_secs(300) {
                anyhow::bail!("el modelo no cargó en 5 minutos");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(e)
    }
    fn auth(&self) -> String {
        format!("Bearer {}", self.key)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn fastrand() -> u8 {
    // ponytail: RandomState is randomly seeded per process; good enough for a localhost key, use getrandom if it ships.
    use std::hash::{BuildHasher, RandomState};
    (RandomState::new().hash_one(Instant::now()) & 0xf) as u8
}

fn agent(secs: u64) -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(secs)))
            .http_status_as_error(false)
            .build(),
    )
}

/// Streams one chat completion, turning SSE chunks into events. Tool calls arrive in fragments and are
/// assembled before being emitted.
fn chat(base: String, auth: String, cmd: Value, cancel: Arc<AtomicBool>, out: Out) {
    let id = cmd["id"].clone();
    let mut body = json!({
        "messages": cmd["messages"], "stream": true, "temperature": cmd.get("temperature").cloned().unwrap_or(json!(0.2)),
        "max_tokens": cmd.get("max_tokens").cloned().unwrap_or(json!(1024)),
        "chat_template_kwargs": cmd.get("kwargs").cloned().unwrap_or(json!({})),
    });
    if let Some(t) = cmd.get("tools") {
        body["tools"] = t.clone();
    }
    if let Some(s) = cmd.get("json_schema") {
        body["response_format"] = json!({"type": "json_schema", "json_schema": {"schema": s}});
    }
    let t0 = Instant::now();
    let resp = agent(600)
        .post(format!("{base}/v1/chat/completions"))
        .header("Authorization", &auth)
        .content_type("application/json")
        .send(body.to_string());
    let resp = match resp {
        Ok(r) if r.status() == 200 => r,
        Ok(r) => return emit(&out, json!({"ev": "error", "id": id, "message": format!("HTTP {}", r.status())})),
        Err(e) => return emit(&out, json!({"ev": "error", "id": id, "message": e.to_string()})),
    };
    let mut calls: Vec<(String, String)> = Vec::new();
    let mut ttft = None;
    let mut timings = Value::Null;
    for line in BufReader::new(resp.into_body().into_reader()).lines() {
        if cancel.load(Ordering::Relaxed) {
            // dropping the reader closes the socket; llama-server stops generating for this request
            return emit(&out, json!({"ev": "done", "id": id, "cancelled": true}));
        }
        let Ok(line) = line else { break };
        let Some(data) = line.strip_prefix("data: ") else { continue };
        if data == "[DONE]" {
            break;
        }
        let Ok(ev) = serde_json::from_str::<Value>(data) else { continue };
        if !ev["timings"].is_null() {
            timings = ev["timings"].clone();
        }
        let d = &ev["choices"][0]["delta"];
        for (k, name) in [("content", "token"), ("reasoning_content", "reasoning")] {
            if let Some(s) = d[k].as_str().filter(|s| !s.is_empty()) {
                ttft.get_or_insert(t0.elapsed().as_secs_f64());
                emit(&out, json!({"ev": name, "id": id, "text": s}));
            }
        }
        for tc in d["tool_calls"].as_array().into_iter().flatten() {
            let i = tc["index"].as_u64().unwrap_or(0) as usize;
            if calls.len() <= i {
                calls.resize(i + 1, (String::new(), String::new()));
            }
            calls[i].0 += tc["function"]["name"].as_str().unwrap_or("");
            calls[i].1 += tc["function"]["arguments"].as_str().unwrap_or("");
        }
    }
    for (name, args) in calls {
        let parsed: Value = serde_json::from_str(&args).unwrap_or(Value::Null);
        emit(&out, json!({"ev": "tool_call", "id": id, "name": name, "arguments": parsed, "valid_json": parsed.is_object()}));
    }
    emit(&out, json!({"ev": "done", "id": id, "ttft_s": ttft, "secs": t0.elapsed().as_secs_f64(), "timings": timings}));
}

fn embed(base: &str, auth: &str, cmd: &Value, out: &Out) {
    let r = agent(600)
        .post(format!("{base}/v1/embeddings"))
        .header("Authorization", auth)
        .content_type("application/json")
        .send(json!({"input": cmd["texts"], "model": "local"}).to_string());
    let v: Value = match r {
        Ok(mut r) => serde_json::from_str(&r.body_mut().read_to_string().unwrap_or_default()).unwrap_or_default(),
        Err(e) => return emit(out, json!({"ev": "error", "id": cmd["id"], "message": e.to_string()})),
    };
    let vecs: Vec<Value> = v["data"].as_array().into_iter().flatten().map(|d| d["embedding"].clone()).collect();
    emit(out, json!({"ev": "embeddings", "id": cmd["id"], "vectors": vecs}));
}

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let arg = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
    let dir = arg("--server").unwrap_or_else(|| ".".into());
    let idle = Duration::from_secs(arg("--idle-secs").and_then(|s| s.parse().ok()).unwrap_or(300));
    let out: Out = Arc::new(Mutex::new(std::io::stdout()));
    emit(&out, json!({"ev": "hello", "protocol": 1}));

    // stdin on its own thread so the main loop can also notice idleness
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for l in std::io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(l).is_err() {
                break;
            }
        }
    });

    let mut engine: Option<(Engine, Value)> = None;
    let mut running: HashMap<String, Arc<AtomicBool>> = HashMap::new();
    let mut last_use = Instant::now();
    loop {
        let line = match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(l) => l,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                running.retain(|_, c| Arc::strong_count(c) > 1);
                if engine.is_some() && running.is_empty() && last_use.elapsed() > idle {
                    engine = None;
                    emit(&out, json!({"ev": "unloaded", "reason": "idle"}));
                }
                continue;
            }
            Err(_) => break, // EOF: Folio closed or died
        };
        let Ok(cmd) = serde_json::from_str::<Value>(&line) else {
            emit(&out, json!({"ev": "error", "message": "JSON inválido"}));
            continue;
        };
        last_use = Instant::now();
        match cmd["cmd"].as_str().unwrap_or("") {
            "load" => {
                engine = None;
                let t = Instant::now();
                match Engine::start(&dir, &cmd) {
                    Ok(e) => {
                        engine = Some((e, cmd.clone()));
                        emit(&out, json!({"ev": "loaded", "secs": t.elapsed().as_secs_f64()}));
                    }
                    Err(e) => emit(&out, json!({"ev": "error", "message": e.to_string()})),
                }
            }
            "chat" | "embed" => {
                let Some((e, _)) = &engine else {
                    emit(&out, json!({"ev": "error", "id": cmd["id"], "message": "sin modelo cargado"}));
                    continue;
                };
                if cmd["cmd"] == "embed" {
                    embed(&e.base, &e.auth(), &cmd, &out);
                    continue;
                }
                let c = Arc::new(AtomicBool::new(false));
                running.insert(cmd["id"].as_str().unwrap_or("").to_string(), c.clone());
                let (b, au, o) = (e.base.clone(), e.auth(), out.clone());
                std::thread::spawn(move || chat(b, au, cmd, c, o));
            }
            "cancel" => {
                if let Some(c) = running.get(cmd["id"].as_str().unwrap_or("")) {
                    c.store(true, Ordering::Relaxed);
                }
            }
            "unload" => {
                engine = None;
                emit(&out, json!({"ev": "unloaded", "reason": "asked"}));
            }
            other => emit(&out, json!({"ev": "error", "message": format!("orden desconocida: {other}")})),
        }
    }
    Ok(())
}
