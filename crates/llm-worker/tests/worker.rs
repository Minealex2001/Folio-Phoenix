//! The worker driven as Folio drives it, with the fake llama-server (src/bin/fake_server.rs) in place of the
//! real one: loading, the key, idle unload, crashes, classified errors, and that llama-server dies with the
//! worker (killed, or stdin closed). Runs on every system (CI: Windows, macOS, Linux).

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const WORKER: &str = env!("CARGO_BIN_EXE_folio-llm-worker");
const FAKE: &str = env!("CARGO_BIN_EXE_folio-llm-fake-server");

/// A temporary folder with `llama/llama-server[.exe]` (the fake) and model files.
fn setup() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("llama")).unwrap();
    std::fs::copy(FAKE, d.path().join("llama").join(format!("llama-server{}", std::env::consts::EXE_SUFFIX))).unwrap();
    d
}

fn model(d: &Path, name: &str, body: &str) -> PathBuf {
    let p = d.join(name);
    std::fs::write(&p, body).unwrap();
    p
}

struct W {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<Value>,
}

impl W {
    fn start(d: &Path, extra_env: &[(&str, &str)]) -> Self {
        let mut c = Command::new(WORKER);
        c.arg("--server-dir").arg(d.join("llama")).arg("--idle-secs").arg("300");
        for (k, v) in extra_env {
            c.env(k, v);
        }
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = c.spawn().unwrap();
        let out = child.stdout.take().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(serde_json::from_str::<Value>(&l).unwrap()).is_err() {
                    return;
                }
            }
        });
        let stdin = child.stdin.take();
        let w = Self { child, stdin, rx };
        let hello = w.next(5);
        assert_eq!(hello["ev"], "hello");
        assert_eq!(hello["server_found"], true);
        w
    }

    fn send(&mut self, v: Value) {
        let s = self.stdin.as_mut().unwrap();
        writeln!(s, "{v}").unwrap();
        s.flush().unwrap();
    }

    fn next(&self, secs: u64) -> Value {
        self.rx.recv_timeout(Duration::from_secs(secs)).expect("an event from the worker")
    }

    /// The next event of kind `ev` (others before it are returned too, for checks).
    fn until(&self, ev: &str, secs: u64) -> (Value, Vec<Value>) {
        let t = Instant::now() + Duration::from_secs(secs);
        let mut seen = Vec::new();
        loop {
            let left = t.saturating_duration_since(Instant::now());
            let e = self.rx.recv_timeout(left).unwrap_or_else(|_| panic!("no {ev} event; saw {seen:?}"));
            if e["ev"] == ev {
                return (e, seen);
            }
            seen.push(e);
        }
    }
}

impl Drop for W {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn port_of(base: &str) -> u16 {
    base.rsplit(':').next().unwrap().parse().unwrap()
}

fn listening(port: u16) -> bool {
    TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(300)).is_ok()
}

fn gone(port: u16, secs: u64) -> bool {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(secs) {
        if !listening(port) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

fn http(base: &str, key: Option<&str>, path: &str, body: &Value) -> (u16, Value) {
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(10))).build());
    let mut r = agent.post(format!("{base}{path}")).header("Content-Type", "application/json");
    if let Some(k) = key {
        r = r.header("Authorization", &format!("Bearer {k}"));
    }
    let mut resp = r.send(body.to_string()).unwrap();
    let code = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().unwrap_or_default();
    (code, serde_json::from_str(&text).unwrap_or(Value::Null))
}

#[test]
fn status_lists_the_server_devices_and_this_computer() {
    let d = setup();
    let out = Command::new(WORKER).arg("--status").arg("--server-dir").arg(d.path().join("llama")).output().unwrap();
    assert!(out.status.success());
    let s: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(s["ev"], "status");
    assert_eq!(s["server_found"], true);
    assert_eq!(s["server_ok"], true);
    assert_eq!(s["devices"][0], json!({"id": "FAKE0", "name": "Fake GPU", "total_mib": 8000, "free_mib": 6000}));
    assert!(s["ram_mib"].as_u64().unwrap() > 256);
    // without a server: said, not a crash
    let out = Command::new(WORKER).arg("--status").arg("--server-dir").arg(d.path().join("nothing")).output().unwrap();
    let s: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!((s["server_found"].as_bool(), s["server_ok"].as_bool()), (Some(false), Some(false)));
}

#[test]
fn slots_load_serve_with_the_key_unload_and_report_failures() {
    let d = setup();
    // a hostile environment: llama-server must not see LLAMA_ARG_* (the fake refuses to start if it does)
    let mut w = W::start(d.path(), &[("LLAMA_ARG_TOOLS", "all"), ("LLAMA_ARG_HOST", "0.0.0.0")]);
    let emb = model(d.path(), "emb.gguf", "dim=8\nslow_ms=300");
    w.send(json!({"cmd": "load", "slot": "embed", "model": emb, "ctx": 2048, "idle_secs": 2}));
    let (l, _) = w.until("loaded", 10);
    assert_eq!(l["slot"], "embed");
    let (base, key) = (l["base_url"].as_str().unwrap().to_string(), l["api_key"].as_str().unwrap().to_string());
    assert!(base.starts_with("http://127.0.0.1:"));
    assert_eq!(key.len(), 64);
    assert!(l["secs"].as_f64().unwrap() >= 0.25, "waited for /health");
    let (code, body) = http(&base, Some(&key), "/v1/embeddings", &json!({"input": ["a", "bb"]}));
    assert_eq!(code, 200);
    assert_eq!(body["data"].as_array().unwrap().len(), 2);
    assert_eq!(http(&base, None, "/v1/embeddings", &json!({"input": ["a"]})).0, 401, "the key is required");
    assert_eq!(http(&base, Some("wrong"), "/v1/embeddings", &json!({"input": ["a"]})).0, 401);

    // the same load again answers at once with the same server
    w.send(json!({"cmd": "load", "slot": "embed", "model": emb, "ctx": 2048, "idle_secs": 2}));
    let (again, _) = w.until("loaded", 5);
    assert_eq!(again["base_url"], l["base_url"]);

    // touched, it stays; left alone, it unloads
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(700));
        w.send(json!({"cmd": "touch", "slot": "embed"}));
    }
    assert!(listening(port_of(&base)), "touches postpone the idle unload");
    w.send(json!({"cmd": "status"}));
    let (st, _) = w.until("status", 30);
    assert_eq!(st["slots"][0]["slot"], "embed");
    assert_eq!(st["slots"][0]["state"], "loaded");
    assert_eq!(st["slots"][0]["model"], "emb.gguf", "file name only");
    let (u, _) = w.until("unloaded", 10);
    assert_eq!(u, json!({"ev": "unloaded", "slot": "embed", "reason": "idle"}));
    assert!(gone(port_of(&base), 5));

    // chat in its own slot; a crash after loading is reported
    let crash = model(d.path(), "crash.gguf", "crash_after_ms=1500");
    w.send(json!({"cmd": "load", "slot": "chat", "model": crash, "gpu_layers": 0}));
    w.until("loaded", 10);
    let (e, _) = w.until("error", 10);
    assert_eq!((e["slot"].as_str(), e["kind"].as_str()), (Some("chat"), Some("exited")));
    let (u, _) = w.until("unloaded", 5);
    assert_eq!(u["reason"], "crashed");

    // failures are classified, never llama-server's own text
    let oom = model(d.path(), "oom.gguf", "oom=1");
    w.send(json!({"cmd": "load", "slot": "chat", "model": oom}));
    let (e, _) = w.until("error", 10);
    assert_eq!(e["kind"], "out_of_memory");
    assert!(!e["message"].as_str().unwrap().contains("ggml_vulkan"));
    w.send(json!({"cmd": "load", "slot": "chat", "model": d.path().join("missing.gguf")}));
    assert_eq!(w.until("error", 5).0["kind"], "model_missing");
    let slow = model(d.path(), "slow.gguf", "slow_ms=60000");
    w.send(json!({"cmd": "load", "slot": "chat", "model": slow, "timeout_secs": 1}));
    assert_eq!(w.until("error", 10).0["kind"], "timeout");
    w.send(json!({"cmd": "explode"}));
    assert_eq!(w.until("error", 5).0["kind"], "bad_command");
    w.send(json!({"cmd": "ping"}));
    w.until("pong", 5);

    // asked to unload
    let ok = model(d.path(), "ok.gguf", "");
    w.send(json!({"cmd": "load", "slot": "chat", "model": ok}));
    let (l, _) = w.until("loaded", 10);
    let port = port_of(l["base_url"].as_str().unwrap());
    w.send(json!({"cmd": "unload", "slot": "chat"}));
    assert_eq!(w.until("unloaded", 5).0["reason"], "asked");
    assert!(gone(port, 5));
}

#[test]
fn closing_stdin_stops_the_servers_and_the_worker() {
    let d = setup();
    let mut w = W::start(d.path(), &[]);
    let m = model(d.path(), "m.gguf", "");
    w.send(json!({"cmd": "load", "slot": "chat", "model": m}));
    let (l, _) = w.until("loaded", 10);
    let port = port_of(l["base_url"].as_str().unwrap());
    w.stdin = None;
    let t = Instant::now();
    while w.child.try_wait().unwrap().is_none() {
        assert!(t.elapsed() < Duration::from_secs(5), "the worker exits on EOF");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(gone(port, 5), "llama-server stopped with it");
}

fn killed_worker_takes_the_server(env: &[(&str, &str)]) {
    let d = setup();
    let mut w = W::start(d.path(), env);
    let m = model(d.path(), "m.gguf", "");
    w.send(json!({"cmd": "load", "slot": "chat", "model": m}));
    let (l, _) = w.until("loaded", 10);
    let port = port_of(l["base_url"].as_str().unwrap());
    assert!(listening(port));
    // as a crash would: no chance to clean up
    w.child.kill().unwrap();
    w.child.wait().unwrap();
    assert!(gone(port, 5), "llama-server (pid {}) outlived the worker", l["pid"]);
}

#[test]
fn a_killed_worker_takes_its_server_with_it() {
    killed_worker_takes_the_server(&[]);
}

/// The macOS guard process, exercised on Linux too.
#[cfg(unix)]
#[test]
fn the_guard_kills_the_server_when_the_worker_dies() {
    killed_worker_takes_the_server(&[("FOLIO_LLM_FORCE_GUARD", "1")]);
}
