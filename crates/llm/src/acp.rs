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
//! Copilot is an agent with its own tools (shell, files, web). By default Quill only asks it questions: it starts with
//! `--available-tools=` (an empty list: no tool reaches the model) and `--disable-builtin-mcps`, in an empty folder of
//! its own as the working directory, with no file or terminal capability, and every permission request refused.
//! Quill's own tools (search the notebook, change pages) are not offered to it: the first round answers
//! `ToolsUnsupported` and Quill asks again with the passages it found itself (as for a model without tools).
//!
//! Seen with Copilot CLI 1.0.126 and a stand-in model (BYOK, `COPILOT_PROVIDER_BASE_URL`), 2026-12-15:
//! `--available-tools` followed by another flag (what Folio passed before) does **not** restrict anything: the model
//! got `bash`, `view`, `create`, `edit`, `web_fetch`… The value has to be attached (`--available-tools=`).
//! `--available-tools=<a>,<b>` keeps only the tools of the MCP servers named `a` and `b` (a server's tools reach the
//! model as `<server>-<tool>`), built-in tools included in the filter.
//!
//! With [`AcpTools`] («Dejar que Copilot use herramientas», off by default) `session/new` carries the MCP servers the
//! app passes (the external servers enabled for Quill and Quill's own tools, served for the question by a private
//! Folio server on 127.0.0.1 with a random token: the app's `quill/copilot_bridge.rs`) and only their tools are
//! available; Copilot's shell and file tools stay off. While Folio's server serves a call (it may wait for the user on
//! a permission card) [`AcpTools::busy`] is above zero and Copilot's silence does not count as a timeout.
//!
//! The user's own Copilot configuration: «MCP servers from different sources are merged in priority order (highest
//! first). When servers share a name, the higher-priority source takes precedence», with `~/.copilot/mcp-config.json`
//! last (<https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-command-reference>, «MCP server
//! loading priority», read 2026-12-16; the page does not say where the `mcpServers` of ACP `session/new` rank). Ajustes
//! offers `copilot mcp add … folio …` to connect Folio's external server to Copilot, so a server named `folio` may be in
//! that file: Quill's bridge is named `folioquill` (`folio_quill::prompt::AGENT_SERVER`) so it never shares a name,
//! `--available-tools=` lists only the servers Folio passes, and `--disable-mcp-server=folio` («Disable a specific MCP
//! server», same page) keeps the user's one from even being connected during Quill's questions. Every `session/request_permission` goes to
//! [`AcpTools::on_permission`] (the app shows Quill's permission card and answers with one of the options the agent
//! offered: `allow_once`, `allow_always` only if offered, `reject_once`), and `tool_call` / `tool_call_update`
//! notifications to [`AcpTools::on_tool`]. Seen with 1.0.126: Copilot asks before every MCP tool call, with the
//! options `allow_once`, `allow_always`, `reject_once`; its `tool_call` title is `<server>-<tool>`, the permission's
//! is the tool's MCP `title` if it has one, else its bare name (the call id links both, so Folio takes the name from
//! the `tool_call`). Seen with the real CLI 1.0.127 against `folio_mcp`'s server, 2026-12-16 (BYOK stand-in model):
//! the order is `tool_call` → `session/request_permission` → the MCP `tools/call`; Copilot speaks the 2026-07-28 era
//! (`server/discover`) and puts the ACP call id in the call's `params._meta["com.github.copilot/toolCallId"]`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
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

/// The `PATH` of the user's login shell (what a terminal sees), on macOS and Linux. A program opened from the
/// Dock, Finder or a desktop launcher gets a short `PATH` (`/usr/bin:/bin:/usr/sbin:/sbin` on macOS), without
/// Homebrew, nvm, Volta… The Copilot CLI installed with npm is a Node.js script (`#!/usr/bin/env node`, Node 22 or
/// later: <https://docs.github.com/en/copilot/how-tos/copilot-cli/set-up-copilot-cli/install-copilot-cli>), so
/// with that `PATH` it ends at once (exit code 127) although it works in the terminal. Asked once (`$SHELL -i -l
/// -c`, as editors do), at most 3 s; empty if the shell does not answer.
#[cfg(unix)]
fn login_shell_path() -> Vec<PathBuf> {
    static CACHE: std::sync::OnceLock<Vec<PathBuf>> = std::sync::OnceLock::new();
    CACHE
        .get_or_init(|| {
            let started = Instant::now();
            let shell = std::env::var_os("SHELL")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute() && p.is_file())
                .or_else(|| ["/bin/zsh", "/bin/bash"].iter().map(PathBuf::from).find(|p| p.is_file()));
            let Some(shell) = shell else { return Vec::new() };
            const MARK: &str = "__FOLIO_PATH__";
            let mut cmd = Command::new(&shell);
            cmd.args(["-i", "-l", "-c", &format!("printf '{MARK}%s{MARK}' \"$PATH\"")]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
            let Ok(mut child) = cmd.spawn() else { return Vec::new() };
            let Some(mut out) = child.stdout.take() else { return Vec::new() };
            let reader = std::thread::spawn(move || {
                let mut s = String::new();
                let _ = std::io::Read::read_to_string(&mut out, &mut s);
                s
            });
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if started.elapsed() < Duration::from_secs(3) => std::thread::sleep(Duration::from_millis(20)),
                    _ => {
                        let _ = child.kill();
                        let _ = child.wait();
                        break;
                    }
                }
            }
            let text = reader.join().unwrap_or_default();
            let dirs: Vec<PathBuf> = text
                .split(MARK)
                .nth(1)
                .map(|p| std::env::split_paths(p).filter(|d| d.is_absolute()).collect())
                .unwrap_or_default();
            folio_log::debug("llm: login shell PATH read", &[("dirs", dirs.len().into()), ("ms", folio_log::since(started))]);
            dirs
        })
        .clone()
}

#[cfg(not(unix))]
fn login_shell_path() -> Vec<PathBuf> {
    Vec::new()
}

/// Where to look for the CLI and what its `PATH` is: the login shell's `PATH`, then Folio's own, then the usual
/// install folders, without repeats.
fn search_dirs() -> Vec<PathBuf> {
    let own = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default();
    let mut out: Vec<PathBuf> = Vec::new();
    for d in login_shell_path().into_iter().chain(own).chain(extra_dirs()) {
        if !d.as_os_str().is_empty() && !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// The `PATH` the CLI starts with: its own folder first (an npm install keeps `node` next to it), then
/// [`search_dirs`].
fn child_path(cli: &Path) -> Option<std::ffi::OsString> {
    let mut dirs = Vec::new();
    if let Some(parent) = cli.parent().filter(|p| !p.as_os_str().is_empty()) {
        dirs.push(parent.to_path_buf());
    }
    dirs.extend(search_dirs().into_iter().filter(|d| Some(d.as_path()) != cli.parent()));
    std::env::join_paths(dirs).ok()
}

/// The Copilot CLI to start: `FOLIO_COPILOT_CLI`, then the login shell's `PATH`, Folio's `PATH` and the usual
/// install folders. `None`: not installed (or not where Folio can find it).
pub fn find_cli() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("FOLIO_COPILOT_CLI").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(p);
    }
    search_dirs().into_iter().flat_map(|d| names().iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

/// The command for `cli` with `args`: a `.cmd`/`.bat` (an npm install on Windows) goes through `cmd /C`. It gets
/// [`child_path`] as `PATH`, so `node` (and the MCP servers Copilot starts, often `npx`) are found as in a terminal.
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
    if let Some(path) = child_path(cli) {
        c.env("PATH", path);
    }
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
    let started = Instant::now();
    let mut child = command(cli, &args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().inspect_err(|e| {
        folio_log::warn("llm: could not start Copilot login", &[("cli", cli.into()), ("error", folio_log::err(e))]);
    })?;
    folio_log::info("llm: Copilot login started", &[("pid", child.id().into()), ("cli", cli.into()), ("enterprise", (!host.is_empty()).into()), ("ms", folio_log::since(started))]);
    // stderr is read (a full pipe would stop the CLI) and only error lines are kept: it can show the device code
    if let Some(err) = child.stderr.take() {
        let pid = child.id();
        let _ = std::thread::Builder::new().name("folio-copilot-login-stderr".into()).spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                let lower = line.to_ascii_lowercase();
                if !lower.contains("code") && !lower.contains("http") && ["error", "fail", "denied", "expired", "timeout"].iter().any(|k| lower.contains(k)) {
                    folio_log::warn("llm: Copilot login stderr", &[("pid", pid.into()), ("text", folio_log::text(line.trim().chars().take(200).collect::<String>()))]);
                }
            }
        });
    }
    Ok(child)
}

/// The CLI's version (`copilot --version`), for the log; `None` if it does not answer in 10 s.
pub fn cli_version(cli: &Path) -> Option<String> {
    let mut child = command(cli, &["--version".to_string()]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut out, &mut s);
        s
    });
    let t = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if t.elapsed() < Duration::from_secs(10) => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    reader.join().ok()?.lines().map(str::trim).find(|l| !l.is_empty()).map(|l| l.chars().take(80).collect())
}

/// A permission the agent asks for (`session/request_permission`).
#[derive(Clone, Debug, PartialEq)]
pub struct PermissionAsk {
    pub tool_call_id: String,
    /// The MCP server, when the call is one of the servers Folio passed (`None`: something else).
    pub server: Option<String>,
    /// The tool's name (without the server).
    pub tool: String,
    /// The arguments the agent wants to send.
    pub input: Value,
    /// The kinds the agent offers (`allow_once`, `allow_always`, `reject_once`, `reject_always`).
    pub kinds: Vec<String>,
}

impl PermissionAsk {
    pub fn offers(&self, kind: &str) -> bool {
        self.kinds.iter().any(|k| k == kind)
    }
}

/// The user's answer to a [`PermissionAsk`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionAnswer {
    AllowOnce,
    /// Only when the agent offered `allow_always` (otherwise it counts as once).
    AllowAlways,
    Reject,
}

/// A tool call of the agent, as it goes.
#[derive(Clone, Debug, PartialEq)]
pub enum AcpToolEvent {
    Started { id: String, server: Option<String>, tool: String, input: Value },
    Finished { id: String, ok: bool, text: String },
}

/// What Copilot may use («Dejar que Copilot use herramientas»; see the module docs).
#[derive(Clone)]
pub struct AcpTools {
    /// `mcpServers` of `session/new` (ACP `McpServer` objects: stdio `{name, command, args, env}` or
    /// `{type: "http", name, url, headers}`). The names must not contain `-` (Copilot joins `<server>-<tool>`).
    pub mcp_servers: Vec<Value>,
    /// What `--available-tools=` lists: server names (all their tools) or `<server>-<tool>` names. Empty: every
    /// server of `mcp_servers`.
    pub available: Vec<String>,
    /// Called on the session's thread for every permission; it may block until the user answers. `None`: the turn
    /// was stopped or the request cannot be shown.
    pub on_permission: Arc<dyn Fn(&PermissionAsk) -> Option<PermissionAnswer> + Send + Sync>,
    pub on_tool: Arc<dyn Fn(AcpToolEvent) + Send + Sync>,
    /// How many tool calls Folio is serving now (its own MCP server may wait for the user on a permission card):
    /// while it is above zero, Copilot's silence is not counted against the provider's timeout.
    pub busy: Arc<std::sync::atomic::AtomicUsize>,
}

impl AcpTools {
    fn names(&self) -> Vec<String> {
        self.mcp_servers.iter().filter_map(|s| s.get("name").and_then(Value::as_str)).map(str::to_string).collect()
    }
}

/// GitHub Copilot through its CLI's ACP server. `cfg.base_url`: the GitHub host for a GitHub Enterprise Cloud with
/// data residency (`https://empresa.ghe.com`, [`normalize_host`]); empty: github.com.
pub struct CopilotAcp {
    cfg: ProviderConfig,
    cli: Option<PathBuf>,
    tools: Option<AcpTools>,
}

impl CopilotAcp {
    pub fn new(cfg: ProviderConfig) -> Self {
        Self { cfg, cli: None, tools: None }
    }

    /// With this CLI rather than the one found (tests).
    pub fn with_cli(cfg: ProviderConfig, cli: PathBuf) -> Self {
        Self { cfg, cli: Some(cli), tools: None }
    }

    /// Let Copilot use these MCP servers, asking the user through `tools.on_permission`.
    pub fn with_tools(mut self, tools: AcpTools) -> Self {
        self.tools = Some(tools);
        self
    }

    /// The arguments Copilot starts with.
    pub fn args(&self) -> Vec<String> {
        let names = self.tools.as_ref().map(|t| if t.available.is_empty() { t.names() } else { t.available.clone() }).unwrap_or_default();
        // attached value: a separate one is not read as the list (module docs)
        // `--disable-mcp-server=folio`: Folio's external server, if the user added it to Copilot himself with the command
        // Ajustes gives (`copilot mcp add … folio …`), is not even connected (module docs)
        let mut args = vec![
            "--acp".to_string(),
            "--stdio".to_string(),
            format!("--available-tools={}", names.join(",")),
            "--disable-builtin-mcps".to_string(),
            format!("--disable-mcp-server={USER_FOLIO_SERVER}"),
            "--no-auto-update".to_string(),
        ];
        let model = self.cfg.model.trim();
        if !model.is_empty() && model != DEFAULT_MODEL {
            args.push("--model".into());
            args.push(model.into());
        }
        args
    }

    fn cli(&self) -> Result<PathBuf, LlmError> {
        self.cli.clone().or_else(find_cli).ok_or_else(|| LlmError::new(ErrorKind::Engine, NOT_INSTALLED))
    }

    fn start(&self) -> Result<Session, LlmError> {
        let cli = self.cli()?;
        let args = self.args();
        let host = host_name(self.cfg.base_url.trim());
        Session::start(&cli, &args, (!host.is_empty()).then_some(host), self.cfg.timeout)
    }

    /// What this session cost, from Copilot's own `/usage` («session usage metrics… each model's row also shows its own
    /// AI credit consumption (for example, `1 AIC`)»; it does not invoke the model:
    /// https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-command-reference). Kept as the session's
    /// cost for [`take_session_cost`]. Quiet on failure: the answer is already there.
    fn ask_session_usage(&self, s: &mut Session, sid: &str, cancel: &CancelToken) {
        let mut text = String::new();
        let mut on_update = |u: &Value| {
            if u.get("sessionUpdate").and_then(Value::as_str) == Some("agent_message_chunk") {
                text.push_str(u.pointer("/content/text").and_then(Value::as_str).unwrap_or(""));
            }
        };
        let prompt = json!([{ "type": "text", "text": "/usage" }]);
        if let Err(e) = s.call("session/prompt", json!({ "sessionId": sid, "prompt": prompt }), cancel, Some(sid), &mut on_update) {
            folio_log::debug("acp: usage not asked", &[("why", folio_log::text(e.detail.as_deref().unwrap_or(&e.message)))]);
            return;
        }
        let credits = credits_of_text(&text);
        folio_log::debug("acp: session usage", &[("credits", credits.into()), ("text_chars", text.chars().count().into())]);
        if let Some(c) = credits {
            set_session_cost(&self.cfg.model, (c, "credits".into()));
        }
    }
}

/// The name Ajustes › Quill › «Conectar otras apps» suggests for Folio's external server in the user's own Copilot
/// configuration (`folio_mcp::client_config(ClientKind::Copilot, …)`). Never connected from Quill: Quill's own tools
/// reach Copilot through the app's bridge, under another name.
pub const USER_FOLIO_SERVER: &str = "folio";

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
        s.tools = self.tools.clone();
        let servers = self.tools.as_ref().map(|t| t.mcp_servers.clone()).unwrap_or_default();
        let sid = s.open(cancel, servers)?;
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
                "usage_update" => record_usage(&self.cfg.model, u),
                "agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "tool_call_update" | "user_message_chunk" => {}
                // the kind's name only: to see what this Copilot version sends
                other => folio_log::debug("acp: session update not used", &[("kind", folio_log::text(other))]),
            }
        };
        let prompt = json!([{ "type": "text", "text": flatten(&req.messages) }]);
        let stop = s.call("session/prompt", json!({ "sessionId": sid, "prompt": prompt }), cancel, Some(&sid), &mut on_update)?;
        let reason = stop.get("stopReason").and_then(Value::as_str).unwrap_or("end_turn");
        if reason != "cancelled" && !has_session_cost(&self.cfg.model) {
            self.ask_session_usage(&mut s, &sid, cancel);
        }
        match reason {
            "cancelled" => Err(LlmError::cancelled()),
            "refusal" => Err(LlmError::new(ErrorKind::BadRequest, "GitHub Copilot no quiso responder a esta pregunta.").with_detail("stopReason refusal")),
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

    /// Asks Copilot how much context the model takes, before any question: Copilot's own `/context` command, which
    /// «returns its output without invoking the model» (no premium request;
    /// https://docs.github.com/en/copilot/reference/copilot-cli-reference/acp-server). The figure comes from a
    /// `usage_update` if Copilot sends one, else from the command's text ([`context_of_text`]; its format is not
    /// documented). `None` when neither says it.
    fn model_context_max(&self) -> Result<Option<u32>, LlmError> {
        let cancel = CancelToken::new();
        let mut s = self.start()?;
        let sid = s.open(&cancel, Vec::new())?;
        let mut text = String::new();
        let model = self.cfg.model.clone();
        let mut on_update = |u: &Value| match u.get("sessionUpdate").and_then(Value::as_str).unwrap_or("") {
            "usage_update" => record_usage(&model, u),
            "agent_message_chunk" => text.push_str(u.pointer("/content/text").and_then(Value::as_str).unwrap_or("")),
            _ => {}
        };
        let prompt = json!([{ "type": "text", "text": "/context" }]);
        s.call("session/prompt", json!({ "sessionId": sid, "prompt": prompt }), &cancel, Some(&sid), &mut on_update)?;
        let from_update = reported_context(&self.cfg.model);
        let from_text = context_of_text(&text);
        folio_log::info("acp: context asked", &[("from_update", from_update.map(|n| n as u64).into()), ("from_text", from_text.map(|n| n as u64).into()), ("text_chars", text.chars().count().into())]);
        if let (None, Some(n)) = (from_update, from_text) {
            REPORTED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(model_key(&self.cfg.model), ReportedUsage { size: n, used: 0, cost: None });
        }
        Ok(from_update.or(from_text))
    }
}

/// A token count as Copilot may write it: «128000», «128,000», «128k», «1.2M».
fn count_token(s: &str) -> Option<u64> {
    let s = s.trim().trim_end_matches("tokens").trim();
    let (num, mult) = match s.chars().last()? {
        'k' | 'K' => (&s[..s.len() - 1], 1000.),
        'm' | 'M' => (&s[..s.len() - 1], 1_000_000.),
        _ => (s, 1.),
    };
    let num = num.replace(',', "");
    let v: f64 = num.parse().ok()?;
    Some((v * mult).round() as u64)
}

/// The context size in the text of Copilot's `/context`: the larger side of a «used/total» pair («12.3k/128k»), else
/// a number next to «context window» / «limit». Tolerant on purpose: the format is not documented.
pub fn context_of_text(text: &str) -> Option<u32> {
    let mut best: Option<u64> = None;
    for word in text.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '|')) {
        if let Some((a, b)) = word.split_once('/') {
            if let (Some(_), Some(total)) = (count_token(a), count_token(b)) {
                best = best.max(Some(total));
            }
        }
    }
    if best.is_none() {
        let lower = text.to_ascii_lowercase();
        for key in ["context window", "limit", "max"] {
            if let Some(i) = lower.find(key) {
                let rest = &lower[i + key.len()..];
                best = rest.split_whitespace().take(4).filter_map(|w| count_token(w.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != ','))).find(|n| *n >= 1024);
                if best.is_some() {
                    break;
                }
            }
        }
    }
    best.filter(|n| *n >= 1024).map(|n| n.min(u32::MAX as u64) as u32)
}

/// What Copilot said about its context in a session (ACP `usage_update`, stable since June 2026:
/// https://agentclientprotocol.com/protocol/v1/prompt-turn#session-usage-updates).
#[derive(Clone, Debug, PartialEq)]
pub struct ReportedUsage {
    /// The model's context window (tokens).
    pub size: u32,
    /// Tokens in the context at that moment.
    pub used: u64,
    /// The session's cumulative cost, when Copilot sends it (`currency` may be "credits").
    pub cost: Option<(f64, String)>,
}

static REPORTED: std::sync::Mutex<Option<std::collections::HashMap<String, ReportedUsage>>> = std::sync::Mutex::new(None);
/// The last session's cost per model, until taken ([`take_session_cost`]).
static SESSION_COST: std::sync::Mutex<Option<std::collections::HashMap<String, (f64, String)>>> = std::sync::Mutex::new(None);

fn set_session_cost(model: &str, cost: (f64, String)) {
    SESSION_COST.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(model_key(model), cost);
}

fn has_session_cost(model: &str) -> bool {
    SESSION_COST.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|m| m.contains_key(&model_key(model)))
}

/// The AI credits in the text of Copilot's `/usage` («… 1 AIC», «0.33 AIC»): the largest figure, which is the total
/// when there is a total line and the only model's otherwise. The format is not documented: tolerant on purpose.
pub fn credits_of_text(text: &str) -> Option<f64> {
    let words: Vec<&str> = text.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '|' | ':' | '[' | ']')).filter(|w| !w.is_empty()).collect();
    let mut best: Option<f64> = None;
    for (i, w) in words.iter().enumerate() {
        let (num, unit) = match w.to_ascii_lowercase().strip_suffix("aic") {
            Some(n) if !n.is_empty() => (n.to_string(), true),
            _ => (w.to_string(), words.get(i + 1).is_some_and(|n| n.eq_ignore_ascii_case("aic") || n.to_ascii_lowercase().starts_with("credit"))),
        };
        if unit {
            if let Ok(v) = num.replace(',', ".").parse::<f64>() {
                best = Some(best.map_or(v, |b: f64| b.max(v)));
            }
        }
    }
    best
}

fn model_key(model: &str) -> String {
    let m = model.trim();
    if m.is_empty() { DEFAULT_MODEL.to_string() } else { m.to_string() }
}

/// Keep a `usage_update` (fields `used`, `size`, optional `cost {amount, currency}`). Logs numbers only.
pub fn record_usage(model: &str, u: &Value) {
    let Some(size) = crate::types::positive_u32(u.get("size")) else { return };
    let used = u.get("used").and_then(Value::as_u64).unwrap_or(0);
    let cost = u.get("cost").filter(|c| !c.is_null()).and_then(|c| Some((c.get("amount")?.as_f64()?, c.get("currency").and_then(Value::as_str).unwrap_or("").to_string())));
    folio_log::debug("acp: usage update", &[("size", (size as u64).into()), ("used", used.into()), ("has_cost", cost.is_some().into())]);
    if let Some(c) = cost.clone() {
        set_session_cost(model, c);
    }
    REPORTED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(model_key(model), ReportedUsage { size, used, cost });
}

/// The last `usage_update` Copilot sent for this model (its own choice when `model` is empty or [`DEFAULT_MODEL`]);
/// `None` until an answer brings one (Copilot may never send it).
pub fn reported_usage(model: &str) -> Option<ReportedUsage> {
    REPORTED.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&model_key(model)).cloned()
}

/// The cost of the last session (Copilot opens one per question), once: `None` when it sent none or it was taken.
pub fn take_session_cost(model: &str) -> Option<(f64, String)> {
    SESSION_COST.lock().unwrap_or_else(|e| e.into_inner()).as_mut()?.remove(&model_key(model))
}

/// The model's context window as Copilot reported it.
pub fn reported_context(model: &str) -> Option<u32> {
    reported_usage(model).map(|r| r.size)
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
    tools: Option<AcpTools>,
    /// `tool_call` titles by call id (`<server>-<tool>`), to know the server of a permission.
    titles: HashMap<String, String>,
    /// The last stderr lines that may go to the log (`copilot_stderr_line`), to say why the CLI ended.
    stderr_tail: Arc<std::sync::Mutex<std::collections::VecDeque<String>>>,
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
        let cwd = tempfile::Builder::new().prefix("folio-copilot-").tempdir().map_err(|e| LlmError::new(ErrorKind::Engine, "No se pudo preparar una carpeta temporal para Copilot.").with_detail(format!("temp dir: {e}")))?;
        let mut cmd = command(cli, args);
        if let Some(h) = host {
            // the user's GitHub Enterprise Cloud (data residency), for this process only
            cmd.env("COPILOT_GH_HOST", h);
        }
        // stderr goes to the log (filtered: see `copilot_stderr_line`)
        cmd.current_dir(cwd.path()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let started = Instant::now();
        let mut child = spawn_retrying(&mut cmd)
            .map_err(|e| {
                folio_log::warn("llm: could not start GitHub Copilot CLI", &[("cli", cli.into()), ("error", folio_log::err(&e))]);
                match e.kind() {
                    std::io::ErrorKind::NotFound => LlmError::new(ErrorKind::Engine, NOT_INSTALLED).with_detail(format!("starting {}: {e}", cli.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())),
                    _ => LlmError::new(ErrorKind::Engine, "No se pudo abrir GitHub Copilot CLI.").with_detail(format!("starting the CLI: {e}")),
                }
            })?;
        folio_log::info(
            "llm: GitHub Copilot CLI iniciado",
            &[("pid", child.id().into()), ("cli", cli.into()), ("args", folio_log::text(args.join(" "))), ("enterprise_host", host.is_some().into()), ("ms", folio_log::since(started))],
        );
        let stderr_tail: Arc<std::sync::Mutex<std::collections::VecDeque<String>>> = Arc::default();
        if let Some(err) = child.stderr.take() {
            let pid = child.id();
            let tail = stderr_tail.clone();
            let _ = std::thread::Builder::new().name("folio-copilot-stderr".into()).spawn(move || {
                let (mut sent, mut dropped) = (0u32, 0u32);
                for line in BufReader::new(err).lines().map_while(Result::ok) {
                    let allowed = copilot_stderr_line(&line);
                    if allowed.is_some() {
                        if let Ok(mut t) = tail.lock() {
                            if t.len() == 6 {
                                t.pop_front();
                            }
                            t.push_back(line.trim().chars().take(240).collect());
                        }
                    }
                    match allowed {
                        Some(level_warn) if sent < 80 => {
                            sent += 1;
                            let f = [("pid", pid.into()), ("text", folio_log::text(line.trim().chars().take(240).collect::<String>()))];
                            if level_warn { folio_log::warn("llm: GitHub Copilot CLI stderr", &f) } else { folio_log::debug("llm: GitHub Copilot CLI stderr", &f) }
                        }
                        _ => dropped += 1,
                    }
                }
                if dropped > 0 {
                    folio_log::debug("llm: GitHub Copilot CLI stderr, lines not logged", &[("pid", pid.into()), ("lines", dropped.into())]);
                }
            });
        }
        let stdout = child.stdout.take().ok_or_else(|| LlmError::new(ErrorKind::Engine, "No se pudo abrir GitHub Copilot CLI.").with_detail("process has no stdout"))?;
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
            .map_err(|e| LlmError::new(ErrorKind::Engine, "No se pudo abrir GitHub Copilot CLI.").with_detail(format!("could not create reader thread: {e}")))?;
        let mut s = Self { child, stdin, lines, next_id: 0, timeout, cwd, tools: None, titles: HashMap::new(), stderr_tail };
        let cancel = CancelToken::new();
        let init = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "clientCapabilities": { "_meta": { "github.com/copilot": { "interactive": true } } },
            "clientInfo": { "name": "folio", "title": "Folio", "version": env!("CARGO_PKG_VERSION") },
        });
        let hs = Instant::now();
        let r = s.call("initialize", init, &cancel, None, &mut |_| {})?;
        folio_log::debug(
            "llm: GitHub Copilot handshake done",
            &[("agent_protocol", r.get("protocolVersion").and_then(Value::as_u64).into()), ("agent", r.pointer("/agentInfo/name").and_then(Value::as_str).map(folio_log::text).into()), ("agent_version", r.pointer("/agentInfo/version").and_then(Value::as_str).map(folio_log::text).into()), ("ms", folio_log::since(hs))],
        );
        Ok(s)
    }

    /// The CLI ended: say how (exit code) for the log.
    fn gone(&mut self, what: &str) -> LlmError {
        std::thread::sleep(Duration::from_millis(150));
        let mut code = None;
        let exit = match self.child.try_wait() {
            Ok(Some(st)) => {
                code = st.code();
                format!("CLI ended ({})", st.code().map(|c| format!("code {c}")).unwrap_or_else(|| "no code, by signal".into()))
            }
            Ok(None) => "CLI still running".to_string(),
            Err(e) => format!("CLI status unknown: {e}"),
        };
        let tail: Vec<String> = self.stderr_tail.lock().map(|t| t.iter().cloned().collect()).unwrap_or_default();
        folio_log::warn(
            "llm: GitHub Copilot CLI closed",
            &[("pid", self.child.id().into()), ("situation", folio_log::text(what)), ("process", folio_log::text(&exit)), ("stderr_tail", folio_log::text(tail.join(" | ")))],
        );
        LlmError::new(ErrorKind::Engine, why_it_ended(code, &tail)).with_detail(format!("{what}; {exit}"))
    }

    fn cwd_str(&self) -> String {
        self.cwd.path().to_string_lossy().into_owned()
    }

    /// A new session in the empty folder, with these MCP servers (none: only questions).
    fn open(&mut self, cancel: &CancelToken, servers: Vec<Value>) -> Result<String, LlmError> {
        let r = self.call("session/new", json!({ "cwd": self.cwd_str(), "mcpServers": servers }), cancel, None, &mut |_| {})?;
        r.get("sessionId").and_then(Value::as_str).map(str::to_string).ok_or_else(|| garbled("session/new without sessionId"))
    }

    fn send(&mut self, v: &Value) -> Result<(), LlmError> {
        let Some(stdin) = self.stdin.as_mut() else { return Err(self.gone("stdin ya cerrado")) };
        let mut line = v.to_string();
        line.push('\n');
        match stdin.write_all(line.as_bytes()).and_then(|_| stdin.flush()) {
            Ok(()) => Ok(()),
            Err(e) => Err(self.gone(&format!("escribir en el CLI: {e}"))),
        }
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
                    // a tool call of Folio's own server waiting for the user (a card) is not Copilot being silent
                    if self.tools.as_ref().is_some_and(|t| t.busy.load(std::sync::atomic::Ordering::SeqCst) > 0) {
                        idle = Instant::now();
                        continue;
                    }
                    if idle.elapsed() > self.timeout {
                        folio_log::warn("llm: GitHub Copilot not responding", &[("pid", self.child.id().into()), ("method", folio_log::text(method)), ("wait_s", self.timeout.as_secs().into())]);
                        return Err(LlmError::new(ErrorKind::Network, "GitHub Copilot tardó demasiado en responder.").with_detail(format!("no CLI messages in {} s waiting for the reply to {method}", self.timeout.as_secs())));
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return Err(self.gone(&format!("la salida del CLI se cerró esperando {method}"))),
            };
            idle = Instant::now();
            let Ok(msg) = serde_json::from_str::<Value>(line.trim()) else { continue };
            match (msg.get("id"), msg.get("method").and_then(Value::as_str)) {
                // a notification
                (None, Some("session/update")) => {
                    if let Some(u) = msg.pointer("/params/update") {
                        self.tool_update(u);
                        on_update(u);
                    }
                }
                (None, _) => {}
                // a request from the agent: nothing is allowed, nothing else is offered
                (Some(rid), Some(m)) => {
                    let reply = if m == "session/request_permission" {
                        let outcome = self.permission(msg.get("params").unwrap_or(&Value::Null), cancel);
                        json!({ "jsonrpc": "2.0", "id": rid, "result": { "outcome": outcome } })
                    } else {
                        json!({ "jsonrpc": "2.0", "id": rid, "error": { "code": -32601, "message": "Folio no ofrece este método" } })
                    };
                    self.send(&reply)?;
                }
                // the answer to our request
                (Some(rid), None) if rid.as_u64() == Some(id) => {
                    if let Some(e) = msg.get("error") {
                        let err = rpc_error(e, method);
                        folio_log::warn("llm: GitHub Copilot returned a JSON-RPC error", &[("method", folio_log::text(method)), ("detail", folio_log::text(err.detail.as_deref().unwrap_or(""))), ("kind", crate::engine::kind_word(err.kind).into())]);
                        return Err(err);
                    }
                    return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
                }
                (Some(_), None) => {}
            }
        }
    }
}

impl Session {
    /// The server and tool of a call: the `tool_call` title `<server>-<tool>` when the server is one Folio passed.
    fn split(&self, title: &str) -> (Option<String>, String) {
        // by the servers' names (`available` may list tools, `<server>-<tool>`); the longest first, so `jira_2` wins
        // over `jira`
        let mut names = self.tools.as_ref().map(|t| t.names()).unwrap_or_default();
        names.sort_by_key(|n| std::cmp::Reverse(n.len()));
        for n in names {
            if let Some(t) = title.strip_prefix(&format!("{n}-")) {
                return (Some(n), t.to_string());
            }
        }
        (None, title.to_string())
    }

    fn tool_update(&mut self, u: &Value) {
        let Some(tools) = self.tools.clone() else { return };
        let kind = u.get("sessionUpdate").and_then(Value::as_str).unwrap_or("");
        let id = u.get("toolCallId").and_then(Value::as_str).unwrap_or("").to_string();
        if id.is_empty() {
            return;
        }
        match kind {
            "tool_call" => {
                let title = u.get("title").and_then(Value::as_str).unwrap_or("").to_string();
                let (server, tool) = self.split(&title);
                self.titles.insert(id.clone(), title);
                (tools.on_tool)(AcpToolEvent::Started { id, server, tool, input: u.get("rawInput").cloned().unwrap_or(Value::Null) });
            }
            "tool_call_update" => {
                let status = u.get("status").and_then(Value::as_str).unwrap_or("");
                if status == "completed" || status == "failed" {
                    let text = u
                        .get("content")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(|c| c.pointer("/content/text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n"))
                        .unwrap_or_default();
                    (tools.on_tool)(AcpToolEvent::Finished { id, ok: status == "completed", text });
                }
            }
            _ => {}
        }
    }

    /// The outcome of a `session/request_permission`: the user's answer through [`AcpTools::on_permission`], mapped to
    /// one of the options the agent offered; without tools (or no answer), cancelled.
    fn permission(&mut self, params: &Value, cancel: &CancelToken) -> Value {
        let cancelled = json!({ "outcome": "cancelled" });
        let Some(tools) = self.tools.clone() else { return cancelled };
        if cancel.is_cancelled() {
            return cancelled;
        }
        let tc = params.get("toolCall").cloned().unwrap_or(Value::Null);
        let id = tc.get("toolCallId").and_then(Value::as_str).unwrap_or("").to_string();
        let title = self.titles.get(&id).cloned().or_else(|| tc.get("title").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
        let (server, mut tool) = self.split(&title);
        if server.is_none() {
            // only the bare name: keep what the permission says
            tool = tc.get("title").and_then(Value::as_str).unwrap_or(&tool).to_string();
        }
        let options: Vec<(String, String)> = params
            .get("options")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|o| Some((o.get("optionId")?.as_str()?.to_string(), o.get("kind")?.as_str()?.to_string()))).collect())
            .unwrap_or_default();
        let ask = PermissionAsk { tool_call_id: id, server, tool, input: tc.get("rawInput").cloned().unwrap_or(Value::Null), kinds: options.iter().map(|o| o.1.clone()).collect() };
        let pick = |kinds: &[&str]| kinds.iter().find_map(|k| options.iter().find(|o| o.1 == *k)).map(|o| json!({ "outcome": "selected", "optionId": o.0 }));
        match (tools.on_permission)(&ask) {
            Some(PermissionAnswer::AllowAlways) => pick(&["allow_always", "allow_once"]).unwrap_or(cancelled),
            Some(PermissionAnswer::AllowOnce) => pick(&["allow_once"]).unwrap_or(cancelled),
            Some(PermissionAnswer::Reject) => pick(&["reject_once", "reject_always"]).unwrap_or(cancelled),
            None => cancelled,
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Closing stdin ends the server (documented); then make sure.
        self.stdin = None;
        let until = Instant::now() + Duration::from_millis(500);
        while Instant::now() < until {
            if let Ok(Some(st)) = self.child.try_wait() {
                folio_log::debug("llm: GitHub Copilot CLI ended", &[("pid", self.child.id().into()), ("exit", st.code().into())]);
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = self.child.kill();
        let st = self.child.wait();
        folio_log::debug("llm: GitHub Copilot CLI killed", &[("pid", self.child.id().into()), ("exit", st.ok().and_then(|s| s.code()).into())]);
    }
}

/// What to tell the user when the CLI ended before answering, from its exit code and its last stderr lines.
fn why_it_ended(code: Option<i32>, stderr_tail: &[String]) -> &'static str {
    let tail = stderr_tail.join("\n").to_ascii_lowercase();
    let node = tail.contains("node") && ["no such file", "not found", "require", "version", "unsupported"].iter().any(|k| tail.contains(k));
    if code == Some(127) || node {
        return "GitHub Copilot CLI no pudo arrancar: no encuentra Node.js 22 o posterior. Instala Node.js o instala Copilot CLI con Homebrew («brew install --cask copilot-cli») y vuelve a intentarlo.";
    }
    if ["unknown option", "unknown argument", "unrecognized option", "unexpected argument"].iter().any(|k| tail.contains(k)) {
        return "Tu Copilot CLI es demasiado antiguo para Folio. Actualízalo y vuelve a intentarlo.";
    }
    "GitHub Copilot CLI se cerró sin responder."
}

fn garbled(why: &str) -> LlmError {
    LlmError::new(ErrorKind::Server, "GitHub Copilot respondió algo que Folio no entiende.").with_detail(why)
}

/// Whether a line of the CLI's stderr may go to the log: `Some(true)` as a warning (it looks like an error),
/// `Some(false)` as debug, `None` not at all. Nothing is known about what the CLI prints there, so JSON
/// (it could be a request or a reply) and lines that talk about prompts, messages or content are refused.
fn copilot_stderr_line(line: &str) -> Option<bool> {
    let t = line.trim();
    let lower = t.to_ascii_lowercase();
    if t.is_empty() || t.starts_with('{') || t.starts_with('[') {
        return None;
    }
    const RISKY: &[&str] = &["prompt", "content", "message", "\"text\"", "user:", "assistant:", "usuario:", "quill:", "response", "input", "output"];
    if RISKY.iter().any(|k| lower.contains(k)) {
        return None;
    }
    Some(["error", "fail", "panic", "unauthor", "denied", "timeout", "exception", "fatal"].iter().any(|k| lower.contains(k)))
}

/// A JSON-RPC error from the agent: «Authentication required» (-32000) means no sign-in. The code and the
/// agent's message go to the log (`detail`); the user sees a short text.
fn rpc_error(e: &Value, method: &str) -> LlmError {
    let code = e.get("code").and_then(Value::as_i64).unwrap_or(0);
    let raw = e.get("message").and_then(Value::as_str).unwrap_or("");
    let detail = format!("{method}: JSON-RPC code {code}: {raw}");
    let msg = raw.to_lowercase();
    rpc_kind(code, &msg).with_detail(detail)
}

fn rpc_kind(code: i64, msg: &str) -> LlmError {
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
    fn credits_from_the_usage_command() {
        assert_eq!(credits_of_text("gpt-x  12.3k in · 800 out  1 AIC"), Some(1.0));
        assert_eq!(credits_of_text("model-a 0.33 AIC\nmodel-b 1 AIC\nTotal: 1.33 AIC"), Some(1.33));
        assert_eq!(credits_of_text("Credits used: 2 credits"), Some(2.0));
        assert_eq!(credits_of_text("Requests: 3"), None);
    }

    #[test]
    fn context_from_the_context_command() {
        assert_eq!(context_of_text("Context usage: 12.3k/128k tokens (10%)"), Some(128_000));
        assert_eq!(context_of_text("System 3,200/200,000"), Some(200_000));
        assert_eq!(context_of_text("Context window: 1M tokens"), Some(1_000_000));
        assert_eq!(context_of_text("nothing to see"), None);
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
    fn the_cli_stderr_is_filtered_before_the_log() {
        assert_eq!(copilot_stderr_line("Error: connect ETIMEDOUT 140.82.112.5:443"), Some(true));
        assert_eq!(copilot_stderr_line("starting server"), Some(false));
        assert_eq!(copilot_stderr_line("{\"jsonrpc\":\"2.0\"}"), None);
        assert_eq!(copilot_stderr_line("sending prompt to model"), None);
        assert_eq!(copilot_stderr_line("   "), None);
    }

    #[test]
    fn an_early_exit_says_why() {
        assert!(why_it_ended(Some(127), &[]).contains("Node.js"));
        assert!(why_it_ended(Some(1), &["env: node: No such file or directory".into()]).contains("Node.js"));
        assert!(why_it_ended(Some(1), &["error: unknown option '--no-auto-update'".into()]).contains("antiguo"));
        assert_eq!(why_it_ended(Some(1), &[]), "GitHub Copilot CLI se cerró sin responder.");
    }

    /// The CLI starts with its own folder first in `PATH` (an npm install keeps `node` there), even when Folio was
    /// opened with a short `PATH` (macOS apps opened from the Dock).
    #[test]
    fn the_cli_gets_its_folder_in_path() {
        let dir = tempfile::tempdir().unwrap();
        let cli = dir.path().join(names()[0]);
        let path = child_path(&cli).unwrap();
        let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
        assert_eq!(dirs[0], dir.path());
        assert_eq!(dirs.iter().filter(|d| d.as_path() == dir.path()).count(), 1);
        for d in extra_dirs() {
            assert!(dirs.contains(&d), "{}", d.display());
        }
    }

    /// The case seen on macOS: a CLI that is `#!/usr/bin/env node` next to its `node`, started with a `PATH`
    /// without that folder. Before, it ended at once with code 127; now it answers.
    #[cfg(unix)]
    #[test]
    fn a_node_script_cli_finds_node_next_to_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let node = dir.path().join("folio-test-node");
        std::fs::write(&node, "#!/bin/sh\nshift\nread l; echo '{\"jsonrpc\":\"2.0\",\"id\":0,\"result\":{\"protocolVersion\":1}}'\nread l; echo '{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"sessionId\":\"s\",\"models\":{\"availableModels\":[{\"modelId\":\"m\"}]}}}'\nread l\n").unwrap();
        let script = dir.path().join("copilot");
        std::fs::write(&script, "#!/usr/bin/env folio-test-node\n").unwrap();
        for f in [&node, &script] {
            std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let cfg = ProviderConfig { kind: ProviderKind::Copilot, base_url: String::new(), model: String::new(), api_key: None, timeout: Duration::from_secs(10) };
        assert_eq!(CopilotAcp::with_cli(cfg, script).list_models().unwrap(), ["m"]);
    }

    #[test]
    fn errors_say_what_to_do() {
        assert_eq!(rpc_error(&json!({"code":-32000,"message":"Authentication required"}), "session/new").kind, ErrorKind::Auth);
        assert_eq!(rpc_error(&json!({"code":-32603,"message":"Rate limit exceeded"}), "session/prompt").kind, ErrorKind::RateLimit);
        assert_eq!(rpc_error(&json!({"code":-32603,"message":"boom"}), "initialize").kind, ErrorKind::Server);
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
        assert_eq!(args.trim(), "--acp --stdio --available-tools= --disable-builtin-mcps --disable-mcp-server=folio --no-auto-update --model gpt-x");
        assert_eq!(std::fs::read_to_string(format!("{}.host", log.display())).unwrap().trim(), "empresa.ghe.com");
        // Quill's own tools are not offered: it asks again without them
        let with_tools = ChatRequest { tools: vec![ToolSpec { name: "x".into(), description: String::new(), parameters: json!({}) }], ..Default::default() };
        assert_eq!(p.chat(&with_tools, &CancelToken::new(), &mut |_| {}).unwrap_err().kind, ErrorKind::ToolsUnsupported);
    }

    /// With tools: the servers go in `session/new`, only their tools are available, the permission goes to the app
    /// (its answer mapped to the agent's options) and the tool calls are reported.
    #[cfg(unix)]
    #[test]
    fn with_tools_the_servers_go_along_and_permissions_ask_the_app() {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::Mutex;
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let script = dir.path().join("copilot");
        std::fs::write(
            &script,
            format!(
                r#"#!/bin/sh
echo "$@" > "{log}.args"
read l; echo '{{"jsonrpc":"2.0","id":0,"result":{{"protocolVersion":1,"agentCapabilities":{{}},"authMethods":[]}}}}'
read -r l; printf "%s\n" "$l" > "{log}.new"; echo '{{"jsonrpc":"2.0","id":1,"result":{{"sessionId":"s1"}}}}'
read -r l
echo '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":{{"sessionUpdate":"tool_call","toolCallId":"c1","title":"jira-search","kind":"other","status":"pending","rawInput":{{"q":"x"}}}}}}}}'
echo '{{"jsonrpc":"2.0","id":7,"method":"session/request_permission","params":{{"sessionId":"s1","toolCall":{{"toolCallId":"c1","title":"search","rawInput":{{"q":"x"}}}},"options":[{{"optionId":"a1","kind":"allow_once"}},{{"optionId":"a2","kind":"allow_always"}},{{"optionId":"r1","kind":"reject_once"}}]}}}}'
read -r l; printf "%s\n" "$l" > "{log}.perm"
echo '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":{{"sessionUpdate":"tool_call_update","toolCallId":"c1","status":"completed","content":[{{"type":"content","content":{{"type":"text","text":"PROJ-1"}}}}]}}}}}}'
echo '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"Hecho"}}}}}}}}'
echo '{{"jsonrpc":"2.0","id":2,"result":{{"stopReason":"end_turn"}}}}'
read l
"#,
                log = log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let asked: Arc<Mutex<Vec<PermissionAsk>>> = Arc::default();
        let events: Arc<Mutex<Vec<AcpToolEvent>>> = Arc::default();
        let (a2, e2) = (asked.clone(), events.clone());
        let tools = AcpTools {
            mcp_servers: vec![json!({"name": "jira", "command": "jira-mcp", "args": [], "env": []}), json!({"type": "http", "name": "folioquill", "url": "http://127.0.0.1:1/mcp", "headers": []})],
            // per tool, as Folio passes them when the tools were listed
            available: vec!["jira-search".into(), "folioquill".into()],
            on_permission: Arc::new(move |a| {
                a2.lock().unwrap().push(a.clone());
                Some(PermissionAnswer::AllowAlways)
            }),
            on_tool: Arc::new(move |e| e2.lock().unwrap().push(e)),
            busy: Arc::default(),
        };
        let cfg = ProviderConfig { kind: ProviderKind::Copilot, base_url: String::new(), model: String::new(), api_key: None, timeout: Duration::from_secs(10) };
        let p = CopilotAcp::with_cli(cfg, script.clone()).with_tools(tools);
        let mut out = String::new();
        p.chat(&ChatRequest { messages: vec![msg(Role::User, "Busca")], ..Default::default() }, &CancelToken::new(), &mut |e| if let ChatEvent::Token(t) = e { out.push_str(&t) }).unwrap();
        assert_eq!(out, "Hecho");
        let args = std::fs::read_to_string(format!("{}.args", log.display())).unwrap();
        assert_eq!(args.trim(), "--acp --stdio --available-tools=jira-search,folioquill --disable-builtin-mcps --disable-mcp-server=folio --no-auto-update");
        let new: Value = serde_json::from_str(&std::fs::read_to_string(format!("{}.new", log.display())).unwrap()).unwrap();
        assert_eq!(new["params"]["mcpServers"][0]["name"], "jira");
        assert_eq!(new["params"]["mcpServers"][1]["type"], "http");
        let a = asked.lock().unwrap().clone();
        assert_eq!(a.len(), 1);
        assert_eq!((a[0].server.as_deref(), a[0].tool.as_str()), (Some("jira"), "search"));
        assert_eq!(a[0].input, json!({"q": "x"}));
        assert!(a[0].offers("allow_always"));
        let perm: Value = serde_json::from_str(&std::fs::read_to_string(format!("{}.perm", log.display())).unwrap()).unwrap();
        assert_eq!(perm["id"], 7);
        assert_eq!(perm["result"]["outcome"], json!({"outcome": "selected", "optionId": "a2"}));
        let ev = events.lock().unwrap().clone();
        assert_eq!(ev[0], AcpToolEvent::Started { id: "c1".into(), server: Some("jira".into()), tool: "search".into(), input: json!({"q": "x"}) });
        assert_eq!(ev[1], AcpToolEvent::Finished { id: "c1".into(), ok: true, text: "PROJ-1".into() });
    }

    /// While Folio serves a tool call (a card waiting for the user), Copilot's silence is not a timeout.
    #[cfg(unix)]
    #[test]
    fn a_tool_call_waiting_for_the_user_is_not_a_timeout() {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("copilot");
        std::fs::write(
            &script,
            r#"#!/bin/sh
read l; echo '{"jsonrpc":"2.0","id":0,"result":{"protocolVersion":1,"agentCapabilities":{},"authMethods":[]}}'
read l; echo '{"jsonrpc":"2.0","id":1,"result":{"sessionId":"s1"}}'
read l
sleep 3
echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Listo"}}}}'
echo '{"jsonrpc":"2.0","id":2,"result":{"stopReason":"end_turn"}}'
read l
"#,
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let tools = |busy: Arc<AtomicUsize>| AcpTools {
            mcp_servers: vec![json!({"type": "http", "name": "folioquill", "url": "http://127.0.0.1:1/mcp", "headers": []})],
            available: vec!["folioquill".into()],
            on_permission: Arc::new(|_| Some(PermissionAnswer::AllowOnce)),
            on_tool: Arc::new(|_| {}),
            busy,
        };
        let cfg = || ProviderConfig { kind: ProviderKind::Copilot, base_url: String::new(), model: String::new(), api_key: None, timeout: Duration::from_secs(1) };
        let req = ChatRequest { messages: vec![msg(Role::User, "hola")], ..Default::default() };
        // nobody waiting: three seconds of silence is too long
        let idle = CopilotAcp::with_cli(cfg(), script.clone()).with_tools(tools(Arc::default()));
        assert_eq!(idle.chat(&req, &CancelToken::new(), &mut |_| {}).unwrap_err().kind, ErrorKind::Network);
        // a card waiting: the answer arrives
        let busy = Arc::new(AtomicUsize::new(1));
        let waiting = CopilotAcp::with_cli(cfg(), script.clone()).with_tools(tools(busy.clone()));
        let mut out = String::new();
        waiting.chat(&req, &CancelToken::new(), &mut |e| if let ChatEvent::Token(t) = e { out.push_str(&t) }).unwrap();
        assert_eq!(out, "Listo");
        busy.store(0, Ordering::SeqCst);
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
