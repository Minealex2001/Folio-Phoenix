//! Crash reports, kept on this computer. Nothing here sends anything: there is no Folio server.
//!
//! * At start ([`init`]) Folio writes a session marker (`logs/sesion.json`, `session.json` in an English installation); a clean exit ([`clean_exit`])
//!   removes it. A marker left from the previous run means that run did not end cleanly.
//! * The panic hook writes a report file (`informes/fallo-<fecha>.txt`) with the version, channel, system,
//!   GPU, the panic message and backtrace and the last lines of the log, all scrubbed ([`crate::diag::scrub`]),
//!   and first asks the notebook writer to write what it still had queued ([`crate::writer::emergency_flush`]).
//! * The meeting worker stopping on its own ([`worker_crashed`]) also leaves a report, and so does an error
//!   Folio survives ([`record_error`]: a change the writer could not save).
//! * Errors while Folio keeps running: every report written during this run (a panic on a thread that is
//!   not the UI, a caught panic, a save that failed, the worker) is handed to the app ([`take_live`]), which
//!   offers it there and then with «Informes de fallo» on. The same error (same kind, message and place) is
//!   written once per run, and at most [`MAX_LIVE`] reports per run.
//! * On the next start, [`Startup::offer`] is the report of a panic that ended the previous run, once: it is
//!   marked as seen (`informes/vistos.json`, `reports/seen.json` in English) as soon as it is offered or the user chose not to be asked.
//!   A run that ended without a panic (killed, a native crash, the system shutting down) leaves a report too
//!   but is not offered: a logout would read as a crash.
//!
//! The report is plain text and is exactly what the dialog shows, what «Copiar» copies and what «Guardar
//! como…» writes.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use serde_json::{Value, json};

use crate::diag::{self, Level};

pub const LOGS_DIR: &str = "logs";
/// The run marker in `logs/`, named in the installation's language (`folio_i18n::names_lang`).
fn session_file() -> &'static str {
    if matches!(folio_i18n::names_lang(), folio_i18n::Lang::Es) { "sesion.json" } else { "session.json" }
}
/// The reports already offered, in the reports folder; named like [`session_file`].
fn seen_file() -> &'static str {
    if matches!(folio_i18n::names_lang(), folio_i18n::Lang::Es) { "vistos.json" } else { "seen.json" }
}
/// Reports older than the newest this many are deleted at start.
const KEEP_REPORTS: usize = 20;
/// Log lines at the end of a report.
const TAIL_LINES: usize = 150;
/// The public repository where people open an issue.
/// The user's own reports there (GitHub knows who asks).
pub const MINE_URL: &str = "https://github.com/Minealex2001/Folio-Phoenix/issues?q=is%3Aissue+author%3A%40me";
pub const ISSUES_URL: &str = "https://github.com/Minealex2001/Folio-Phoenix/issues/new";

/// What kind of event a report tells about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Folio stopped on an internal error (a Rust panic).
    Panic,
    /// The previous run ended without a clean exit and without a panic.
    Unclean,
    /// The meeting worker (a separate process) stopped by itself.
    Worker,
    /// Something failed and Folio went on (a change that could not be saved).
    Error,
}

impl Kind {
    /// The start of the report's file name, in the installation's language (`folio_i18n::names_lang`).
    /// Plain words, not Fluent: the panic hook calls this.
    fn key(self) -> &'static str {
        self.key_in(folio_i18n::names_lang())
    }
    fn key_in(self, lang: folio_i18n::Lang) -> &'static str {
        let es = matches!(lang, folio_i18n::Lang::Es);
        match self {
            Kind::Panic => if es { "fallo" } else { "crash" },
            Kind::Unclean => if es { "cierre" } else { "unclean-exit" },
            Kind::Worker => if es { "reuniones" } else { "meetings" },
            Kind::Error => "error",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            // Written when it happens, before anyone knows whether Folio survives it.
            Kind::Panic => folio_i18n::tr_static!("data-crash-kind-panic"),
            Kind::Unclean => folio_i18n::tr_static!("data-crash-kind-unclean"),
            Kind::Worker => folio_i18n::tr_static!("data-crash-kind-worker"),
            Kind::Error => folio_i18n::tr_static!("data-crash-kind-error"),
        }
    }

    /// [`Kind::label`] in Spanish: the text of a report is Spanish whatever the interface language.
    pub fn label_es(self) -> String {
        let id = match self {
            Kind::Panic => "data-crash-kind-panic",
            Kind::Unclean => "data-crash-kind-unclean",
            Kind::Worker => "data-crash-kind-worker",
            Kind::Error => "data-crash-kind-error",
        };
        folio_i18n::tr_in(folio_i18n::Lang::Es, id, None)
    }
}

/// A report on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub id: String,
    pub path: PathBuf,
    pub kind: Kind,
    pub text: String,
}

/// What the start found and set up.
#[derive(Clone, Debug, Default)]
pub struct Startup {
    /// The report to offer now (a panic ended the previous run, it was not offered yet).
    pub offer: Option<Report>,
    pub previous_unclean: bool,
}

/// Everything a report says about the program, known before anything can go wrong.
#[derive(Clone, Debug)]
pub struct Facts {
    pub version: String,
    pub edition: &'static str,
    pub channel: &'static str,
    pub system: String,
}

impl Facts {
    pub fn current() -> Self {
        let id = folio_update::identity();
        Self {
            version: env!("CARGO_PKG_VERSION").to_string(),
            edition: id.display_name,
            channel: id.default_channel.id(),
            system: system_description(),
        }
    }
}

struct State {
    data: PathBuf,
    facts: Facts,
}

fn state() -> &'static OnceLock<State> {
    static S: OnceLock<State> = OnceLock::new();
    &S
}

fn gpu() -> &'static Mutex<String> {
    static G: OnceLock<Mutex<String>> = OnceLock::new();
    G.get_or_init(|| Mutex::new(default_gpu().to_string()))
}

/// The renderer each system's GPUI uses, until the window says more ([`set_gpu`]).
fn default_gpu() -> &'static str {
    if cfg!(windows) {
        "DirectX 11 (GPUI)"
    } else if cfg!(target_os = "macos") {
        "Metal (GPUI)"
    } else {
        "wgpu (GPUI)"
    }
}

/// What the window learnt about the GPU (Linux: the Vulkan device and driver).
pub fn set_gpu(specs: Option<gpui::GpuSpecs>) {
    let Some(s) = specs else { return };
    let text = format!(
        "{} · {} · {} {}{}",
        default_gpu(),
        s.device_name,
        s.driver_name,
        s.driver_info,
        if s.is_software_emulated { " (por software)" } else { "" }
    );
    diag::info("gpu: backend", &[("software", s.is_software_emulated.into())]);
    if let Ok(mut g) = gpu().lock() {
        *g = diag::scrub(text.trim());
    }
}

pub fn logs_dir(data: &Path) -> PathBuf {
    data.join(LOGS_DIR)
}

pub fn reports_dir(data: &Path) -> PathBuf {
    // `informes` or `reports`, by the installation's language (`folio_i18n::names_lang`). Plain words,
    // not Fluent: the panic hook calls this.
    data.join(if matches!(folio_i18n::names_lang(), folio_i18n::Lang::Es) { "informes" } else { "reports" })
}

/// Start the log, look at how the previous run ended, write this run's marker and install the panic
/// hook. Call once, from the instance that owns `data` (one Folio per data folder).
pub fn init(data: &Path) -> Startup {
    let logs = logs_dir(data);
    if let Err(e) = diag::init(&logs) {
        // No log yet to say it in: the console is all there is.
        eprintln!("[folio] the log cannot be written: {e}");
    }
    let facts = Facts::current();
    let now = diag::now_ms();
    let previous = read_session(&logs);
    let mut out = Startup::default();
    if let Some(prev_ms) = previous {
        out.previous_unclean = true;
        let panics = reports_since(data, prev_ms).into_iter().filter(|r| r.kind == Kind::Panic).collect::<Vec<_>>();
        diag::warn("crash: start after an unexpected exit", &[("with_panic", (!panics.is_empty()).into())]);
        if panics.is_empty() {
            let text = compose(&facts, &current_gpu(), Kind::Unclean, prev_ms, None, &diag::tail(TAIL_LINES));
            let _ = write_report(data, Kind::Unclean, now, &text);
        }
        let seen = seen_ids(data);
        out.offer = panics.into_iter().rev().find(|r| !seen.contains(&r.id));
    }
    prune(data);
    let _ = std::fs::create_dir_all(&logs);
    let _ = std::fs::write(logs.join(session_file()), json!({"inicio": now, "version": facts.version}).to_string());
    diag::info("startup: session", &[("version", env!("CARGO_PKG_VERSION").into()), ("edition", facts.edition.into()), ("channel", facts.channel.into())]);
    let _ = state().set(State { data: data.to_path_buf(), facts });
    if let Ok(mut p) = pending().lock() {
        *p = out.offer.clone();
    }
    install_hook();
    out
}

fn pending() -> &'static Mutex<Option<Report>> {
    static P: OnceLock<Mutex<Option<Report>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

/// The report found at start that has not been offered yet (taken once).
pub fn take_offer() -> Option<Report> {
    pending().lock().ok()?.take()
}

/// The data folder this run logs into (None in tests and in-memory runs).
pub fn data_dir() -> Option<PathBuf> {
    state().get().map(|s| s.data.clone())
}

/// This build's facts, with the channel the updater follows once it said ([`set_channel`]).
pub fn facts() -> Facts {
    let mut f = state().get().map(|s| s.facts.clone()).unwrap_or_else(Facts::current);
    if let Some(c) = channel().try_lock().ok().and_then(|c| *c) {
        f.channel = c;
    }
    f
}

fn channel() -> &'static Mutex<Option<&'static str>> {
    static C: OnceLock<Mutex<Option<&'static str>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// The channel this Folio follows (the user may have chosen another than the build's default).
pub fn set_channel(label: &'static str) {
    if let Ok(mut c) = channel().lock() {
        *c = Some(label);
    }
}

/// The run ends normally: remove the marker.
pub fn clean_exit() {
    let Some(s) = state().get() else { return };
    diag::info("shutdown: clean exit", &[]);
    let _ = std::fs::remove_file(logs_dir(&s.data).join(session_file()));
}

/// The meeting worker stopped by itself during a session (`times` in the last two minutes).
pub fn worker_crashed(times: usize, gpu_backend: Option<String>) {
    let Some(s) = state().get() else { return };
    diag::error("crash: meetings engine closed", &[("times", times.into()), ("gpu", gpu_backend.is_some().into())]);
    let extra = format!("Veces en dos minutos: {times}\nMotor de reuniones: {}", gpu_backend.as_deref().unwrap_or("CPU"));
    let text = compose(&facts(), &current_gpu(), Kind::Worker, diag::now_ms(), Some(&extra), &diag::tail(TAIL_LINES));
    let _ = write_live(&s.data, Kind::Worker, "worker", &text);
}

/// An error Folio survives (`what`: a fixed sentence; `detail`: the error text, scrubbed like the rest).
pub fn record_error(what: &'static str, detail: &str) {
    let Some(s) = state().get() else { return };
    diag::error("crash: survivable error", &[("what", what.into())]);
    let detail = diag::scrub(detail);
    let extra = format!("Qué falló: {what}\nDetalle: {detail}");
    let text = compose(&facts(), &current_gpu(), Kind::Error, diag::now_ms(), Some(&extra), &diag::tail(TAIL_LINES));
    let _ = write_live(&s.data, Kind::Error, &format!("{what}|{detail}"), &text);
}

/// At most this many reports are written while one run goes on.
pub const MAX_LIVE: usize = 10;

struct Live {
    /// Signatures already written this run.
    seen: Vec<String>,
    /// Written and not yet taken by the app.
    queue: Vec<Report>,
}

fn live() -> &'static Mutex<Live> {
    static L: OnceLock<Mutex<Live>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(Live { seen: Vec::new(), queue: Vec::new() }))
}

/// Write a report of this run unless the same one (`signature`) was already written, or too many were.
/// Never waits (the panic hook calls it).
fn write_live(data: &Path, kind: Kind, signature: &str, text: &str) -> Option<PathBuf> {
    let Ok(mut l) = live().try_lock() else { return None };
    let sig = format!("{}|{signature}", kind.key());
    if l.seen.contains(&sig) {
        diag::log_now(Level::Warn, "crash: repeated error, no new report", &[]);
        return None;
    }
    if l.seen.len() >= MAX_LIVE {
        return None;
    }
    l.seen.push(sig);
    let at = diag::now_ms();
    let path = write_report(data, kind, at, text).ok()?;
    let id = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    l.queue.push(Report { id, path: path.clone(), kind, text: text.to_string() });
    Some(path)
}

/// The reports written during this run since the last call (the app offers them while it runs).
pub fn take_live() -> Vec<Report> {
    live().try_lock().map(|mut l| std::mem::take(&mut l.queue)).unwrap_or_default()
}

fn current_gpu() -> String {
    gpu().try_lock().map(|g| g.clone()).unwrap_or_else(|_| default_gpu().to_string())
}

fn read_session(logs: &Path) -> Option<i64> {
    let b = std::fs::read(logs.join(session_file())).ok()?;
    let v: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
    Some(v.get("inicio").and_then(Value::as_i64).unwrap_or(0))
}

// ----------------------------------------------------------------------------------------- the hook

static IN_HOOK: AtomicBool = AtomicBool::new(false);

fn install_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // A panic inside the hook (or two threads at once): only the first one is reported.
        if !IN_HOOK.swap(true, Ordering::SeqCst) {
            on_panic(info);
            IN_HOOK.store(false, Ordering::SeqCst);
        }
        default(info);
    }));
}

fn on_panic(info: &std::panic::PanicHookInfo<'_>) {
    let thread = std::thread::current();
    let thread_name = thread.name().unwrap_or("sin nombre").to_string();
    let message = info
        .payload()
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| info.payload().downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "(sin mensaje)".into());
    let location = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_default();
    let backtrace = trim_backtrace(&std::backtrace::Backtrace::force_capture().to_string());
    diag::log_now(Level::Error, "crash: internal failure", &[("writer_thread", (thread_name == "folio-writer").into())]);
    // What the notebook writer still has queued is written now, before the process goes away. Not from
    // the writer's own thread: it would wait for itself.
    if thread_name != "folio-writer" {
        let ok = crate::writer::emergency_flush(web_time::Duration::from_secs(5));
        diag::log_now(Level::Info, "crash: pending changes written", &[("ok", ok.into())]);
    }
    let Some(s) = state().get() else { return };
    let extra = format!("Hilo: {thread_name}\nMensaje: {message}\nLugar: {location}\n\nTraza:\n{backtrace}");
    let text = compose(&facts(), &current_gpu(), Kind::Panic, diag::now_ms(), Some(&extra), &diag::tail(TAIL_LINES));
    // The same panic again (a retried change, a loop) leaves no second report.
    let signature = diag::scrub(&format!("{message}|{location}"));
    if let Some(p) = write_live(&s.data, Kind::Panic, &signature, &text) {
        diag::log_now(diag::Level::Error, "crash: report written", &[("path", p.as_path().into())]);
    }
}

/// The backtrace from the frame that panicked: the hook's own frames and the standard library's panic
/// machinery at the top are dropped.
fn trim_backtrace(bt: &str) -> String {
    let lines: Vec<&str> = bt.lines().collect();
    let is_frame = |l: &str| l.trim_start().split_once(": ").is_some_and(|(n, _)| n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty());
    let machinery = |l: &str| {
        let f = l.trim_start().split_once(": ").map(|x| x.1).unwrap_or("");
        ["folio::crash::", "std::", "core::panicking", "core::ops::function", "__rustc::", "rust_begin_unwind", "<alloc::boxed::Box<dyn"].iter().any(|p| f.starts_with(p))
    };
    // The last machinery frame among the first ones; keep from the frame after it.
    let mut cut = 0;
    for (i, l) in lines.iter().enumerate().take(80) {
        if is_frame(l) {
            if machinery(l) {
                cut = i + 1;
            } else {
                break;
            }
        }
    }
    while cut < lines.len() && !is_frame(lines[cut]) {
        cut += 1;
    }
    if cut >= lines.len() { bt.to_string() } else { lines[cut..].join("\n") }
}

// --------------------------------------------------------------------------------------- the reports

/// The text of a report, scrubbed as a whole.
pub fn compose(f: &Facts, gpu: &str, kind: Kind, at_ms: i64, extra: Option<&str>, tail: &[String]) -> String {
    let mut s = String::new();
    s.push_str("Informe de fallo de Folio\n");
    s.push_str(&format!("Qué pasó: {}\n", kind.label_es()));
    s.push_str(&format!("Fecha (UTC): {}\n", diag::utc_stamp(at_ms)));
    s.push_str(&format!("Versión: {} ({})\n", f.version, f.edition));
    s.push_str(&format!("Canal: {}\n", f.channel));
    s.push_str(&format!("Sistema: {}\n", f.system));
    s.push_str(&format!("GPU: {gpu}\n"));
    if let Some(e) = extra {
        s.push('\n');
        s.push_str(e.trim_end());
        s.push('\n');
    }
    s.push_str("\nÚltimas líneas del registro:\n");
    if tail.is_empty() {
        s.push_str("(vacío)\n");
    }
    for l in tail {
        s.push_str(l);
        s.push('\n');
    }
    s.push_str("\nEste informe no lleva texto de notas, títulos, nombres de libretas, contraseñas, claves ni audio.\n");
    diag::scrub(&s)
}

fn write_report(data: &Path, kind: Kind, at_ms: i64, text: &str) -> std::io::Result<PathBuf> {
    let dir = reports_dir(data);
    std::fs::create_dir_all(&dir)?;
    let stamp = diag::utc_stamp(at_ms).replace([':', '.'], "-");
    let path = dir.join(format!("{}-{stamp}.txt", kind.key()));
    std::fs::write(&path, text)?;
    Ok(path)
}

fn kind_of(name: &str) -> Option<Kind> {
    // Either language: the file names only depend on the installation, but reading both costs nothing.
    [Kind::Panic, Kind::Unclean, Kind::Worker, Kind::Error]
        .into_iter()
        .find(|k| folio_i18n::Lang::ALL.iter().any(|l| name.starts_with(&format!("{}-", k.key_in(*l)))))
}

/// `YYYY-MM-DDTHH-MM-SS-mmmZ` back to milliseconds.
fn stamp_ms(name: &str) -> Option<i64> {
    let s = name.split_once('-')?.1.strip_suffix(".txt")?;
    let n: Vec<i64> = s.trim_end_matches('Z').split(['-', 'T']).map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let [y, mo, d, h, mi, se, ms] = n[..] else { return None };
    let days = folio_store::queries::days_from_civil(y, mo, d);
    Some(days * 86_400_000 + h * 3_600_000 + mi * 60_000 + se * 1000 + ms)
}

/// Every report, oldest first.
pub fn list(data: &Path) -> Vec<Report> {
    let mut v: Vec<(i64, Report)> = std::fs::read_dir(reports_dir(data))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let kind = kind_of(&name)?;
            let ms = stamp_ms(&name)?;
            let text = std::fs::read_to_string(e.path()).ok()?;
            Some((ms, Report { id: name.trim_end_matches(".txt").to_string(), path: e.path(), kind, text }))
        })
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
    v.into_iter().map(|x| x.1).collect()
}

fn reports_since(data: &Path, ms: i64) -> Vec<Report> {
    list(data).into_iter().filter(|r| stamp_ms(&format!("{}.txt", r.id)).is_some_and(|t| t >= ms)).collect()
}

/// The newest report, if any (Ajustes › «Copiar el último informe»).
pub fn latest(data: &Path) -> Option<Report> {
    list(data).pop()
}

fn seen_ids(data: &Path) -> Vec<String> {
    std::fs::read(reports_dir(data).join(seen_file()))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()))
        .unwrap_or_default()
}

/// Never offer this report again.
pub fn mark_seen(data: &Path, id: &str) {
    let mut seen = seen_ids(data);
    if !seen.iter().any(|s| s == id) {
        seen.push(id.to_string());
    }
    let keep = seen.len().saturating_sub(100);
    let dir = reports_dir(data);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join(seen_file()), Value::from(seen[keep..].to_vec()).to_string());
}

/// Keep the newest [`KEEP_REPORTS`].
fn prune(data: &Path) {
    let all = list(data);
    for r in all.iter().take(all.len().saturating_sub(KEEP_REPORTS)) {
        let _ = std::fs::remove_file(&r.path);
    }
}

/// Ajustes › «Borrar registros»: the log and every report.
pub fn clear_all(data: &Path) -> std::io::Result<()> {
    diag::clear()?;
    for r in list(data) {
        std::fs::remove_file(&r.path)?;
    }
    Ok(())
}

/// The address of a new issue on the public repository with only the version and the system filled in
/// (GitHub issue forms take a field's `id` as a query parameter: «Syntax for GitHub's form schema»).
pub fn issue_url(f: &Facts) -> String {
    format!("{ISSUES_URL}?template=fallo.yml&version={}&sistema={}", encode(&format!("{} ({})", f.version, f.edition)), encode(&f.system))
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// «Linux x86_64 · Ubuntu 24.04 LTS», «macOS 14.6 · aarch64», «Windows 10.0.22631 · x86_64».
pub fn system_description() -> String {
    let arch = std::env::consts::ARCH;
    let detail = os_version();
    let name = crate::wording::system_name();
    match detail {
        Some(d) => format!("{name} {d} · {arch}"),
        None => format!("{name} · {arch}"),
    }
}

#[cfg(windows)]
fn os_version() -> Option<String> {
    #[repr(C)]
    struct OsVersionInfoW {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        csd: [u16; 128],
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfoW) -> i32;
    }
    let mut v = OsVersionInfoW { size: std::mem::size_of::<OsVersionInfoW>() as u32, major: 0, minor: 0, build: 0, platform: 0, csd: [0; 128] };
    // SAFETY: RtlGetVersion fills the struct whose size we pass; it never fails for OSVERSIONINFOW.
    let ok = unsafe { RtlGetVersion(&mut v) } == 0;
    ok.then(|| format!("{}.{}.{}", v.major, v.minor, v.build))
}

#[cfg(target_os = "macos")]
fn os_version() -> Option<String> {
    // `sw_vers -productVersion` prints «14.6.1».
    let out = std::process::Command::new("/usr/bin/sw_vers").arg("-productVersion").output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then_some(s)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn os_version() -> Option<String> {
    // os-release(5): PRETTY_NAME, e.g. «Ubuntu 24.04.1 LTS».
    let text = std::fs::read_to_string("/etc/os-release").or_else(|_| std::fs::read_to_string("/usr/lib/os-release")).ok()?;
    text.lines()
        .find_map(|l| l.strip_prefix("PRETTY_NAME="))
        .map(|v| v.trim().trim_matches('"').to_string())
        .filter(|v| !v.is_empty())
}

/// A debug build only: `FOLIO_DEBUG_ERROR=<ms>` makes a background thread panic that long after the window
/// opened: an error Folio survives, offered while it runs (`tools/ci/smoke.sh`).
pub fn debug_error_after() -> Option<web_time::Duration> {
    if !cfg!(debug_assertions) {
        return None;
    }
    std::env::var("FOLIO_DEBUG_ERROR").ok()?.trim().parse::<u64>().ok().map(web_time::Duration::from_millis)
}

/// A debug build only: `FOLIO_DEBUG_PANIC=<ms>` makes the UI thread panic that long after the window
/// opened, so the whole path (hook, report, writer, next start) is tested in CI (`tools/ci/smoke.sh`).
pub fn debug_panic_after() -> Option<web_time::Duration> {
    if !cfg!(debug_assertions) {
        return None;
    }
    std::env::var("FOLIO_DEBUG_PANIC").ok()?.trim().parse::<u64>().ok().map(web_time::Duration::from_millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts { version: "0.3.0".into(), edition: "Folio", channel: "Beta", system: "Linux Ubuntu 24.04 · x86_64".into() }
    }

    #[test]
    fn a_report_says_what_happened_and_nothing_private() {
        diag::forget(["Cuaderno de Lucía"]);
        let home = dirs::home_dir().map(|h| h.to_string_lossy().into_owned()).unwrap_or_else(|| "/home/x".into());
        let extra = format!(
            "Mensaje: no se pudo abrir \"Mi nota secreta\" en {home}/datos/Cuaderno de Lucía.db\nTraza:\n   0: folio::page at {home}/.cargo/registry/src/x.rs:1"
        );
        let text = compose(&facts(), "wgpu (GPUI)", Kind::Panic, 0, Some(&extra), &["línea 1".into(), "línea 2".into()]);
        assert!(text.starts_with("Informe de fallo de Folio\nQué pasó: Error interno de Folio\n"), "{text}");
        for want in ["Versión: 0.3.0 (Folio)", "Canal: Beta", "Sistema: Linux Ubuntu 24.04 · x86_64", "GPU: wgpu (GPUI)", "línea 2"] {
            assert!(text.contains(want), "{want} missing in {text}");
        }
        assert!(!text.contains("Mi nota secreta"));
        assert!(!text.contains("Cuaderno de Lucía"));
        if dirs::home_dir().is_some() {
            assert!(!text.contains(&home), "{text}");
        }
    }

    #[test]
    fn the_previous_run_is_read_from_the_marker_and_reports_are_offered_once() {
        let d = tempfile::TempDir::new().unwrap();
        let data = d.path();
        assert!(list(data).is_empty());
        // A run that panicked: its marker is still there and a panic report was written after it started.
        let logs = logs_dir(data);
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join(session_file()), r#"{"inicio": 1000}"#).unwrap();
        let p = write_report(data, Kind::Panic, 5000, "informe").unwrap();
        write_report(data, Kind::Worker, 3000, "motor").unwrap();
        assert_eq!(read_session(&logs), Some(1000));
        let r = reports_since(data, 1000);
        assert_eq!(r.iter().map(|r| r.kind).collect::<Vec<_>>(), [Kind::Worker, Kind::Panic]);
        assert_eq!(latest(data).unwrap().path, p);
        assert_eq!(latest(data).unwrap().text, "informe");
        // An older panic (before the session) is not this run's.
        assert!(reports_since(data, 6000).is_empty());
        mark_seen(data, &r[1].id);
        mark_seen(data, &r[1].id);
        assert_eq!(seen_ids(data), [r[1].id.clone()]);
        clear_all(data).unwrap();
        assert!(list(data).is_empty());
    }

    #[test]
    fn errors_while_running_are_written_once_and_handed_to_the_app() {
        let d = tempfile::TempDir::new().unwrap();
        let a = write_live(d.path(), Kind::Error, "guardar|disco lleno", "uno").unwrap();
        assert!(write_live(d.path(), Kind::Error, "guardar|disco lleno", "otra vez").is_none(), "the same error twice");
        std::thread::sleep(web_time::Duration::from_millis(2));
        let b = write_live(d.path(), Kind::Panic, "otro|x.rs:1:1", "dos").unwrap();
        let taken = take_live();
        let mine: Vec<_> = taken.iter().filter(|r| r.path == a || r.path == b).collect();
        assert_eq!(mine.len(), 2);
        assert_eq!(mine[0].kind, Kind::Error);
        assert_eq!(mine[0].text, "uno");
        assert!(take_live().iter().all(|r| r.path != a), "taken once");
        assert_eq!(list(d.path()).len(), 2);
    }

    #[test]
    fn file_names_round_trip_their_time() {
        let name = format!("fallo-{}.txt", diag::utc_stamp(1_765_450_861_123).replace([':', '.'], "-"));
        assert_eq!(stamp_ms(&name), Some(1_765_450_861_123));
        assert_eq!(kind_of(&name), Some(Kind::Panic));
        assert_eq!(kind_of("otro.txt"), None);
    }

    #[test]
    fn the_issue_address_carries_only_version_and_system() {
        let u = issue_url(&facts());
        assert_eq!(u, "https://github.com/Minealex2001/Folio-Phoenix/issues/new?template=fallo.yml&version=0.3.0%20%28Folio%29&sistema=Linux%20Ubuntu%2024.04%20%C2%B7%20x86_64");
    }

    #[test]
    fn the_backtrace_starts_where_it_panicked() {
        let bt = "   0: folio::crash::on_panic\n             at x.rs:1\n   1: std::panicking::panic_with_hook\n   2: __rustc::rust_begin_unwind\n   3: core::panicking::panic_fmt\n   4: folio::main::{closure#4}\n             at main.rs:3\n   5: std::rt::lang_start\n";
        assert_eq!(trim_backtrace(bt), "   4: folio::main::{closure#4}\n             at main.rs:3\n   5: std::rt::lang_start");
        assert_eq!(trim_backtrace("disabled backtrace"), "disabled backtrace");
    }

    #[test]
    fn this_system_is_described() {
        let s = system_description();
        assert!(s.contains(std::env::consts::ARCH), "{s}");
        assert!(s.starts_with(crate::wording::system_name()), "{s}");
        if cfg!(windows) {
            assert!(s.contains(" 10.0."), "{s}");
        }
    }
}
