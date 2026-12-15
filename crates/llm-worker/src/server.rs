//! One llama-server process: command line, start, readiness (`/health`), and what its log says went wrong.
//!
//! llama-server's output is not forwarded as it comes: it could echo prompts. stdout is discarded; stderr is read
//! line by line to classify a failure ([`classify`]) and only the lines that [`safe_line`] accepts (model
//! loading, sizes, timings, errors without text of a conversation) go to Folio's log as `log` events; the
//! rest are only counted.

use std::io::{BufRead, BufReader, Read};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

use crate::proto::{Device, ErrKind, LogLevel, Pooling, Slot};
use crate::sys::Reaper;

pub fn exe_name() -> String {
    format!("llama-server{}", std::env::consts::EXE_SUFFIX)
}

pub fn exe(dir: &Path) -> PathBuf {
    dir.join(exe_name())
}

/// Where lines for Folio's log go (the worker writes them as `log` events on stdout).
pub type Sink = Arc<dyn Fn(Option<Slot>, LogLevel, String) + Send + Sync>;

/// What a slot is started with. Two loads with the same spec are the same server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spec {
    pub slot: Slot,
    pub model: PathBuf,
    pub ctx: u32,
    pub gpu_layers: i32,
    pub threads: Option<u32>,
    pub pooling: Option<Pooling>,
    pub reasoning: Option<bool>,
    /// Chat: the vision projector (`--mmproj`, <https://github.com/ggml-org/llama.cpp/blob/master/docs/multimodal.md>).
    pub mmproj: Option<PathBuf>,
}

impl Spec {
    /// llama-server's arguments, without the key (it goes in the environment: a command line is visible to
    /// every user of the computer on Linux).
    pub fn args(&self, port: u16) -> Vec<String> {
        let mut a: Vec<String> = vec![
            "-m".into(),
            self.model.to_string_lossy().into_owned(),
            "--host".into(),
            "127.0.0.1".into(),
            "--port".into(),
            port.to_string(),
            // no chat page, no /slots (it shows prompts), no agent tools, never download anything
            "--no-webui".into(),
            "--no-slots".into(),
            "--no-agent".into(),
            "--offline".into(),
            "-np".into(),
            "1".into(),
            "-c".into(),
            self.ctx.to_string(),
            "-ngl".into(),
            if self.gpu_layers < 0 { "999".into() } else { self.gpu_layers.to_string() },
        ];
        if let Some(t) = self.threads {
            a.extend(["-t".into(), t.to_string()]);
        }
        match self.slot {
            Slot::Chat => {
                a.push("--jinja".into());
                if let Some(r) = self.reasoning {
                    a.extend(["--reasoning".into(), if r { "on" } else { "off" }.into()]);
                }
                if let Some(p) = &self.mmproj {
                    a.extend(["--mmproj".into(), p.to_string_lossy().into_owned()]);
                }
            }
            Slot::Embed => {
                // a non-causal embedding model needs each input inside one micro-batch
                a.extend(["--embedding".into(), "-b".into(), self.ctx.to_string(), "-ub".into(), self.ctx.to_string()]);
                if let Some(p) = self.pooling {
                    a.extend(["--pooling".into(), p.arg().into()]);
                }
            }
        }
        a
    }
}

/// The environment llama-server gets: the user's, minus every `LLAMA_*` / `HF_*` / `HUGGINGFACE_*`
/// variable (llama-server reads its options from `LLAMA_ARG_*`: one could open tools or another host).
pub fn scrub_env(c: &mut Command) {
    for (k, _) in std::env::vars_os() {
        let up = k.to_string_lossy().to_ascii_uppercase();
        if up.starts_with("LLAMA_") || up.starts_with("HF_") || up.starts_with("HUGGINGFACE_") {
            c.env_remove(&k);
        }
    }
}

/// Linux: llama-server's shared libraries are next to it (in case its rpath does not say `$ORIGIN`).
fn library_path(c: &mut Command, dir: &Path) {
    #[cfg(target_os = "linux")]
    {
        let mut v = std::ffi::OsString::from(dir.as_os_str());
        if let Some(old) = std::env::var_os("LD_LIBRARY_PATH").filter(|o| !o.is_empty()) {
            v.push(":");
            v.push(old);
        }
        c.env("LD_LIBRARY_PATH", v);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (c, dir);
}

/// A free port on 127.0.0.1 (the server binds it right after; a clash is retried by the caller).
pub fn free_port() -> std::io::Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

/// 32 random bytes as hex.
pub fn random_key() -> String {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).expect("the system's random number generator");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A started llama-server, its guard (macOS) and the threads that watch it. Dropping it stops everything.
pub struct Running {
    pub child: Child,
    pub guard: Option<Child>,
    pub port: u16,
    pub key: String,
    pub started: Instant,
    healthy: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    class: Arc<AtomicU8>,
    /// How the process ended, once `exited` saw it («código 3», «señal 9»).
    pub exit: Option<String>,
}

impl Running {
    pub fn start(dir: &Path, spec: &Spec, reaper: &Reaper, sink: &Sink) -> Result<Self, (ErrKind, String)> {
        let exe = exe(dir);
        if !exe.is_file() {
            return Err((ErrKind::ServerMissing, "Falta llama-server".into()));
        }
        if !spec.model.is_file() {
            return Err((ErrKind::ModelMissing, "No existe el fichero del modelo".into()));
        }
        let port = free_port().map_err(|e| (ErrKind::Spawn, format!("Sin puerto libre: {e}")))?;
        let key = random_key();
        let mut c = Command::new(&exe);
        c.args(spec.args(port)).current_dir(dir);
        scrub_env(&mut c);
        library_path(&mut c, dir);
        c.env("LLAMA_API_KEY", &key);
        c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        reaper.prepare(&mut c);
        let mut child = c.spawn().map_err(|e| (ErrKind::Spawn, format!("No se pudo iniciar llama-server: {}", e.kind())))?;
        let guard = reaper.adopt(&child);
        let class = Arc::new(AtomicU8::new(0));
        if let Some(err) = child.stderr.take() {
            let class = class.clone();
            let (sink, slot) = (sink.clone(), spec.slot);
            let _ = std::thread::Builder::new().name("llama-log".into()).spawn(move || watch_log(err, &class, &sink, slot));
        }
        let healthy = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        {
            let (healthy, stop, key) = (healthy.clone(), stop.clone(), key.clone());
            let _ = std::thread::Builder::new().name("llama-health".into()).spawn(move || poll_health(port, &key, &healthy, &stop));
        }
        Ok(Self { child, guard, port, key, started: Instant::now(), healthy, stop, class, exit: None })
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn healthy(&self) -> bool {
        self.healthy.load(Ordering::SeqCst)
    }

    /// `Some(kind)` once the process has ended.
    pub fn exited(&mut self) -> Option<ErrKind> {
        match self.child.try_wait() {
            Ok(None) => None,
            other => {
                self.exit = Some(match other {
                    Ok(Some(st)) => match st.code() {
                        Some(c) => format!("código {c}"),
                        None => format!("terminó por señal ({st})"),
                    },
                    _ => "no se pudo leer el estado de salida".into(),
                });
                // let the log thread read the last lines
                std::thread::sleep(Duration::from_millis(50));
                Some(self.failure())
            }
        }
    }

    /// The classified reason from the log (or `Exited` if it said nothing recognisable).
    pub fn failure(&self) -> ErrKind {
        from_code(self.class.load(Ordering::SeqCst)).unwrap_or(ErrKind::Exited)
    }

    pub fn port_clash(&self) -> bool {
        self.class.load(Ordering::SeqCst) == PORT_CLASH
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // the guard first: once the server is reaped its pid could be reused
        if let Some(g) = &mut self.guard {
            let _ = g.kill();
            let _ = g.wait();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn poll_health(port: u16, key: &str, healthy: &AtomicBool, stop: &AtomicBool) {
    let agent = ureq::Agent::new_with_config(
        // loopback only: never through a proxy from the environment
        ureq::Agent::config_builder().proxy(None).timeout_global(Some(Duration::from_secs(2))).http_status_as_error(false).build(),
    );
    let url = format!("http://127.0.0.1:{port}/health");
    let auth = format!("Bearer {key}");
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    while !stop.load(Ordering::SeqCst) {
        // a refused connection takes ~2 s to fail on Windows: only ask once the port accepts
        if std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(100)).is_ok()
            && let Ok(r) = agent.get(&url).header("Authorization", &auth).call()
            && r.status() == 200
        {
            healthy.store(true, Ordering::SeqCst);
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

const PORT_CLASH: u8 = 100;

fn code(k: ErrKind) -> u8 {
    match k {
        ErrKind::OutOfMemory => 1,
        ErrKind::BadModel => 2,
        ErrKind::Gpu => 3,
        _ => 0,
    }
}

fn from_code(c: u8) -> Option<ErrKind> {
    Some(match c {
        1 => ErrKind::OutOfMemory,
        2 => ErrKind::BadModel,
        3 => ErrKind::Gpu,
        _ => return None,
    })
}

/// Lines forwarded while the model loads, before the server listens (the loader prints a hundred).
const LOAD_BUDGET: u32 = 160;
/// Longest line forwarded.
const MAX_LINE: usize = 300;

/// Read llama-server's log: classify failures and forward the safe lines (see [`safe_line`]).
fn watch_log(err: impl Read, class: &AtomicU8, sink: &Sink, slot: Slot) {
    let mut r = BufReader::new(err);
    let mut buf = Vec::with_capacity(512);
    let (mut ready, mut sent, mut dropped) = (false, 0u32, 0u32);
    loop {
        buf.clear();
        match r.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let raw = String::from_utf8_lossy(&buf);
                let line = raw.trim();
                let lower = line.to_ascii_lowercase();
                if let Some(c) = classify(&lower) {
                    // a more specific reason wins over a later generic one (out of memory, then "failed to load")
                    if class.load(Ordering::SeqCst) == 0 || c == PORT_CLASH {
                        class.store(c, Ordering::SeqCst);
                    }
                }
                if lower.contains("server is listening") {
                    ready = true;
                }
                match safe_line(line, &lower) {
                    Some(level) if ready || level == LogLevel::Warn || sent < LOAD_BUDGET => {
                        sent += 1;
                        sink(Some(slot), level, line.chars().take(MAX_LINE).collect());
                    }
                    _ => dropped += 1,
                }
            }
        }
    }
    if dropped > 0 {
        sink(Some(slot), LogLevel::Debug, format!("salida de llama-server: {dropped} líneas no reenviadas (verbosas o con posible texto)"));
    }
}

/// Whether a line of llama-server's log may go to Folio's log, and at which level. Only what a model server
/// says about itself: loading, sizes, devices, timings, failures. Lines that can carry the conversation (a
/// parse error quoting the model's output, a JSON body, a prompt) are refused by the words they contain; and
/// only the known prefixes are accepted at all. `lower` is `line` in lower case.
pub fn safe_line(line: &str, lower: &str) -> Option<LogLevel> {
    if line.is_empty() || line.starts_with('{') || line.starts_with('[') {
        return None;
    }
    const RISKY: &[&str] = &["parse", "input", "content", "message", "prompt:", "json", "arguments", "grammar", "regex", "tool call", "tool_call", "generated text", "response:", "output:", "role", "user:", "assistant:"];
    // chat-template and metadata dumps of the loader, and one line per batch: noise
    const NOISE: &[&str] = &["llama_model_loader: - kv", "llama_model_loader: - tensor", "llama_model_loader: - type", "prompt processing progress", "tokenizer.", "chat_template"];
    if NOISE.iter().any(|n| lower.contains(n)) {
        return None;
    }
    const KNOWN: &[&str] = &[
        "llama", "load", "print_info", "ggml", "main:", "srv", "slot", "common_", "system_info", "build", "clip", "mtmd", "device", "warming", "model", "llm_", "gguf", "init", "sched", "graph", "vulkan", "cuda", "metal", "mem", "kv", "sampler", "version", "error", "warn", "fail", "ctx", "n_ctx",
    ];
    let starts_known = KNOWN.iter().any(|k| lower.starts_with(k));
    let bad = ["error", "failed", "panic", "out of memory", "cannot", "unable", "abort", "exception", "fatal"].iter().any(|k| lower.contains(k));
    if !starts_known && !bad {
        return None;
    }
    if RISKY.iter().any(|k| lower.contains(k)) {
        return None;
    }
    Some(if bad { LogLevel::Warn } else { LogLevel::Debug })
}

/// One lowercase log line → a reason code (see [`code`]; [`PORT_CLASH`] for a port taken meanwhile).
pub fn classify(line: &str) -> Option<u8> {
    let has = |s: &str| line.contains(s);
    if has("out of memory") || has("outofdevicememory") || has("outofhostmemory") || has("failed to allocate") || has("unable to allocate") || has("cudamalloc failed") {
        return Some(code(ErrKind::OutOfMemory));
    }
    if has("couldn't bind") || has("address already in use") || has("only one usage of each socket address") || has("failed to bind") {
        return Some(PORT_CLASH);
    }
    if has("vk::") || has("vulkan error") || has("device lost") || has("devicelost") || has("ggml_metal") && has("error") {
        return Some(code(ErrKind::Gpu));
    }
    if has("failed to load model") || has("error loading model") || has("unknown model architecture") || has("invalid magic") || has("gguf_init_from_file") || has("failed to read") && has("gguf") {
        return Some(code(ErrKind::BadModel));
    }
    None
}

/// `llama-server --list-devices`: `None` if it could not run (missing libraries, timeout).
pub fn list_devices(dir: &Path) -> Option<Vec<Device>> {
    let exe = exe(dir);
    if !exe.is_file() {
        return None;
    }
    let mut c = Command::new(&exe);
    c.arg("--list-devices").current_dir(dir);
    scrub_env(&mut c);
    library_path(&mut c, dir);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let mut child = c.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = out.read_to_string(&mut s);
        s
    });
    let t = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                let text = reader.join().ok()?;
                return st.success().then(|| parse_devices(&text));
            }
            Ok(None) if t.elapsed() < Duration::from_secs(30) => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// `llama-server --version` (it prints to stderr): the build line, e.g. «version: 12977 (abc1234)», for the log.
/// `None` if it could not run in 15 s.
pub fn version(dir: &Path) -> Option<String> {
    let exe = exe(dir);
    if !exe.is_file() {
        return None;
    }
    let mut c = Command::new(&exe);
    c.arg("--version").current_dir(dir);
    scrub_env(&mut c);
    library_path(&mut c, dir);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let mut child = c.spawn().ok()?;
    let (mut out, mut err) = (child.stdout.take()?, child.stderr.take()?);
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = out.read_to_string(&mut s);
        let _ = err.read_to_string(&mut s);
        s
    });
    let t = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if t.elapsed() < Duration::from_secs(15) => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    let text = reader.join().ok()?;
    let v: Vec<&str> = text.lines().map(str::trim).filter(|l| l.starts_with("version:") || l.starts_with("built with")).collect();
    (!v.is_empty()).then(|| v.join("; "))
}

/// Lines like `  Vulkan0: NVIDIA GeForce RTX 5080 (15977 MiB, 15209 MiB free)`.
pub fn parse_devices(text: &str) -> Vec<Device> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            let (id, rest) = l.split_once(": ")?;
            if id.contains(' ') {
                return None;
            }
            let open = rest.rfind('(')?;
            let name = rest[..open].trim().to_string();
            let mem = rest[open + 1..].trim_end_matches(')');
            let mut nums = mem.split(',').map(|p| p.trim().split(' ').next().and_then(|n| n.parse::<u64>().ok()));
            let total = nums.next()??;
            let free = nums.next()??;
            Some(Device { id: id.to_string(), name, total_mib: total, free_mib: free })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_are_parsed() {
        let t = "Available devices:\r\n  Vulkan0: NVIDIA GeForce RTX 5080 (15977 MiB, 15209 MiB free)\r\n  MTL0: Apple M2 (10922 MiB, 10922 MiB free)\n";
        let d = parse_devices(t);
        assert_eq!(d.len(), 2);
        assert_eq!(d[0], Device { id: "Vulkan0".into(), name: "NVIDIA GeForce RTX 5080".into(), total_mib: 15977, free_mib: 15209 });
        assert_eq!(d[1].id, "MTL0");
        assert!(parse_devices("Available devices:\n").is_empty());
    }

    #[test]
    fn log_lines_are_classified() {
        assert_eq!(classify("ggml_vulkan: device memory allocation of size 123 failed: erroroutofdevicememory"), Some(1));
        assert_eq!(classify("llama_model_load: error loading model: unknown model architecture: 'foo'"), Some(2));
        assert_eq!(classify("couldn't bind http server socket"), Some(PORT_CLASH));
        assert_eq!(classify("srv  log_server_r: request: post /v1/chat/completions 127.0.0.1 200"), None);
    }

    #[test]
    fn only_safe_lines_of_the_server_log_are_forwarded() {
        let level = |l: &str| safe_line(l.trim(), &l.trim().to_ascii_lowercase());
        assert_eq!(level("srv  log_server_r: request: POST /v1/chat/completions 127.0.0.1 200"), Some(LogLevel::Debug));
        assert_eq!(level("slot print_timing: id  0 | task 3 | prompt eval time = 120.5 ms / 150 tokens"), Some(LogLevel::Debug));
        assert_eq!(level("ggml_vulkan: Found 1 Vulkan devices:"), Some(LogLevel::Debug));
        assert_eq!(level("llama_model_load: error loading model: unknown model architecture: 'foo'"), Some(LogLevel::Warn));
        // what can carry the conversation, or only fills the log
        assert_eq!(level(r#"{"messages":[{"role":"user","content":"hola"}]}"#), None);
        assert_eq!(level("srv  oaicompat_chat_params_parse: failed to parse tool call: some text of the model"), None);
        assert_eq!(level("slot update_slots: id 0 | task 1 | prompt processing progress, n_tokens = 512, progress = 0.5"), None);
        assert_eq!(level("llama_model_loader: - kv  35: tokenizer.chat_template str = {{ messages }}"), None);
        assert_eq!(level("what the user typed, free text"), None);
    }

    #[test]
    fn arguments_keep_the_key_out_and_bind_loopback() {
        let s = Spec { slot: Slot::Embed, model: "m.gguf".into(), ctx: 2048, gpu_layers: -1, threads: Some(4), pooling: Some(Pooling::Last), reasoning: Some(false), mmproj: None };
        let a = s.args(1234).join(" ");
        assert!(!a.contains("--reasoning"), "chat only");
        assert!(a.contains("--host 127.0.0.1 --port 1234"));
        assert!(a.contains("--embedding -b 2048 -ub 2048"));
        assert!(a.contains("--pooling last") && a.contains("-t 4") && a.contains("-ngl 999"));
        assert!(a.contains("--no-webui") && a.contains("--offline") && a.contains("--no-slots"));
        assert!(!a.contains("api-key"));
        let c = Spec { slot: Slot::Chat, gpu_layers: 0, ..s.clone() };
        assert!(c.args(1).join(" ").contains("--jinja") && c.args(1).join(" ").contains("-ngl 0") && c.args(1).join(" ").contains("--reasoning off"));
        assert!(!c.args(1).join(" ").contains("--mmproj"));
        let v = Spec { mmproj: Some("mmproj.gguf".into()), ..c };
        assert!(v.args(1).join(" ").contains("--mmproj mmproj.gguf"));
        assert_eq!(random_key().len(), 64);
        assert_ne!(random_key(), random_key());
    }

    #[test]
    fn the_context_level_goes_to_llama_server_as_c() {
        // Quill's levels (4K..32K) reach llama-server as `-c`; another level is another spec, so the worker restarts
        // the server with it (`handle` compares specs)
        let s = Spec { slot: Slot::Chat, model: "m.gguf".into(), ctx: 32_768, gpu_layers: -1, threads: None, pooling: None, reasoning: Some(false), mmproj: None };
        let a = s.args(1).join(" ");
        assert!(a.contains("-c 32768"), "{a}");
        let low = Spec { ctx: 4096, ..s.clone() };
        assert!(low.args(1).join(" ").contains("-c 4096"));
        assert_ne!(s, low);
        assert_eq!(s, s.clone());
    }
}
