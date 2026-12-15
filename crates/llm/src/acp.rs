//! GitHub Copilot through the Agent Client Protocol (ACP): Folio starts the user's own Copilot CLI
//! (`copilot --acp --stdio`), which uses the sign-in the user already made with `copilot login` (a company licence
//! included), and asks it in one session per question. Folio never reads or handles the GitHub token.
//!
//! Official references read (2026-12-15):
//! - <https://docs.github.com/en/copilot/reference/copilot-cli-reference/acp-server> — `copilot --acp --stdio`
//!   («public preview»), NDJSON over stdio, stdout only carries the protocol, the server ends when stdin closes;
//!   `--available-tools` / `--excluded-tools` apply to every session.
//! - <https://agentclientprotocol.com/protocol/overview>, `/initialization`, `/session-setup`, `/prompt-turn`,
//!   `/tool-calls`: JSON-RPC 2.0; `initialize` (`protocolVersion` 1, `clientCapabilities` — capabilities left out are
//!   unsupported, so the agent never asks Folio to read or write files or to run a terminal), `session/new` (`cwd`
//!   absolute, `mcpServers`), `session/prompt` (content blocks; result `stopReason`: `end_turn`, `max_tokens`,
//!   `max_turn_requests`, `refusal`, `cancelled`), `session/update` notifications (`agent_message_chunk`,
//!   `agent_thought_chunk`…), `session/request_permission` (answered `{"outcome":{"outcome":"cancelled"}}`: Folio
//!   allows nothing) and `session/cancel`.
//! - <https://docs.github.com/en/copilot/how-tos/copilot-cli/set-up-copilot-cli/authenticate-copilot-cli> and
//!   `copilot login --help` (1.0.126): the browser flow stores the token in the system credential store.
//! - `copilot help acp` (1.0.126): a client that is not a person-driven editor is treated as automation unless it
//!   says `clientCapabilities._meta["github.com/copilot"].interactive`; Folio says `true` (a person asks in Quill).
//! - `copilot help billing`: every question uses the user's Copilot AI credits or premium requests.
//!
//! Seen with Copilot CLI 1.0.126 without a sign-in: `initialize` answers `authMethods: [{id: "copilot-login", …}]`
//! and `session/new` answers the error `-32000 «Authentication required»` (reported as [`ErrorKind::Auth`]).
//!
//! Copilot is an agent with its own tools (shell, files, web). Quill only asks it questions: it starts with
//! `--available-tools` and no tool named (none offered to the model), in an empty folder of its own as the working
//! directory, with no file or terminal capability, and every permission request refused. Quill's own tools (search
//! the notebook, change pages) are not offered to it: the first round answers `ToolsUnsupported` and Quill asks
//! again with the passages it found itself (as for a model without tools).

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::types::*;

/// ACP version Folio speaks.
const PROTOCOL_VERSION: u64 = 1;

/// Where Folio looks for the Copilot CLI, after `FOLIO_COPILOT_CLI` and the `PATH`: the usual install places that a
/// program opened from the desktop may not have in its `PATH` (macOS gives apps a short one).
fn extra_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(h) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from) {
        v.push(h.join(".local").join("bin"));
        v.push(h.join(".npm-global").join("bin"));
        v.push(h.join("AppData").join("Roaming").join("npm"));
        v.push(h.join("AppData").join("Local").join("Microsoft").join("WinGet").join("Links"));
    }
    v.push(PathBuf::from("/opt/homebrew/bin"));
    v.push(PathBuf::from("/usr/local/bin"));
    v
}

fn names() -> &'static [&'static str] {
    if cfg!(windows) { &["copilot.exe", "copilot.cmd", "copilot.bat"] } else { &["copilot"] }
}

/// The Copilot CLI to start: `FOLIO_COPILOT_CLI`, then the `PATH`, then the usual install folders. `None`: not
/// installed (or not where Folio can find it).
pub fn find_cli() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("FOLIO_COPILOT_CLI").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(p);
    }
    let path = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default();
    path.into_iter().chain(extra_dirs()).flat_map(|d| names().iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

/// The command for `cli` with `args`: a `.cmd`/`.bat` (an npm install on Windows) goes through `cmd /C`.
fn command(cli: &Path, args: &[String]) -> Command {
    let script = cli.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    let mut c = if script {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(cli);
        c
    } else {
        Command::new(cli)
    };
    c.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// The GitHub host of a GitHub Enterprise Cloud with data residency, as the user types it («empresa.ghe.com»,
/// «https://empresa.ghe.com/»): `https://<host>`, or `None` if it is not a bare host name. Empty: github.com
/// (`Some("")`).
///
/// `copilot login --help` (1.0.126): «Use --host to authenticate with a GitHub Enterprise Cloud instance that uses
/// data residency (e.g., https://example.ghe.com)»; `copilot help environment`: `COPILOT_GH_HOST` is «GitHub
/// hostname used only by Copilot CLI for authentication and API requests» (e.g. «mycompany.ghe.com»). Docs:
/// <https://docs.github.com/en/enterprise-cloud@latest/admin/data-residency/about-github-enterprise-cloud-with-data-residency>.
pub fn normalize_host(typed: &str) -> Option<String> {
    let t = typed.trim();
    let t = t.strip_prefix("https://").unwrap_or(t).trim_end_matches('/');
    if t.is_empty() || t.eq_ignore_ascii_case("github.com") {
        return Some(String::new());
    }
    let ok = t.len() <= 253
        && t.contains('.')
        && t.split('.').all(|l| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
    ok.then(|| format!("https://{}", t.to_ascii_lowercase()))
}

/// The bare host name of a normalized host URL (what `COPILOT_GH_HOST` takes).
fn host_name(url: &str) -> &str {
    url.strip_prefix("https://").unwrap_or(url).trim_end_matches('/')
}

/// Starts `copilot login` (the browser sign-in; the token goes to the system credential store, never through
/// Folio), on github.com or on `host` (a GitHub Enterprise Cloud with data residency, from [`normalize_host`]).
/// Returns the process: it ends when the sign-in is done (exit status 0) or fails.
pub fn start_login(cli: &Path, host: &str) -> std::io::Result<Child> {
    let mut args = vec!["login".to_string(), "--web-flow".to_string()];
    if !host.is_empty() {
        args.push("--host".into());
        args.push(host.to_string());
    }
    command(cli, &args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
}

/// GitHub Copilot through its CLI's ACP server. `cfg.base_url`: the GitHub host for a GitHub Enterprise Cloud with
/// data residency (`https://empresa.ghe.com`, [`normalize_host`]); empty: github.com.
pub struct CopilotAcp {
    cfg: ProviderConfig,
    cli: Option<PathBuf>,
}

impl CopilotAcp {
    pub fn new(cfg: ProviderConfig) -> Self {
        Self { cfg, cli: None }
    }

    /// With this CLI rather than the one found (tests).
    pub fn with_cli(cfg: ProviderConfig, cli: PathBuf) -> Self {
        Self { cfg, cli: Some(cli) }
    }

    fn cli(&self) -> Result<PathBuf, LlmError> {
        self.cli.clone().or_else(find_cli).ok_or_else(|| LlmError::new(ErrorKind::Engine, NOT_INSTALLED))
    }

    fn start(&self) -> Result<Session, LlmError> {
        let cli = self.cli()?;
        let mut args = vec!["--acp".to_string(), "--stdio".to_string(), "--available-tools".to_string(), "--no-auto-update".to_string()];
        let model = self.cfg.model.trim();
        if !model.is_empty() && model != DEFAULT_MODEL {
            args.push("--model".into());
            args.push(model.into());
        }
        let host = host_name(self.cfg.base_url.trim());
        Session::start(&cli, &args, (!host.is_empty()).then_some(host), self.cfg.timeout)
    }
}

/// What the model picker offers when Copilot lists none: Copilot's own choice (its default or «auto»).
pub const DEFAULT_MODEL: &str = "default";

const NOT_INSTALLED: &str =
    "No encuentro GitHub Copilot CLI en este equipo. Instálalo y vuelve a intentarlo.";
const NOT_SIGNED_IN: &str = "GitHub Copilot no tiene la sesión iniciada en este equipo. Inicia sesión en Ajustes › Quill.";

impl ChatProvider for CopilotAcp {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Copilot
    }

    fn egress(&self) -> Egress {
        Egress::Cloud { provider: ProviderKind::Copilot }
    }

    fn model(&self) -> &str {
        &self.cfg.model
    }

    fn chat(&self, req: &ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError> {
        if !req.tools.is_empty() {
            // Quill asks again without its tools (see the module docs).
            return Err(LlmError::new(ErrorKind::ToolsUnsupported, "Copilot responde sin las herramientas de Quill."));
        }
        if cancel.is_cancelled() {
            return Err(LlmError::cancelled());
        }
        let mut s = self.start()?;
        let sid = s.open(cancel)?;
        let started = Instant::now();
        let mut ttft = None;
        let mut on_update = |u: &Value| {
            let kind = u.get("sessionUpdate").and_then(Value::as_str).unwrap_or("");
            let text = u.pointer("/content/text").and_then(Value::as_str).unwrap_or("");
            match kind {
                "agent_message_chunk" if !text.is_empty() => {
                    ttft.get_or_insert_with(|| started.elapsed().as_millis() as u64);
                    on_event(ChatEvent::Token(text.to_string()));
                }
                "agent_thought_chunk" if !text.is_empty() => on_event(ChatEvent::Reasoning(text.to_string())),
                _ => {}
            }
        };
        let prompt = json!([{ "type": "text", "text": flatten(&req.messages) }]);
        let stop = s.call("session/prompt", json!({ "sessionId": sid, "prompt": prompt }), cancel, Some(&sid), &mut on_update)?;
        let reason = stop.get("stopReason").and_then(Value::as_str).unwrap_or("end_turn");
        match reason {
            "cancelled" => Err(LlmError::cancelled()),
            "refusal" => Err(LlmError::new(ErrorKind::BadRequest, "GitHub Copilot no quiso responder a esta pregunta.")),
            _ => Ok(ChatDone { usage: None, ttft_ms: ttft, truncated: matches!(reason, "max_tokens" | "max_turn_requests"), tool_calls: Vec::new() }),
        }
    }

    /// The models Copilot offers to this account (`configOptions` of category `model`, or the older `models`
    /// list); empty when it names none (the picker then offers Copilot's own choice).
    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        let mut s = self.start()?;
        let cancel = CancelToken::new();
        let r = s.call("session/new", json!({ "cwd": s.cwd_str(), "mcpServers": [] }), &cancel, None, &mut |_| {})?;
        Ok(models_of(&r))
    }
}

/// The model ids a `session/new` result offers.
pub fn models_of(r: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(opts) = r.get("configOptions").and_then(Value::as_array) {
        for o in opts.iter().filter(|o| o.get("category").and_then(Value::as_str) == Some("model")) {
            collect_values(o.get("options"), &mut out);
        }
    }
    if out.is_empty() {
        for m in r.pointer("/models/availableModels").and_then(Value::as_array).into_iter().flatten() {
            if let Some(id) = m.get("modelId").and_then(Value::as_str) {
                out.push(id.to_string());
            }
        }
    }
    out.dedup();
    out
}

fn collect_values(v: Option<&Value>, out: &mut Vec<String>) {
    for o in v.and_then(Value::as_array).into_iter().flatten() {
        if let Some(val) = o.get("value").and_then(Value::as_str) {
            out.push(val.to_string());
        } else if o.get("options").is_some() {
            collect_values(o.get("options"), out); // a group
        }
    }
}

/// The whole conversation as one prompt: Quill's instructions, then the earlier turns, then the question (each
/// question is a new ACP session, so nothing is kept on Copilot's side between them).
pub fn flatten(messages: &[Message]) -> String {
    let mut sys = Vec::new();
    let mut turns = Vec::new();
    for m in messages {
        let text = m.content.trim();
        if text.is_empty() {
            continue;
        }
        match m.role {
            Role::System => sys.push(text.to_string()),
            Role::User => turns.push(format!("Usuario:\n{text}")),
            Role::Assistant => turns.push(format!("Quill:\n{text}")),
            Role::Tool => turns.push(format!("Resultado de una herramienta:\n{text}")),
        }
    }
    let mut out = String::new();
    if !sys.is_empty() {
        out.push_str("<instrucciones>\n");
        out.push_str(&sys.join("\n\n"));
        out.push_str("\n</instrucciones>\n\nResponde como Quill, solo con lo que piden estas instrucciones y sin usar herramientas.\n\n");
    }
    if turns.len() > 1 {
        out.push_str("<conversacion>\n");
        out.push_str(&turns[..turns.len() - 1].join("\n\n"));
        out.push_str("\n</conversacion>\n\n");
    }
    if let Some(last) = turns.last() {
        out.push_str(last);
    }
    out
}

/// One running `copilot --acp --stdio`, in its own empty working folder (removed when dropped).
struct Session {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    next_id: u64,
    timeout: Duration,
    cwd: tempfile::TempDir,
}

/// Spawn, trying again for a moment when Linux says «Text file busy» (ETXTBSY): the CLI was just written (an
/// update in progress, or a test's stand-in) and another thread's fork still held it open for writing.
fn spawn_retrying(cmd: &mut Command) -> std::io::Result<std::process::Child> {
    let mut tries = 0;
    loop {
        match cmd.spawn() {
            Err(e) if cfg!(unix) && e.raw_os_error() == Some(26) && tries < 10 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(30));
            }
            r => return r,
        }
    }
}

impl Session {
    fn start(cli: &Path, args: &[String], host: Option<&str>, timeout: Duration) -> Result<Self, LlmError> {
        let cwd = tempfile::Builder::new().prefix("folio-copilot-").tempdir().map_err(|_| LlmError::new(ErrorKind::Engine, "No se pudo preparar una carpeta temporal para Copilot."))?;
        let mut cmd = command(cli, args);
        if let Some(h) = host {
            // the user's GitHub Enterprise Cloud (data residency), for this process only
            cmd.env("COPILOT_GH_HOST", h);
        }
        cmd.current_dir(cwd.path()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = spawn_retrying(&mut cmd)
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => LlmError::new(ErrorKind::Engine, NOT_INSTALLED),
                _ => LlmError::new(ErrorKind::Engine, "No se pudo abrir GitHub Copilot CLI."),
            })?;
        let stdout = child.stdout.take().ok_or_else(|| LlmError::new(ErrorKind::Engine, "No se pudo abrir GitHub Copilot CLI."))?;
        let stdin = child.stdin.take();
        let (tx, lines) = channel();
        std::thread::Builder::new()
            .name("folio-copilot-acp".into())
            .spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| LlmError::new(ErrorKind::Engine, "No se pudo abrir GitHub Copilot CLI."))?;
        let mut s = Self { child, stdin, lines, next_id: 0, timeout, cwd };
        let cancel = CancelToken::new();
        let init = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "clientCapabilities": { "_meta": { "github.com/copilot": { "interactive": true } } },
            "clientInfo": { "name": "folio", "title": "Folio", "version": env!("CARGO_PKG_VERSION") },
        });
        s.call("initialize", init, &cancel, None, &mut |_| {})?;
        Ok(s)
    }

    fn cwd_str(&self) -> String {
        self.cwd.path().to_string_lossy().into_owned()
    }

    /// A new session in the empty folder, with no MCP servers.
    fn open(&mut self, cancel: &CancelToken) -> Result<String, LlmError> {
        let r = self.call("session/new", json!({ "cwd": self.cwd_str(), "mcpServers": [] }), cancel, None, &mut |_| {})?;
        r.get("sessionId").and_then(Value::as_str).map(str::to_string).ok_or_else(garbled)
    }

    fn send(&mut self, v: &Value) -> Result<(), LlmError> {
        let stdin = self.stdin.as_mut().ok_or_else(gone)?;
        let mut line = v.to_string();
        line.push('\n');
        stdin.write_all(line.as_bytes()).and_then(|_| stdin.flush()).map_err(|_| gone())
    }

    /// Sends a request and waits for its answer, handing `session/update`s to `on_update` and refusing whatever the
    /// agent asks of Folio. `session`: the session to cancel if `cancel` is set (a prompt).
    fn call(&mut self, method: &str, params: Value, cancel: &CancelToken, session: Option<&str>, on_update: &mut dyn FnMut(&Value)) -> Result<Value, LlmError> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        let mut idle = Instant::now();
        let mut cancel_sent: Option<Instant> = None;
        loop {
            if cancel.is_cancelled() {
                match (session, cancel_sent) {
                    (Some(sid), None) => {
                        let _ = self.send(&json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": sid } }));
                        cancel_sent = Some(Instant::now());
                    }
                    // the agent did not end the turn in time: it is stopped
                    (Some(_), Some(at)) if at.elapsed() > Duration::from_secs(2) => return Err(LlmError::cancelled()),
                    (None, _) => return Err(LlmError::cancelled()),
                    _ => {}
                }
            }
            let line = match self.lines.recv_timeout(Duration::from_millis(100)) {
                Ok(l) => l,
                Err(RecvTimeoutError::Timeout) => {
                    if idle.elapsed() > self.timeout {
                        return Err(LlmError::new(ErrorKind::Network, "GitHub Copilot tardó demasiado en responder."));
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return Err(gone()),
            };
            idle = Instant::now();
            let Ok(msg) = serde_json::from_str::<Value>(line.trim()) else { continue };
            match (msg.get("id"), msg.get("method").and_then(Value::as_str)) {
                // a notification
                (None, Some("session/update")) => {
                    if let Some(u) = msg.pointer("/params/update") {
                        on_update(u);
                    }
                }
                (None, _) => {}
                // a request from the agent: nothing is allowed, nothing else is offered
                (Some(rid), Some(m)) => {
                    let reply = if m == "session/request_permission" {
                        json!({ "jsonrpc": "2.0", "id": rid, "result": { "outcome": { "outcome": "cancelled" } } })
                    } else {
                        json!({ "jsonrpc": "2.0", "id": rid, "error": { "code": -32601, "message": "Folio no ofrece este método" } })
                    };
                    self.send(&reply)?;
                }
                // the answer to our request
                (Some(rid), None) if rid.as_u64() == Some(id) => {
                    if let Some(e) = msg.get("error") {
                        return Err(rpc_error(e));
                    }
                    return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
                }
                (Some(_), None) => {}
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Closing stdin ends the server (documented); then make sure.
        self.stdin = None;
        let until = Instant::now() + Duration::from_millis(500);
        while Instant::now() < until {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn gone() -> LlmError {
    LlmError::new(ErrorKind::Engine, "GitHub Copilot CLI se cerró sin responder.")
}

fn garbled() -> LlmError {
    LlmError::new(ErrorKind::Server, "GitHub Copilot respondió algo que Folio no entiende.")
}

/// A JSON-RPC error from the agent: «Authentication required» (-32000) means no sign-in.
fn rpc_error(e: &Value) -> LlmError {
    let code = e.get("code").and_then(Value::as_i64).unwrap_or(0);
    let msg = e.get("message").and_then(Value::as_str).unwrap_or("").to_lowercase();
    if code == -32000 || msg.contains("auth") || msg.contains("login") || msg.contains("sign in") {
        return LlmError::new(ErrorKind::Auth, NOT_SIGNED_IN);
    }
    if msg.contains("rate") || msg.contains("quota") || msg.contains("limit") {
        return LlmError::new(ErrorKind::RateLimit, "GitHub Copilot pide esperar: se llegó al límite de uso de tu cuenta.");
    }
    if msg.contains("model") {
        return LlmError::new(ErrorKind::ModelNotFound, "GitHub Copilot no ofrece ese modelo a tu cuenta.");
    }
    LlmError::new(ErrorKind::Server, "GitHub Copilot devolvió un error.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(role: Role, c: &str) -> Message {
        Message { role, content: c.into(), ..Default::default() }
    }

    #[test]
    fn the_conversation_goes_as_one_prompt() {
        let p = flatten(&[msg(Role::System, "Eres Quill."), msg(Role::User, "Hola"), msg(Role::Assistant, "Hola, dime."), msg(Role::User, "¿Qué hay hoy?")]);
        assert!(p.starts_with("<instrucciones>\nEres Quill.\n</instrucciones>"));
        assert!(p.contains("<conversacion>\nUsuario:\nHola\n\nQuill:\nHola, dime.\n</conversacion>"));
        assert!(p.ends_with("Usuario:\n¿Qué hay hoy?"));
        assert_eq!(flatten(&[msg(Role::User, "solo")]), "Usuario:\nsolo");
    }

    #[test]
    fn models_from_config_options_or_the_older_list() {
        let r = json!({"sessionId":"s","configOptions":[
            {"id":"mode","category":"mode","options":[{"value":"ask"}]},
            {"id":"model","category":"model","type":"select","currentValue":"a","options":[{"value":"a","name":"A"},{"group":"g","name":"G","options":[{"value":"b"}]}]}]});
        assert_eq!(models_of(&r), ["a", "b"]);
        let r = json!({"sessionId":"s","models":{"currentModelId":"x","availableModels":[{"modelId":"x","name":"X"},{"modelId":"y"}]}});
        assert_eq!(models_of(&r), ["x", "y"]);
        assert!(models_of(&json!({"sessionId":"s"})).is_empty());
    }

    #[test]
    fn enterprise_hosts() {
        assert_eq!(normalize_host("").as_deref(), Some(""));
        assert_eq!(normalize_host(" github.com ").as_deref(), Some(""));
        assert_eq!(normalize_host("Empresa.ghe.com").as_deref(), Some("https://empresa.ghe.com"));
        assert_eq!(normalize_host("https://empresa.ghe.com/").as_deref(), Some("https://empresa.ghe.com"));
        assert_eq!(normalize_host("https://empresa.ghe.com/login"), None);
        assert_eq!(normalize_host("http://empresa.ghe.com"), None);
        assert_eq!(normalize_host("empresa"), None);
        assert_eq!(normalize_host("a b.ghe.com"), None);
        assert_eq!(host_name("https://empresa.ghe.com"), "empresa.ghe.com");
    }

    #[test]
    fn errors_say_what_to_do() {
        assert_eq!(rpc_error(&json!({"code":-32000,"message":"Authentication required"})).kind, ErrorKind::Auth);
        assert_eq!(rpc_error(&json!({"code":-32603,"message":"Rate limit exceeded"})).kind, ErrorKind::RateLimit);
        assert_eq!(rpc_error(&json!({"code":-32603,"message":"boom"})).kind, ErrorKind::Server);
    }

    /// A stand-in agent written in shell: answers `initialize`, `session/new`, asks for a permission (which Folio
    /// must refuse), streams two chunks and ends the turn.
    #[cfg(unix)]
    #[test]
    fn a_question_streams_its_answer_and_refuses_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let script = dir.path().join("copilot");
        std::fs::write(
            &script,
            format!(
                r#"#!/bin/sh
echo "$@" > "{log}.args"
echo "$COPILOT_GH_HOST" > "{log}.host"
read l; echo '{{"jsonrpc":"2.0","id":0,"result":{{"protocolVersion":1,"agentCapabilities":{{}},"authMethods":[]}}}}'
read l; echo '{{"jsonrpc":"2.0","id":1,"result":{{"sessionId":"s1"}}}}'
read -r l; printf "%s\\n" "$l" > "{log}.prompt"
echo '{{"jsonrpc":"2.0","id":99,"method":"session/request_permission","params":{{"sessionId":"s1","toolCall":{{"toolCallId":"c"}},"options":[{{"optionId":"ok","kind":"allow_once"}}]}}}}'
read -r l; printf "%s\\n" "$l" > "{log}.perm"
echo '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"Hola, "}}}}}}}}'
echo '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"mundo"}}}}}}}}'
echo '{{"jsonrpc":"2.0","id":2,"result":{{"stopReason":"end_turn"}}}}'
read l
"#,
                log = log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let cfg = ProviderConfig { kind: ProviderKind::Copilot, base_url: "https://empresa.ghe.com".into(), model: "gpt-x".into(), api_key: None, timeout: Duration::from_secs(10) };
        let p = CopilotAcp::with_cli(cfg, script.clone());
        let mut out = String::new();
        let req = ChatRequest { messages: vec![msg(Role::System, "Eres Quill."), msg(Role::User, "Hola")], ..Default::default() };
        let done = p.chat(&req, &CancelToken::new(), &mut |e| if let ChatEvent::Token(t) = e { out.push_str(&t) }).unwrap();
        assert_eq!(out, "Hola, mundo");
        assert!(!done.truncated);
        let perm: Value = serde_json::from_str(&std::fs::read_to_string(format!("{}.perm", log.display())).unwrap()).unwrap();
        assert_eq!(perm["id"], 99);
        assert_eq!(perm["result"]["outcome"]["outcome"], "cancelled");
        let prompt: Value = serde_json::from_str(&std::fs::read_to_string(format!("{}.prompt", log.display())).unwrap()).unwrap();
        assert_eq!(prompt["method"], "session/prompt");
        assert!(prompt["params"]["prompt"][0]["text"].as_str().unwrap().ends_with("Usuario:\nHola"));
        let args = std::fs::read_to_string(format!("{}.args", log.display())).unwrap();
        assert_eq!(args.trim(), "--acp --stdio --available-tools --no-auto-update --model gpt-x");
        assert_eq!(std::fs::read_to_string(format!("{}.host", log.display())).unwrap().trim(), "empresa.ghe.com");
        // Quill's own tools are not offered: it asks again without them
        let with_tools = ChatRequest { tools: vec![ToolSpec { name: "x".into(), description: String::new(), parameters: json!({}) }], ..Default::default() };
        assert_eq!(p.chat(&with_tools, &CancelToken::new(), &mut |_| {}).unwrap_err().kind, ErrorKind::ToolsUnsupported);
    }

    #[cfg(unix)]
    #[test]
    fn without_a_sign_in_it_says_so() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("copilot");
        std::fs::write(
            &script,
            "#!/bin/sh\nread l; echo '{\"jsonrpc\":\"2.0\",\"id\":0,\"result\":{\"protocolVersion\":1,\"authMethods\":[{\"id\":\"copilot-login\"}]}}'\nread l; echo '{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{\"code\":-32000,\"message\":\"Authentication required\"}}'\nread l\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let cfg = ProviderConfig { kind: ProviderKind::Copilot, base_url: String::new(), model: String::new(), api_key: None, timeout: Duration::from_secs(10) };
        let e = CopilotAcp::with_cli(cfg, script.clone()).chat(&ChatRequest { messages: vec![msg(Role::User, "hola")], ..Default::default() }, &CancelToken::new(), &mut |_| {}).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Auth);
        let cfg = ProviderConfig { kind: ProviderKind::Copilot, base_url: String::new(), model: String::new(), api_key: None, timeout: Duration::from_secs(10) };
        assert_eq!(CopilotAcp::with_cli(cfg, "/no/existe/copilot".into()).list_models().unwrap_err().kind, ErrorKind::Engine);
    }
}
