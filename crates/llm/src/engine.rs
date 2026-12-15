//! Folio's embedded engine: a handle on `folio-llm-worker`, which starts and watches the bundled
//! `llama-server` (llama.cpp, official build: Vulkan on Windows and Linux, Metal on macOS).
//!
//! Layout next to Folio's executable (the same on every system; `.exe` only on Windows):
//! ```text
//! folio[.exe]
//! folio-llm-worker[.exe]
//! llama/llama-server[.exe] + its libraries + LICENSE-llama.cpp
//! ```
//! `FOLIO_LLM_WORKER` (the worker's path) and `FOLIO_LLAMA_DIR` (the `llama` folder) override it, for
//! development and tests.
//!
//! Folio only talks to the worker to load and unload; chat and embeddings go by HTTP straight to
//! `127.0.0.1:<port>` with the random key the worker reports ([`Engine::chat_config`] for
//! [`crate::OpenAiCompat`], [`EngineEmbedder`] for `/v1/embeddings`). [`EngineChat`] wraps a chat provider so
//! that the model is (re)loaded on demand and the idle unload is postponed while it is used.
//!
//! Nothing is started until the first load or status: with Quill off, Folio launches nothing. If Folio dies,
//! the worker sees its stdin close and stops llama-server; if the worker dies, llama-server dies with it.

use std::collections::HashMap;
use std::fmt;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::catalog::{EmbedInfo, ModelSpec, Role};
use crate::types::*;

/// The worker protocol version this engine speaks (crates/llm-worker/src/proto.rs).
pub const PROTOCOL: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    Chat,
    Embed,
}

/// Pooling of an embedding model (llama-server `--pooling`); `None` = the model's default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pooling {
    None,
    Mean,
    Cls,
    Last,
}

pub fn worker_file_name() -> String {
    format!("folio-llm-worker{}", std::env::consts::EXE_SUFFIX)
}

pub fn server_file_name() -> String {
    format!("llama-server{}", std::env::consts::EXE_SUFFIX)
}

fn slot_word(s: Slot) -> &'static str {
    match s {
        Slot::Chat => "chat",
        Slot::Embed => "embed",
    }
}

fn port_of(base_url: &str) -> Option<u16> {
    base_url.rsplit(':').next().and_then(|p| p.trim_end_matches('/').parse().ok())
}

fn log_load_failed(slot: Slot, e: &LlmError, asked: Instant) {
    let level = if e.kind == ErrorKind::Cancelled { folio_log::info } else { folio_log::warn };
    level("motor: no se pudo cargar el modelo", &[("ranura", slot_word(slot).into()), ("tipo", kind_word(e.kind).into()), ("detalle", folio_log::text(e.detail.as_deref().unwrap_or(&e.message))), ("espera_ms", folio_log::since(asked))]);
}

pub(crate) fn kind_word(k: ErrorKind) -> &'static str {
    match k {
        ErrorKind::Auth => "auth",
        ErrorKind::RateLimit => "rate_limit",
        ErrorKind::Network => "red",
        ErrorKind::ModelNotFound => "modelo_no_encontrado",
        ErrorKind::ContextTooLong => "contexto",
        ErrorKind::Server => "servidor",
        ErrorKind::BadRequest => "petición_rechazada",
        ErrorKind::Cancelled => "cancelado",
        ErrorKind::Engine => "motor",
        ErrorKind::ToolsUnsupported => "sin_herramientas",
    }
}

fn engine_err(m: impl Into<String>) -> LlmError {
    LlmError::new(ErrorKind::Engine, m)
}

/// Where the worker and llama-server are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnginePaths {
    pub worker: PathBuf,
    pub llama_dir: PathBuf,
}

impl EnginePaths {
    pub fn new(worker: impl Into<PathBuf>, llama_dir: impl Into<PathBuf>) -> Self {
        Self { worker: worker.into(), llama_dir: llama_dir.into() }
    }

    /// Next to the running executable, or from `FOLIO_LLM_WORKER` / `FOLIO_LLAMA_DIR`. Fails if the worker is
    /// not there (the server is checked by the worker, which says so in `hello`/`status`).
    pub fn locate() -> Result<Self, LlmError> {
        let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let worker = match env("FOLIO_LLM_WORKER") {
            Some(p) => p,
            None => std::env::current_exe().map_err(|_| engine_err("No se encuentra la carpeta de Folio."))?.with_file_name(worker_file_name()),
        };
        if !worker.is_file() {
            return Err(engine_err("El motor de Quill no está instalado: falta folio-llm-worker junto a Folio."));
        }
        let llama_dir = env("FOLIO_LLAMA_DIR").unwrap_or_else(|| worker.with_file_name("llama"));
        Ok(Self { worker, llama_dir })
    }

    pub fn server_exe(&self) -> PathBuf {
        self.llama_dir.join(server_file_name())
    }

    pub fn server_present(&self) -> bool {
        self.server_exe().is_file()
    }
}

/// How a slot is loaded.
#[derive(Clone, Debug)]
pub struct LoadOptions {
    pub ctx: u32,
    /// Layers on the GPU: negative = all, 0 = processor only.
    pub gpu_layers: i32,
    pub threads: Option<u32>,
    pub pooling: Option<Pooling>,
    /// Chat: thinking on/off; `None` = the model's template decides. Quill's answers are measured with it
    /// off (study §2, §3): it is the default of [`LoadOptions::for_model`] for chat models.
    pub reasoning: Option<bool>,
    /// Unload after this long without use (default: the engine's, 300 s).
    pub idle_secs: Option<u64>,
    /// Give up loading after this long (a first run compiles GPU shaders: up to ~35 s measured; big models
    /// from a cold disk take longer).
    pub timeout: Duration,
    /// Cancels the wait (and the load).
    pub cancel: Option<CancelToken>,
    /// Chat: the model's vision projector (`catalog::vision_for`), when it is on disk: the model then sees pictures.
    pub mmproj: Option<PathBuf>,
}

impl Default for LoadOptions {
    fn default() -> Self {
        Self { ctx: 8192, gpu_layers: -1, threads: None, pooling: None, reasoning: None, idle_secs: None, timeout: Duration::from_secs(300), cancel: None, mmproj: None }
    }
}

impl LoadOptions {
    /// The catalogue's context and pooling for `m`.
    pub fn for_model(m: &ModelSpec) -> Self {
        Self {
            ctx: m.ctx,
            pooling: m.embed.and_then(|e| e.pooling),
            // gpt-oss cannot switch it off (only lower it); the others answer faster without it
            reasoning: (m.role == Role::Chat && m.id != crate::catalog::LARGE_CHAT).then_some(false),
            ..Self::default()
        }
    }

    fn key(&self) -> LoadKey {
        LoadKey { ctx: self.ctx, gpu_layers: self.gpu_layers, threads: self.threads, pooling: self.pooling, reasoning: self.reasoning, mmproj: self.mmproj.is_some() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LoadKey {
    ctx: u32,
    gpu_layers: i32,
    threads: Option<u32>,
    pooling: Option<Pooling>,
    reasoning: Option<bool>,
    mmproj: bool,
}

/// A loaded slot: where it listens and its key. `Debug` never prints the key.
#[derive(Clone)]
pub struct Endpoint {
    pub slot: Slot,
    /// `http://127.0.0.1:<port>` (without `/v1`).
    pub base_url: String,
    pub api_key: Zeroizing<String>,
    /// llama-server's process id.
    pub pid: u32,
    /// Seconds it took to load (0 when it was already loaded).
    pub load_secs: f64,
}

impl fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Endpoint").field("slot", &self.slot).field("base_url", &self.base_url).field("pid", &self.pid).field("load_secs", &self.load_secs).finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct WorkerDevice {
    pub id: String,
    pub name: String,
    pub total_mib: u64,
    pub free_mib: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct WorkerSlot {
    pub slot: Slot,
    pub state: String,
    pub model: String,
    pub pid: u32,
    pub idle_left_secs: Option<u64>,
}

/// The worker's `status`: what the hardware rule (`hardware.rs`) needs, and what is loaded.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct WorkerStatus {
    pub version: String,
    pub protocol: u32,
    pub server_found: bool,
    pub server_ok: bool,
    pub devices: Vec<WorkerDevice>,
    pub ram_mib: u64,
    pub avx2: Option<bool>,
    pub os: String,
    pub arch: String,
    #[serde(default)]
    pub slots: Vec<WorkerSlot>,
}

#[derive(Serialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum Cmd<'a> {
    Load { slot: Slot, model: &'a Path, ctx: u32, gpu_layers: i32, threads: Option<u32>, pooling: Option<Pooling>, reasoning: Option<bool>, idle_secs: Option<u64>, timeout_secs: u64, #[serde(skip_serializing_if = "Option::is_none")] mmproj: Option<&'a Path> },
    Unload { slot: Slot },
    Touch { slot: Slot },
    Status,
    Ping,
}

#[derive(Deserialize)]
#[serde(tag = "ev", rename_all = "snake_case")]
enum Ev {
    Hello {
        #[allow(dead_code)]
        version: String,
        protocol: u32,
        server_found: bool,
    },
    Loaded {
        slot: Slot,
        base_url: String,
        api_key: String,
        secs: f64,
        pid: u32,
    },
    Unloaded {
        slot: Slot,
        reason: String,
    },
    Error {
        slot: Option<Slot>,
        kind: String,
        message: String,
    },
    /// A technical line from the worker (its own lifecycle notes and the safe lines of llama-server's log).
    Log {
        slot: Option<Slot>,
        level: String,
        text: String,
    },
    Status(WorkerStatus),
    Pong,
}

/// The worker's error kind as the UI says it.
pub fn error_message(kind: &str) -> &'static str {
    match kind {
        "server_missing" => "Falta el motor de Folio (llama-server). Vuelve a instalar Folio.",
        "model_missing" => "No se encuentra el fichero del modelo. Descárgalo de nuevo.",
        "out_of_memory" => "No hay memoria suficiente para este modelo. Prueba uno más ligero o cierra otras aplicaciones.",
        "bad_model" => "El fichero del modelo está dañado o este motor no lo admite. Descárgalo de nuevo.",
        "gpu" => "La tarjeta gráfica dio un error al cargar el modelo. Prueba a actualizar su controlador.",
        "timeout" => "El modelo tardó demasiado en cargar.",
        "spawn" => "No se pudo iniciar el motor de Folio.",
        _ => "El motor de Folio se cerró al cargar el modelo.",
    }
}

enum SlotState {
    Loading { model: PathBuf, key: LoadKey },
    Ready { ep: Endpoint, model: PathBuf, key: LoadKey },
    Failed(LlmError),
}

#[derive(Default)]
struct State {
    /// Generation of the running worker (events of an older one are ignored).
    generation: u64,
    alive: bool,
    server_found: Option<bool>,
    slots: HashMap<Slot, SlotState>,
    status: Option<WorkerStatus>,
    status_seq: u64,
    pongs: u64,
    worker_pid: Option<u32>,
}

struct Proc {
    child: Child,
    stdin: ChildStdin,
}

struct Inner {
    paths: EnginePaths,
    idle_secs: u64,
    proc: Mutex<Option<Proc>>,
    st: Mutex<State>,
    cv: Condvar,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(p) = self.proc.get_mut().unwrap_or_else(|e| e.into_inner()).take() {
            stop_proc(p);
        }
    }
}

fn stop_proc(p: Proc) {
    let Proc { mut child, stdin } = p;
    let pid = child.id();
    // closing stdin makes the worker stop llama-server and exit
    drop(stdin);
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(3) {
        if let Ok(Some(st)) = child.try_wait() {
            folio_log::info("motor: worker detenido", &[("pid", pid.into()), ("salida", st.code().into()), ("tiempo_ms", folio_log::since(t))]);
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let killed = child.kill();
    let st = child.wait();
    folio_log::warn("motor: worker sin cerrar en 3 s, terminado a la fuerza", &[("pid", pid.into()), ("kill_ok", killed.is_ok().into()), ("salida", st.ok().and_then(|s| s.code()).into())]);
}

/// The engine. Cheap to clone (shared); the worker stops when the last clone is dropped.
#[derive(Clone)]
pub struct Engine(Arc<Inner>);

impl fmt::Debug for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Engine").field("paths", &self.0.paths).finish()
    }
}

impl Engine {
    /// Nothing starts until the first load or status.
    pub fn new(paths: EnginePaths) -> Self {
        Self::with_idle_secs(paths, 300)
    }

    pub fn with_idle_secs(paths: EnginePaths, idle_secs: u64) -> Self {
        Self(Arc::new(Inner { paths, idle_secs, proc: Mutex::new(None), st: Mutex::new(State::default()), cv: Condvar::new() }))
    }

    pub fn paths(&self) -> &EnginePaths {
        &self.0.paths
    }

    fn st(&self) -> MutexGuard<'_, State> {
        self.0.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The running worker's process id.
    pub fn worker_pid(&self) -> Option<u32> {
        let st = self.st();
        st.alive.then_some(st.worker_pid).flatten()
    }

    fn spawn(&self, slot: &mut Option<Proc>) -> Result<(), LlmError> {
        if !self.0.paths.worker.is_file() {
            return Err(engine_err("El motor de Quill no está instalado: falta folio-llm-worker junto a Folio."));
        }
        let mut c = Command::new(&self.0.paths.worker);
        c.arg("--server-dir").arg(&self.0.paths.llama_dir).arg("--idle-secs").arg(self.0.idle_secs.to_string());
        // The worker's own stderr (an argument error, a panic) is technical: it goes to the log. llama-server's
        // output never reaches it raw (the worker filters it and sends it as `log` events).
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            c.creation_flags(CREATE_NO_WINDOW);
        }
        let started = Instant::now();
        let mut child = c.spawn().map_err(|e| {
            folio_log::warn("motor: no se pudo iniciar el worker", &[("worker", (&self.0.paths.worker).into()), ("error", folio_log::err(&e))]);
            engine_err("No se pudo iniciar el motor de Folio.")
        })?;
        folio_log::info(
            "motor: worker iniciado",
            &[("pid", child.id().into()), ("worker", (&self.0.paths.worker).into()), ("llama", (&self.0.paths.llama_dir).into()), ("inactividad_s", self.0.idle_secs.into()), ("tiempo_ms", folio_log::since(started))],
        );
        if let Some(err) = child.stderr.take() {
            let pid = child.id();
            let _ = std::thread::Builder::new().name("folio-llm-worker-stderr".into()).spawn(move || {
                for line in BufReader::new(err).lines().map_while(Result::ok) {
                    if !line.trim().is_empty() {
                        folio_log::warn("motor: stderr del worker", &[("pid", pid.into()), ("texto", folio_log::text(line))]);
                    }
                }
            });
        }
        let out = child.stdout.take().ok_or_else(|| engine_err("No se pudo iniciar el motor de Folio."))?;
        let stdin = child.stdin.take().ok_or_else(|| engine_err("No se pudo iniciar el motor de Folio."))?;
        let worker_pid = child.id();
        let generation = {
            let mut st = self.st();
            st.generation += 1;
            st.alive = true;
            st.worker_pid = Some(child.id());
            // servers of a previous worker are gone; a load being asked for right now stays
            st.slots.retain(|_, s| !matches!(s, SlotState::Ready { .. }));
            st.generation
        };
        let weak = Arc::downgrade(&self.0);
        std::thread::Builder::new()
            .name("folio-llm-engine".into())
            .spawn(move || read_events(out, weak, generation, worker_pid))
            .map_err(|_| engine_err("No se pudo iniciar el motor de Folio."))?;
        *slot = Some(Proc { child, stdin });
        Ok(())
    }

    /// Write one command, starting the worker if needed (`start = false`: only if it runs).
    fn send(&self, cmd: &Cmd<'_>, start: bool) -> Result<(), LlmError> {
        let line = serde_json::to_string(cmd).map_err(|_| engine_err("Orden no válida para el motor."))?;
        let mut proc = self.0.proc.lock().unwrap_or_else(|e| e.into_inner());
        for _ in 0..2 {
            let dead = match proc.as_mut() {
                Some(p) => match p.child.try_wait() {
                    Ok(None) => false,
                    other => {
                        folio_log::warn("motor: el worker había terminado", &[("pid", p.child.id().into()), ("salida", other.ok().flatten().and_then(|s| s.code()).into())]);
                        true
                    }
                },
                None => true,
            };
            if dead {
                if let Some(p) = proc.take() {
                    stop_proc(p);
                }
                if !start {
                    return Ok(());
                }
                self.spawn(&mut proc)?;
            }
            let p = proc.as_mut().expect("spawned");
            if writeln!(p.stdin, "{line}").and_then(|_| p.stdin.flush()).is_ok() {
                return Ok(());
            }
            // the worker went away between the check and the write: start it again
            if let Some(p) = proc.take() {
                stop_proc(p);
            }
        }
        Err(engine_err("El motor de Folio no responde."))
    }

    /// The slot's endpoint if it is loaded.
    pub fn endpoint(&self, slot: Slot) -> Option<Endpoint> {
        match self.st().slots.get(&slot) {
            Some(SlotState::Ready { ep, .. }) => Some(ep.clone()),
            _ => None,
        }
    }

    /// Load `model_path` in `slot` (or return it if it is already loaded the same way). Blocks until it is
    /// ready, fails, the timeout passes or `opts.cancel` is set.
    pub fn ensure_loaded(&self, slot: Slot, model_path: &Path, opts: &LoadOptions) -> Result<Endpoint, LlmError> {
        if !model_path.is_file() {
            return Err(engine_err(error_message("model_missing")));
        }
        let key = opts.key();
        let model = model_path.to_path_buf();
        let asked = Instant::now();
        {
            let mut st = self.st();
            match st.slots.get(&slot) {
                Some(SlotState::Ready { ep, model: m, key: k }) if *m == model && *k == key => {
                    let mut ep = ep.clone();
                    ep.load_secs = 0.0;
                    drop(st);
                    folio_log::debug("motor: modelo ya cargado", &[("ranura", slot_word(slot).into()), ("pid", ep.pid.into())]);
                    self.touch(slot);
                    return Ok(ep);
                }
                // someone else is loading the same thing: wait for it below
                Some(SlotState::Loading { model: m, key: k }) if *m == model && *k == key && st.alive => {}
                other => {
                    let replaced = match other {
                        Some(SlotState::Ready { .. }) => "otro modelo o configuración cargados",
                        Some(SlotState::Loading { .. }) => "otra carga en curso",
                        Some(SlotState::Failed(_)) => "tras un fallo",
                        None => "ninguno cargado",
                    };
                    st.slots.insert(slot, SlotState::Loading { model: model.clone(), key });
                    drop(st);
                    folio_log::info(
                        "motor: cargar modelo",
                        &[
                            ("ranura", slot_word(slot).into()),
                            ("modelo", folio_log::text(model_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())),
                            ("tamaño_mib", std::fs::metadata(model_path).map(|m| m.len() / (1024 * 1024)).ok().into()),
                            ("contexto", opts.ctx.into()),
                            ("capas_gpu", opts.gpu_layers.into()),
                            ("hilos", opts.threads.into()),
                            ("razonamiento", opts.reasoning.into()),
                            ("visión", opts.mmproj.is_some().into()),
                            ("espera_máx_s", opts.timeout.as_secs().into()),
                            ("antes", replaced.into()),
                        ],
                    );
                    let cmd = Cmd::Load {
                        slot,
                        model: model_path,
                        ctx: opts.ctx,
                        gpu_layers: opts.gpu_layers,
                        threads: opts.threads,
                        pooling: opts.pooling,
                        reasoning: opts.reasoning,
                        idle_secs: opts.idle_secs,
                        timeout_secs: opts.timeout.as_secs().max(1),
                        mmproj: opts.mmproj.as_deref(),
                    };
                    if let Err(e) = self.send(&cmd, true) {
                        self.st().slots.remove(&slot);
                        log_load_failed(slot, &e, asked);
                        return Err(e);
                    }
                }
            }
        }
        let deadline = Instant::now() + opts.timeout + Duration::from_secs(15);
        let mut st = self.st();
        loop {
            let other = || engine_err("Se pidió otro modelo mientras se cargaba este.");
            match st.slots.get(&slot) {
                Some(SlotState::Ready { ep, model: m, key: k }) => {
                    if *m == model && *k == key {
                        folio_log::info("motor: modelo listo", &[("ranura", slot_word(slot).into()), ("pid", ep.pid.into()), ("puerto", port_of(&ep.base_url).into()), ("arranque_s", ep.load_secs.into()), ("espera_ms", folio_log::since(asked))]);
                        return Ok(ep.clone());
                    }
                    return Err(other());
                }
                Some(SlotState::Loading { model: m, key: k }) => {
                    if *m != model || *k != key {
                        return Err(other());
                    }
                }
                Some(SlotState::Failed(e)) => {
                    let e = e.clone();
                    st.slots.remove(&slot);
                    drop(st);
                    log_load_failed(slot, &e, asked);
                    return Err(e);
                }
                None => {
                    let e = engine_err("El motor de Folio se detuvo al cargar el modelo.").with_detail("la ranura desapareció mientras se cargaba (descarga pedida o worker reiniciado)");
                    drop(st);
                    log_load_failed(slot, &e, asked);
                    return Err(e);
                }
            }
            let cancelled = opts.cancel.as_ref().is_some_and(|c| c.is_cancelled());
            if cancelled || Instant::now() > deadline {
                drop(st);
                self.unload(slot);
                let e = if cancelled { LlmError::cancelled() } else { engine_err(error_message("timeout")).with_detail(format!("sin respuesta del worker en {} s", asked.elapsed().as_secs())) };
                log_load_failed(slot, &e, asked);
                return Err(e);
            }
            st = self.0.cv.wait_timeout(st, Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Postpone the slot's idle unload (one per request). Starts nothing.
    pub fn touch(&self, slot: Slot) {
        let _ = self.send(&Cmd::Touch { slot }, false);
    }

    /// Free the slot's memory now.
    pub fn unload(&self, slot: Slot) {
        self.st().slots.remove(&slot);
        let _ = self.send(&Cmd::Unload { slot }, false);
    }

    /// Ask the running worker (starting it if needed) for its status.
    pub fn status(&self, timeout: Duration) -> Result<WorkerStatus, LlmError> {
        let seq = self.st().status_seq;
        self.send(&Cmd::Status, true)?;
        let deadline = Instant::now() + timeout;
        let mut st = self.st();
        loop {
            if st.status_seq > seq
                && let Some(s) = &st.status
            {
                return Ok(s.clone());
            }
            if !st.alive || Instant::now() > deadline {
                return Err(engine_err("El motor de Folio no responde."));
            }
            st = self.0.cv.wait_timeout(st, Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Is the worker alive and answering?
    pub fn ping(&self, timeout: Duration) -> bool {
        let n = self.st().pongs;
        if self.send(&Cmd::Ping, false).is_err() {
            return false;
        }
        let deadline = Instant::now() + timeout;
        let mut st = self.st();
        while st.pongs == n && st.alive && Instant::now() < deadline {
            st = self.0.cv.wait_timeout(st, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
        }
        st.pongs > n
    }

    /// `folio-llm-worker --status` once, without keeping anything running (Settings, the first-run screen).
    pub fn probe(paths: &EnginePaths) -> Result<WorkerStatus, LlmError> {
        if !paths.worker.is_file() {
            return Err(engine_err("El motor de Quill no está instalado: falta folio-llm-worker junto a Folio."));
        }
        let mut c = Command::new(&paths.worker);
        c.arg("--status").arg("--server-dir").arg(&paths.llama_dir);
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000);
        }
        let started = Instant::now();
        let out = c.output().map_err(|e| {
            folio_log::warn("motor: no se pudo ejecutar el worker para el estado", &[("worker", (&paths.worker).into()), ("error", folio_log::err(&e))]);
            engine_err("No se pudo iniciar el motor de Folio.")
        })?;
        let text = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let line = text.lines().find(|l| l.contains("\"status\"")).ok_or_else(|| {
            folio_log::warn("motor: el worker no dio su estado", &[("salida", out.status.code().into()), ("stderr", folio_log::text(stderr.trim())), ("tiempo_ms", folio_log::since(started))]);
            engine_err("El motor de Folio no respondió.")
        })?;
        match serde_json::from_str::<Ev>(line) {
            Ok(Ev::Status(s)) => {
                folio_log::debug(
                    "motor: estado del worker",
                    &[("servidor_encontrado", s.server_found.into()), ("servidor_ok", s.server_ok.into()), ("dispositivos", s.devices.len().into()), ("ram_mib", s.ram_mib.into()), ("tiempo_ms", folio_log::since(started))],
                );
                Ok(s)
            }
            Ok(_) => Err(engine_err("El motor de Folio respondió algo que no se entiende.")),
            Err(e) => {
                folio_log::warn("motor: estado del worker ilegible", &[("error", folio_log::err(&e))]);
                Err(engine_err("El motor de Folio respondió algo que no se entiende."))
            }
        }
    }

    /// The provider configuration of the loaded chat model (for [`crate::OpenAiCompat`] / `provider_for`).
    pub fn chat_config(&self, model_name: &str) -> Result<ProviderConfig, LlmError> {
        let ep = self.endpoint(Slot::Chat).ok_or_else(|| engine_err("El modelo de chat no está cargado."))?;
        Ok(config_for(&ep, model_name))
    }

    /// Stop the worker and every model now (it also happens when the last clone is dropped).
    pub fn shutdown(&self) {
        let p = self.0.proc.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(p) = p {
            stop_proc(p);
        }
        let mut st = self.st();
        st.alive = false;
        st.slots.clear();
        self.0.cv.notify_all();
    }
}

fn config_for(ep: &Endpoint, model_name: &str) -> ProviderConfig {
    ProviderConfig {
        kind: ProviderKind::Embedded,
        base_url: format!("{}/v1", ep.base_url),
        model: model_name.to_string(),
        api_key: Some(ep.api_key.clone()),
        // prompt processing of a long context on the processor can take a while before the first token
        timeout: Duration::from_secs(300),
    }
}

fn read_events(out: std::process::ChildStdout, weak: Weak<Inner>, generation: u64, worker_pid: u32) {
    for line in BufReader::new(out).lines() {
        let Ok(line) = line else { break };
        let Ok(ev) = serde_json::from_str::<Ev>(&line) else { continue };
        let Some(inner) = weak.upgrade() else { return };
        let mut st = inner.st.lock().unwrap_or_else(|e| e.into_inner());
        if st.generation != generation {
            return;
        }
        match ev {
            Ev::Hello { protocol, server_found, .. } => {
                st.server_found = Some(server_found);
                if protocol != PROTOCOL {
                    for s in st.slots.values_mut() {
                        if matches!(s, SlotState::Loading { .. }) {
                            *s = SlotState::Failed(engine_err("El motor de Folio es de otra versión. Vuelve a instalar Folio.").with_detail(format!("protocolo del worker {protocol}, esperado {PROTOCOL}")));
                        }
                    }
                }
            }
            Ev::Log { slot, level, text } => {
                let slot = slot.map(slot_word);
                let fields = [("slot", slot.into()), ("texto", folio_log::text(text))];
                match level.as_str() {
                    "warn" => folio_log::warn("motor: llama-server", &fields),
                    "info" => folio_log::info("motor: llama-server", &fields),
                    _ => folio_log::debug("motor: llama-server", &fields),
                }
            }
            Ev::Loaded { slot, base_url, api_key, secs, pid } => {
                let ep = Endpoint { slot, base_url, api_key: Zeroizing::new(api_key), pid, load_secs: secs };
                match st.slots.remove(&slot) {
                    Some(SlotState::Loading { model, key }) | Some(SlotState::Ready { model, key, .. }) => {
                        st.slots.insert(slot, SlotState::Ready { ep, model, key });
                    }
                    Some(other) => {
                        st.slots.insert(slot, other);
                    }
                    // loaded after we gave up on it: the worker keeps it until it is idle
                    None => {}
                }
            }
            Ev::Unloaded { slot, reason } => {
                folio_log::info("motor: modelo descargado", &[("ranura", slot_word(slot).into()), ("motivo", folio_log::text(reason))]);
                if matches!(st.slots.get(&slot), Some(SlotState::Ready { .. })) {
                    st.slots.remove(&slot);
                }
            }
            Ev::Error { slot, kind, message } => {
                folio_log::warn("motor: el worker informa de un error", &[("ranura", slot.map(slot_word).into()), ("tipo", folio_log::text(&kind)), ("mensaje", folio_log::text(&message))]);
                let Some(slot) = slot else { continue };
                if matches!(st.slots.get(&slot), Some(SlotState::Loading { .. })) {
                    st.slots.insert(slot, SlotState::Failed(engine_err(error_message(&kind)).with_detail(format!("el worker informó {kind}: {message}"))));
                }
            }
            Ev::Status(s) => {
                st.status = Some(s);
                st.status_seq += 1;
            }
            Ev::Pong => st.pongs += 1,
        }
        inner.cv.notify_all();
    }
    // the worker ended (closed, crashed or killed)
    if let Some(inner) = weak.upgrade() {
        let mut st = inner.st.lock().unwrap_or_else(|e| e.into_inner());
        if st.generation == generation {
            let loading = st.slots.values().filter(|s| matches!(s, SlotState::Loading { .. })).count();
            folio_log::info("motor: terminó la salida del worker", &[("pid", worker_pid.into()), ("cargas_en_curso", loading.into())]);
            st.alive = false;
            for s in st.slots.values_mut() {
                if matches!(s, SlotState::Loading { .. }) {
                    *s = SlotState::Failed(engine_err("El motor de Folio se cerró al cargar el modelo.").with_detail("el worker terminó (salida cerrada) mientras cargaba"));
                }
            }
            st.slots.retain(|_, s| matches!(s, SlotState::Failed(_)));
        }
        inner.cv.notify_all();
    }
}

/// Builds the chat client for an endpoint (normally `folio_llm::provider_for`).
pub type MakeProvider = Arc<dyn Fn(ProviderConfig) -> Box<dyn ChatProvider> + Send + Sync>;

/// The embedded engine as a [`ChatProvider`]: loads the model on first use (and again after an idle unload or
/// a crash), postpones the idle unload while it answers, and leaves the chat itself to `make`'s client.
pub struct EngineChat {
    engine: Engine,
    name: String,
    model_path: PathBuf,
    opts: LoadOptions,
    make: MakeProvider,
    current: Mutex<Option<(String, u32, Arc<dyn ChatProvider>)>>,
}

impl EngineChat {
    pub fn new(engine: Engine, name: impl Into<String>, model_path: impl Into<PathBuf>, opts: LoadOptions, make: MakeProvider) -> Self {
        Self { engine, name: name.into(), model_path: model_path.into(), opts, make, current: Mutex::new(None) }
    }

    /// Load now (e.g. when Quill opens), so the first question does not wait.
    pub fn warm_up(&self, cancel: &CancelToken) -> Result<Endpoint, LlmError> {
        let mut o = self.opts.clone();
        o.cancel = Some(cancel.clone());
        self.engine.ensure_loaded(Slot::Chat, &self.model_path, &o)
    }

    fn client(&self, cancel: &CancelToken) -> Result<Arc<dyn ChatProvider>, LlmError> {
        let ep = self.warm_up(cancel)?;
        let mut cur = self.current.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((base, pid, c)) = cur.as_ref()
            && *base == ep.base_url
            && *pid == ep.pid
        {
            return Ok(c.clone());
        }
        let c: Arc<dyn ChatProvider> = Arc::from((self.make)(config_for(&ep, &self.name)));
        *cur = Some((ep.base_url.clone(), ep.pid, c.clone()));
        Ok(c)
    }
}

impl ChatProvider for EngineChat {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Embedded
    }
    fn egress(&self) -> Egress {
        Egress::Local
    }
    fn model(&self) -> &str {
        &self.name
    }
    fn chat(&self, req: &ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError> {
        let client = self.client(cancel)?;
        self.engine.touch(Slot::Chat);
        let mut last = Instant::now();
        let engine = self.engine.clone();
        let r = client.chat(req, cancel, &mut |e| {
            if last.elapsed() > Duration::from_secs(30) {
                engine.touch(Slot::Chat);
                last = Instant::now();
            }
            on_event(e)
        });
        self.engine.touch(Slot::Chat);
        r
    }
    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        Ok(vec![self.name.clone()])
    }
}

/// The text sent to the embedding model: its query or document prefix (study §4, model cards).
pub fn prefixed(info: &EmbedInfo, text: &str, query: bool) -> String {
    format!("{}{}", if query { info.query_prefix } else { info.doc_prefix }, text)
}

/// The local index's [`Embedder`]: `/v1/embeddings` of the engine's `embed` slot, in batches, cancellable
/// between batches. Nothing leaves the computer.
pub struct EngineEmbedder {
    engine: Engine,
    spec: &'static ModelSpec,
    info: EmbedInfo,
    model_path: PathBuf,
    opts: LoadOptions,
    batch: usize,
    agent: ureq::Agent,
}

impl EngineEmbedder {
    pub fn new(engine: Engine, spec: &'static ModelSpec, model_path: impl Into<PathBuf>) -> Result<Self, LlmError> {
        let info = match (spec.role, spec.embed) {
            (Role::Embedding, Some(i)) => i,
            _ => return Err(engine_err("Ese modelo no sirve para la búsqueda por significado.")),
        };
        let agent = ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                // loopback only: never through a proxy from the environment
                .proxy(None)
                .timeout_connect(Some(Duration::from_secs(5)))
                .timeout_global(Some(Duration::from_secs(180)))
                .http_status_as_error(false)
                .build(),
        );
        Ok(Self { engine, spec, info, model_path: model_path.into(), opts: LoadOptions::for_model(spec), batch: 16, agent })
    }

    /// Texts per request (default 16: about 2 s on a processor, a few hundred ms on a GPU).
    pub fn with_batch(mut self, n: usize) -> Self {
        self.batch = n.max(1);
        self
    }

    pub fn with_options(mut self, opts: LoadOptions) -> Self {
        self.opts = opts;
        self
    }

    fn post(&self, ep: &Endpoint, texts: &[String], query: bool) -> Result<Vec<Vec<f32>>, LlmError> {
        let input: Vec<String> = texts.iter().map(|t| prefixed(&self.info, t, query)).collect();
        let body = serde_json::json!({ "input": input, "model": self.spec.id, "encoding_format": "float" });
        let resp = self
            .agent
            .post(format!("{}/v1/embeddings", ep.base_url))
            .header("Authorization", &format!("Bearer {}", ep.api_key.as_str()))
            .header("Content-Type", "application/json")
            .send(body.to_string());
        let mut resp = resp.map_err(|e| LlmError::new(ErrorKind::Network, "El motor de Folio no responde.").with_detail(format!("embeddings, petición: {e}")))?;
        let code = resp.status().as_u16();
        let text = resp.body_mut().read_to_string().map_err(|e| LlmError::new(ErrorKind::Network, "El motor de Folio no responde.").with_detail(format!("embeddings, lectura de la respuesta (HTTP {code}): {e}")))?;
        if code != 200 {
            let low = text.to_ascii_lowercase();
            let why = format!("embeddings: HTTP {code}: {}", crate::sse::error_text(&text));
            return Err(match code {
                400 | 413 if low.contains("too large") || low.contains("exceed") || low.contains("context") => {
                    LlmError::new(ErrorKind::ContextTooLong, "Un fragmento es demasiado largo para el modelo de búsqueda.")
                }
                401 | 403 => engine_err("El motor de Folio rechazó la petición."),
                400 => LlmError::new(ErrorKind::BadRequest, "El modelo de búsqueda rechazó la petición."),
                _ => LlmError::new(ErrorKind::Server, "El modelo de búsqueda dio un error."),
            }
            .with_detail(why));
        }
        let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| LlmError::new(ErrorKind::Server, "El modelo de búsqueda respondió algo que no se entiende.").with_detail(format!("embeddings: JSON no válido: {e}")))?;
        let mut rows: Vec<(usize, Vec<f32>)> = v["data"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| {
                let idx = d["index"].as_u64().unwrap_or(0) as usize;
                let vec: Vec<f32> = d["embedding"].as_array().into_iter().flatten().filter_map(|x| x.as_f64()).map(|x| x as f32).collect();
                (idx, vec)
            })
            .collect();
        rows.sort_by_key(|(i, _)| *i);
        if rows.len() != texts.len() || rows.iter().enumerate().any(|(n, (i, v))| *i != n || v.len() != self.info.dim) {
            let dims: Vec<usize> = rows.iter().take(3).map(|(_, v)| v.len()).collect();
            return Err(LlmError::new(ErrorKind::Server, "El modelo de búsqueda devolvió vectores que no encajan.").with_detail(format!("embeddings: {} vectores para {} textos, dimensión esperada {}, vistas {dims:?}", rows.len(), texts.len(), self.info.dim)));
        }
        Ok(rows
            .into_iter()
            .map(|(_, mut v)| {
                let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
                if n > 0.0 {
                    v.iter_mut().for_each(|x| *x /= n);
                }
                v
            })
            .collect())
    }
}

impl Embedder for EngineEmbedder {
    fn model_id(&self) -> &str {
        self.spec.id
    }
    fn dim(&self) -> usize {
        self.info.dim
    }
    fn embed(&self, texts: &[String], query: bool, cancel: &CancelToken) -> Result<Vec<Vec<f32>>, LlmError> {
        let started = Instant::now();
        let mut out = Vec::with_capacity(texts.len());
        let mut opts = self.opts.clone();
        opts.cancel = Some(cancel.clone());
        let r = self.embed_all(texts, query, cancel, &mut out, &opts);
        let chars: usize = texts.iter().map(|t| t.chars().count()).sum();
        match &r {
            Ok(()) => folio_log::debug("llm: embeddings", &[("modelo", folio_log::text(self.spec.id)), ("textos", texts.len().into()), ("caracteres", chars.into()), ("consulta", query.into()), ("tiempo_ms", folio_log::since(started))]),
            Err(e) if e.kind == ErrorKind::Cancelled => folio_log::debug("llm: embeddings cancelados", &[("textos", texts.len().into())]),
            Err(e) => folio_log::warn(
                "llm: embeddings fallidos",
                &[("modelo", folio_log::text(self.spec.id)), ("textos", texts.len().into()), ("caracteres", chars.into()), ("tipo", kind_word(e.kind).into()), ("detalle", folio_log::text(e.detail.as_deref().unwrap_or(&e.message))), ("tiempo_ms", folio_log::since(started))],
            ),
        }
        r.map(|()| out)
    }
}

impl EngineEmbedder {
    fn embed_all(&self, texts: &[String], query: bool, cancel: &CancelToken, out: &mut Vec<Vec<f32>>, opts: &LoadOptions) -> Result<(), LlmError> {
        for chunk in texts.chunks(self.batch) {
            let mut retried = false;
            loop {
                if cancel.is_cancelled() {
                    return Err(LlmError::cancelled());
                }
                let ep = self.engine.ensure_loaded(Slot::Embed, &self.model_path, opts)?;
                self.engine.touch(Slot::Embed);
                match self.post(&ep, chunk, query) {
                    Ok(v) => {
                        out.extend(v);
                        break;
                    }
                    // unloaded (idle) or crashed between the check and the request: load it again, once
                    Err(e) if e.kind == ErrorKind::Network && !retried => {
                        folio_log::debug("llm: embeddings, reintento tras recargar el motor", &[("detalle", folio_log::text(e.detail.as_deref().unwrap_or(&e.message)))]);
                        retried = true;
                        self.engine.unload(Slot::Embed);
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog;

    #[test]
    fn prefixes_follow_the_model_cards() {
        let g = catalog::get(catalog::DEFAULT_EMBED).embed.unwrap();
        assert_eq!(prefixed(&g, "¿cuándo es la reunión?", true), "task: search result | query: ¿cuándo es la reunión?");
        assert_eq!(prefixed(&g, "Notas", false), "title: none | text: Notas");
        let q = catalog::get("qwen3-embedding-0.6b-q8_0").embed.unwrap();
        assert!(prefixed(&q, "x", true).starts_with("Instruct: ") && prefixed(&q, "x", true).ends_with("\nQuery: x"));
        assert_eq!(prefixed(&q, "x", false), "x", "Qwen3: documents without instruction");
        assert_eq!(q.pooling, Some(Pooling::Last));
    }

    #[test]
    fn events_and_commands_match_the_worker() {
        let l = serde_json::to_string(&Cmd::Load { slot: Slot::Embed, model: Path::new("m.gguf"), ctx: 2048, gpu_layers: -1, threads: None, pooling: Some(Pooling::Last), reasoning: None, idle_secs: Some(5), timeout_secs: 60, mmproj: None }).unwrap();
        assert_eq!(l, r#"{"cmd":"load","slot":"embed","model":"m.gguf","ctx":2048,"gpu_layers":-1,"threads":null,"pooling":"last","reasoning":null,"idle_secs":5,"timeout_secs":60}"#);
        let s = r#"{"ev":"status","version":"0.1.0","protocol":1,"server_found":true,"server_ok":true,"devices":[{"id":"Vulkan0","name":"RTX","total_mib":16000,"free_mib":15000}],"ram_mib":65000,"avx2":true,"os":"windows","arch":"x86_64","slots":[]}"#;
        assert!(matches!(serde_json::from_str::<Ev>(s), Ok(Ev::Status(st)) if st.devices[0].free_mib == 15000));
        assert!(matches!(serde_json::from_str::<Ev>(r#"{"ev":"loaded","slot":"chat","base_url":"http://127.0.0.1:1","api_key":"k","secs":1.5,"pid":7}"#), Ok(Ev::Loaded { pid: 7, .. })));
    }

    #[test]
    fn keys_stay_out_of_debug() {
        let ep = Endpoint { slot: Slot::Chat, base_url: "http://127.0.0.1:9".into(), api_key: Zeroizing::new("secret-key".into()), pid: 1, load_secs: 0.0 };
        assert!(!format!("{ep:?}").contains("secret-key"));
        let c = config_for(&ep, "Gemma");
        assert_eq!(c.base_url, "http://127.0.0.1:9/v1");
        assert_eq!(c.kind, ProviderKind::Embedded);
        assert!(!format!("{c:?}").contains("secret-key"));
        assert_eq!(Egress::of_url(&c.base_url), Egress::Local);
    }

    #[test]
    fn a_missing_worker_is_a_clear_error() {
        let e = Engine::new(EnginePaths::new("/nonexistent/folio-llm-worker", "/nonexistent/llama"));
        let m = tempfile::NamedTempFile::new().unwrap();
        let r = e.ensure_loaded(Slot::Chat, m.path(), &LoadOptions::default());
        assert_eq!(r.unwrap_err().kind, ErrorKind::Engine);
        assert!(Engine::probe(e.paths()).is_err());
        assert!(e.chat_config("x").is_err());
    }
}
