//! `folio-llm-worker`: Quill's local engine (docs/QUILL_ARQUITECTURA.md, docs/INVESTIGACION_IA_LOCAL.md).
//!
//! It only manages the lifecycle of the bundled llama-server (llama.cpp, MIT): two slots, `chat` and
//! `embed`, one llama-server each, on 127.0.0.1, a free port and a random API key per start. Folio sends
//! the HTTP requests itself (OpenAI-compatible API) to the address and key the worker reports.
//!
//! Layout (the same on every system; `.exe` only on Windows):
//! ```text
//! <Folio's folder>/folio-llm-worker[.exe]
//! <Folio's folder>/llama/llama-server[.exe] + its libraries (official llama.cpp release build)
//! ```
//! `--server-dir <dir>` (or `FOLIO_LLAMA_DIR`) points elsewhere.
//!
//! Protocol (NDJSON, `proto.rs`). Commands on stdin:
//! `load {slot, model, ctx, gpu_layers, threads?, pooling?, reasoning?, idle_secs?, timeout_secs?}`, `unload {slot}`,
//! `touch {slot}`, `status`, `ping`. Events on stdout: `hello`, `loaded {slot, base_url, api_key, secs, pid}`,
//! `unloaded {slot, reason: idle|asked|crashed}`, `error {slot?, kind, message}`, `status {…}`, `pong`.
//!
//! A slot unloads after `idle_secs` (default `--idle-secs`, 300) without a `touch`. When stdin closes
//! (Folio closed or died) every llama-server is stopped and the worker exits; if the worker itself is
//! killed, its servers die with it (`sys.rs`).
//!
//! `folio-llm-worker --status` prints one `status` line (server found, devices, RAM, AVX2) and exits.

mod proto;
mod server;
mod sys;

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use proto::{Cmd, ErrKind, Ev, LogLevel, PROTOCOL, Reason, Slot, SlotStatus, Status};
use server::{Running, Sink, Spec};

const VERSION: &str = env!("CARGO_PKG_VERSION");

type Out = Arc<Mutex<std::io::Stdout>>;

fn emit(out: &Out, ev: &Ev) {
    let mut o = out.lock().unwrap_or_else(|e| e.into_inner());
    let _ = serde_json::to_writer(&mut *o, ev);
    let _ = o.write_all(b"\n");
    let _ = o.flush();
}

struct Opts {
    dir: PathBuf,
    idle: Duration,
}

fn parse_args() -> Result<(Opts, bool), String> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut dir: Option<PathBuf> = std::env::var_os("FOLIO_LLAMA_DIR").filter(|v| !v.is_empty()).map(PathBuf::from);
    let mut idle = 300u64;
    let mut status = false;
    let mut i = 0;
    while i < a.len() {
        match a[i].as_str() {
            "--server-dir" => {
                i += 1;
                dir = Some(a.get(i).ok_or("--server-dir needs a folder")?.into());
            }
            "--idle-secs" => {
                i += 1;
                idle = a.get(i).and_then(|s| s.parse().ok()).ok_or("--idle-secs needs a number")?;
            }
            "--status" => status = true,
            "--guard" => {
                let p = |k: usize| a.get(k).and_then(|s| s.parse::<u32>().ok());
                match (p(i + 1), p(i + 2)) {
                    (Some(server), Some(worker)) => sys::guard(server, worker),
                    _ => return Err("--guard <server pid> <worker pid>".into()),
                }
            }
            "--version" => {
                println!("folio-llm-worker {VERSION} (protocol {PROTOCOL})");
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument {other}")),
        }
        i += 1;
    }
    let dir = match dir {
        Some(d) => d,
        None => std::env::current_exe().map_err(|e| e.to_string())?.parent().ok_or("no folder")?.join("llama"),
    };
    Ok((Opts { dir, idle: Duration::from_secs(idle) }, status))
}

enum Slotted {
    Loading { run: Running, spec: Spec, timeout: Duration, idle: Duration, retries: u8 },
    Loaded { run: Running, spec: Spec, last: Instant, idle: Duration },
}

impl Slotted {
    fn spec(&self) -> &Spec {
        match self {
            Self::Loading { spec, .. } | Self::Loaded { spec, .. } => spec,
        }
    }
}

fn file_name(p: &std::path::Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn snapshot(slots: &HashMap<Slot, Slotted>) -> Vec<SlotStatus> {
    let mut v: Vec<SlotStatus> = slots
        .iter()
        .map(|(slot, s)| match s {
            Slotted::Loading { run, spec, .. } => SlotStatus { slot: *slot, state: "loading".into(), model: file_name(&spec.model), pid: run.pid(), idle_left_secs: None },
            Slotted::Loaded { run, spec, last, idle } => SlotStatus {
                slot: *slot,
                state: "loaded".into(),
                model: file_name(&spec.model),
                pid: run.pid(),
                idle_left_secs: Some(idle.saturating_sub(last.elapsed()).as_secs()),
            },
        })
        .collect();
    v.sort_by_key(|s| s.slot == Slot::Embed);
    v
}

fn status(opts: &Opts, slots: Vec<SlotStatus>) -> Status {
    let devices = server::list_devices(&opts.dir);
    Status {
        version: VERSION.into(),
        protocol: PROTOCOL,
        server_found: server::exe(&opts.dir).is_file(),
        server_ok: devices.is_some(),
        devices: devices.unwrap_or_default(),
        ram_mib: sys::ram_mib(),
        avx2: sys::avx2(),
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        slots,
    }
}

/// A technical line for Folio's log (see `Ev::Log`).
fn note(out: &Out, slot: Option<Slot>, level: LogLevel, text: impl Into<String>) {
    emit(out, &Ev::Log { slot, level, text: text.into() });
}

fn sink(out: &Out) -> Sink {
    let out = out.clone();
    Arc::new(move |slot, level, text| note(&out, slot, level, text))
}

fn err(out: &Out, slot: Option<Slot>, kind: ErrKind, message: impl Into<String>) {
    emit(out, &Ev::Error { slot, kind, message: message.into() });
}

fn message(kind: ErrKind) -> &'static str {
    match kind {
        ErrKind::ServerMissing => "Falta llama-server",
        ErrKind::ModelMissing => "No existe el fichero del modelo",
        ErrKind::OutOfMemory => "Sin memoria suficiente para el modelo",
        ErrKind::BadModel => "El modelo no se pudo leer",
        ErrKind::Gpu => "Error de la tarjeta gráfica",
        ErrKind::Timeout => "El modelo no estuvo listo a tiempo",
        ErrKind::Exited => "llama-server terminó",
        ErrKind::Spawn => "No se pudo iniciar llama-server",
        ErrKind::BadCommand => "Orden no válida",
    }
}

fn main() {
    let (opts, only_status) = match parse_args() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("folio-llm-worker: {e}");
            std::process::exit(2);
        }
    };
    let out: Out = Arc::new(Mutex::new(std::io::stdout()));
    if only_status {
        emit(&out, &Ev::Status(status(&opts, Vec::new())));
        return;
    }
    emit(&out, &Ev::Hello { version: VERSION.into(), protocol: PROTOCOL, server_found: server::exe(&opts.dir).is_file() });

    // stdin on its own thread, so the loop below also watches loads, crashes and idleness
    let (tx, rx) = channel::<Option<String>>();
    std::thread::spawn(move || {
        for l in std::io::stdin().lock().lines() {
            match l {
                Ok(l) => {
                    if tx.send(Some(l)).is_err() {
                        return;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = tx.send(None);
    });

    let opts = Arc::new(opts);
    let reaper = sys::Reaper::new();
    {
        // which llama-server this is, once, without holding up the first load
        let (o, out) = (opts.clone(), out.clone());
        let _ = std::thread::Builder::new().name("llama-version".into()).spawn(move || {
            let text = server::version(&o.dir).unwrap_or_else(|| "no se pudo leer".into());
            note(&out, None, LogLevel::Info, format!("llama-server {text}; carpeta {}; worker {VERSION} (protocolo {PROTOCOL})", o.dir.display()));
        });
    }
    let mut slots: HashMap<Slot, Slotted> = HashMap::new();
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Some(line)) => {
                if line.trim().is_empty() {
                    continue;
                }
                match serde_json::from_str::<Cmd>(&line) {
                    Ok(cmd) => handle(cmd, &opts, &reaper, &mut slots, &out),
                    Err(_) => err(&out, None, ErrKind::BadCommand, message(ErrKind::BadCommand)),
                }
            }
            Ok(None) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        tick(&opts, &reaper, &mut slots, &out);
    }
    // Folio is gone: stop every server (Running::drop) and leave
    slots.clear();
}

fn handle(cmd: Cmd, opts: &Arc<Opts>, reaper: &sys::Reaper, slots: &mut HashMap<Slot, Slotted>, out: &Out) {
    match cmd {
        Cmd::Load { slot, model, ctx, gpu_layers, threads, pooling, reasoning, idle_secs, timeout_secs, mmproj } => {
            let spec = Spec { slot, model, ctx: ctx.clamp(256, 1 << 20), gpu_layers, threads, pooling, reasoning, mmproj };
            let idle = idle_secs.map(Duration::from_secs).unwrap_or(opts.idle);
            match slots.get_mut(&slot) {
                Some(Slotted::Loaded { run, spec: s, last, idle: i }) if *s == spec => {
                    *last = Instant::now();
                    *i = idle;
                    emit(out, &Ev::Loaded { slot, base_url: run.base_url(), api_key: run.key.clone(), secs: 0.0, pid: run.pid() });
                    return;
                }
                Some(Slotted::Loading { spec: s, .. }) if *s == spec => return,
                _ => {}
            }
            // another model in the slot: free its memory first
            if slots.remove(&slot).is_some() {
                note(out, Some(slot), LogLevel::Info, "llama-server anterior detenido para cargar otro modelo u otra configuración");
            }
            let timeout = Duration::from_secs(timeout_secs.unwrap_or(300).max(1));
            match Running::start(&opts.dir, &spec, reaper, &sink(out)) {
                Ok(run) => {
                    note(
                        out,
                        Some(slot),
                        LogLevel::Info,
                        format!(
                            "llama-server arrancado: pid {} puerto {} modelo {} contexto {} capas_gpu {} hilos {} razonamiento {:?} visión {} espera_máx {}s",
                            run.pid(),
                            run.port,
                            file_name(&spec.model),
                            spec.ctx,
                            spec.gpu_layers,
                            spec.threads.map(|t| t.to_string()).unwrap_or_else(|| "auto".into()),
                            spec.reasoning,
                            spec.mmproj.is_some(),
                            timeout.as_secs()
                        ),
                    );
                    slots.insert(slot, Slotted::Loading { run, spec, timeout, idle, retries: 0 });
                }
                Err((kind, m)) => {
                    note(out, Some(slot), LogLevel::Warn, format!("llama-server no arrancó ({kind:?}): {m}"));
                    err(out, Some(slot), kind, m)
                }
            }
        }
        Cmd::Unload { slot } => {
            if slots.remove(&slot).is_some() {
                note(out, Some(slot), LogLevel::Info, "llama-server detenido a petición de Folio");
                emit(out, &Ev::Unloaded { slot, reason: Reason::Asked });
            }
        }
        Cmd::Touch { slot } => {
            if let Some(Slotted::Loaded { last, .. }) = slots.get_mut(&slot) {
                *last = Instant::now();
            }
        }
        Cmd::Status => {
            // --list-devices can take seconds (GPU start-up): answer from another thread
            let (o, out) = (opts.clone(), out.clone());
            let snap = snapshot(slots);
            std::thread::spawn(move || emit(&out, &Ev::Status(status(&o, snap))));
        }
        Cmd::Ping => emit(out, &Ev::Pong),
    }
}

fn tick(opts: &Opts, reaper: &sys::Reaper, slots: &mut HashMap<Slot, Slotted>, out: &Out) {
    for slot in Slot::ALL {
        let Some(s) = slots.remove(&slot) else { continue };
        let next = match s {
            Slotted::Loading { mut run, spec, timeout, idle, retries } => {
                if let Some(kind) = run.exited() {
                    note(
                        out,
                        Some(slot),
                        LogLevel::Warn,
                        format!("llama-server terminó al cargar: {} tras {:.1}s, clasificado como {kind:?}, puerto ocupado {}", run.exit.as_deref().unwrap_or("?"), run.started.elapsed().as_secs_f64(), run.port_clash()),
                    );
                    if run.port_clash() && retries < 2 {
                        // the free port was taken between choosing it and llama-server binding it
                        drop(run);
                        match Running::start(&opts.dir, &spec, reaper, &sink(out)) {
                            Ok(run) => Some(Slotted::Loading { run, spec, timeout, idle, retries: retries + 1 }),
                            Err((k, m)) => {
                                err(out, Some(slot), k, m);
                                None
                            }
                        }
                    } else {
                        err(out, Some(slot), kind, message(kind));
                        None
                    }
                } else if run.healthy() {
                    let secs = run.started.elapsed().as_secs_f64();
                    emit(out, &Ev::Loaded { slot, base_url: run.base_url(), api_key: run.key.clone(), secs, pid: run.pid() });
                    Some(Slotted::Loaded { run, spec, last: Instant::now(), idle })
                } else if run.started.elapsed() > timeout {
                    note(out, Some(slot), LogLevel::Warn, format!("llama-server no estuvo listo en {}s (pid {}); se detiene", timeout.as_secs(), run.pid()));
                    err(out, Some(slot), ErrKind::Timeout, message(ErrKind::Timeout));
                    None
                } else {
                    Some(Slotted::Loading { run, spec, timeout, idle, retries })
                }
            }
            Slotted::Loaded { mut run, spec, last, idle } => {
                if let Some(kind) = run.exited() {
                    note(out, Some(slot), LogLevel::Warn, format!("llama-server se cerró con el modelo cargado: {} (clasificado {kind:?})", run.exit.as_deref().unwrap_or("?")));
                    err(out, Some(slot), kind, message(kind));
                    emit(out, &Ev::Unloaded { slot, reason: Reason::Crashed });
                    None
                } else if last.elapsed() > idle {
                    note(out, Some(slot), LogLevel::Info, format!("llama-server se descarga por inactividad ({}s): pid {}", idle.as_secs(), run.pid()));
                    drop(run);
                    emit(out, &Ev::Unloaded { slot, reason: Reason::Idle });
                    None
                } else {
                    Some(Slotted::Loaded { run, spec, last, idle })
                }
            }
        };
        if let Some(n) = next {
            debug_assert_eq!(n.spec().slot, slot);
            slots.insert(slot, n);
        }
    }
}
