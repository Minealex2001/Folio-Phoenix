//! The MCP **client** Quill uses to call tools of other MCP servers the user connected (Jira, the company's own…),
//! in the same hand-written style as the server: `serde_json`, the `ureq` the rest of Folio uses, no framework.
//!
//! # What it does
//!
//! - Transports: **stdio** (a local program: command, arguments, environment; its `stderr` goes to Folio's log;
//!   the process is killed when the client is dropped) and **Streamable HTTP** (JSON or SSE responses,
//!   `Mcp-Session-Id` for legacy servers).
//! - Both protocol eras, as a «dual-era» client:
//!   - modern **2026-07-28**: stateless, every request carries `_meta` (version, client info, capabilities) and, on
//!     HTTP, the `MCP-Protocol-Version`, `Mcp-Method`, `Mcp-Name` and `Mcp-Param-*` headers;
//!   - legacy **2025-11-25 / 2025-06-18 / 2025-03-26**: `initialize` → `notifications/initialized`, the version the
//!     server answers is used if Folio knows it.
//!   - Era detection as the spec says: stdio probes with `server/discover` and falls back to `initialize` on any
//!     error that is not a modern one, or on silence ([`ClientOptions::probe_timeout`]); HTTP sends the modern request
//!     first and falls back when a `4xx` body is not a recognised modern error. The era found can be given back as a
//!     hint ([`ClientOptions::era_hint`]) so the next start does not probe again (re-probed if the hint fails).
//!   - The deprecated HTTP+SSE transport of 2024-11-05 is not spoken (the error says so).
//! - `tools/list` (with pagination, at most [`MAX_TOOLS`]) and `tools/call` (with a timeout; cancellation sends
//!   `notifications/cancelled` on stdio and legacy HTTP and closes the stream on HTTP).
//! - The client declares **no** capabilities (no roots, sampling or elicitation): servers must not ask for them. A
//!   modern `input_required` result with only a `requestState` is retried (at most [`MAX_INPUT_RETRIES`] times); one
//!   that asks for input is reported as unsupported.
//! - Authorization for HTTP servers ([`HttpAuth`]): none, a static header, or OAuth tokens from a [`TokenSource`]
//!   ([`oauth`] has discovery, registration, PKCE sign-in and refresh). A `401`/`403` comes back as
//!   [`ErrorKind::Auth`] with the parsed `WWW-Authenticate` challenge.
//!
//! Specification read (2026-12-15):
//! - <https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning> (eras, dual-era clients)
//! - <https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/stdio> (framing, `stderr`, shutdown,
//!   backward compatibility probe)
//! - <https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http> (headers, SSE,
//!   cancellation by closing the stream, `x-mcp-header`, value encoding, backward compatibility)
//! - <https://modelcontextprotocol.io/specification/2026-07-28/basic/patterns/mrtr> (`input_required`)
//! - <https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle> and `/basic/transports` (legacy)
//! - <https://modelcontextprotocol.io/specification/2026-07-28/server/tools> (tool definitions, annotations, results)
//!
//! What is logged (`mcp:` entries): starting, connecting and agreeing a version, `tools/list`, each `tools/call` (the
//! tool's name, how long it took, how it ended), failures with their kind, JSON-RPC code and HTTP status, and the
//! stderr and exit of a local program. Never a request, a result, an argument, a header or a token. Errors carry
//! short Spanish messages for the UI.

pub mod oauth;
mod remote;
mod stdio;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Map, Value, json};
use zeroize::Zeroizing;

use crate::{LEGACY_VERSIONS, MODERN_VERSIONS};

/// Most tools read from one server (pages beyond are ignored).
pub const MAX_TOOLS: usize = 512;
/// Most `tools/list` pages followed.
const MAX_PAGES: usize = 32;
/// Times an `input_required` result with only a `requestState` is retried.
pub const MAX_INPUT_RETRIES: usize = 3;

const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CLIENT_INFO: &str = "io.modelcontextprotocol/clientInfo";
const META_CLIENT_CAPS: &str = "io.modelcontextprotocol/clientCapabilities";

/// Which protocol era a server speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Era {
    /// 2026-07-28 and later: per-request `_meta`, no handshake.
    Modern,
    /// 2025-11-25 and earlier: `initialize` handshake (and `Mcp-Session-Id` on HTTP).
    Legacy,
}

impl Era {
    pub fn id(self) -> &'static str {
        match self {
            Era::Modern => "modern",
            Era::Legacy => "legacy",
        }
    }
    pub fn from_id(s: &str) -> Option<Self> {
        match s {
            "modern" => Some(Era::Modern),
            "legacy" => Some(Era::Legacy),
            _ => None,
        }
    }
}

/// Where the server is.
#[derive(Clone)]
pub enum ServerSpec {
    /// A program on this computer, spoken to over its stdin/stdout.
    Stdio {
        command: String,
        args: Vec<String>,
        /// Extra environment variables (values may be secrets).
        env: Vec<(String, Zeroizing<String>)>,
        /// Working directory (`None`: Folio's).
        cwd: Option<PathBuf>,
    },
    /// A Streamable HTTP endpoint (`https://…/mcp`; plain `http` only for loopback addresses is the app's rule).
    Http { url: String, auth: HttpAuth },
}

impl std::fmt::Debug for ServerSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the environment values or the headers.
        match self {
            ServerSpec::Stdio { command, args, env, .. } => f
                .debug_struct("Stdio")
                .field("command", command)
                .field("args", &args.len())
                .field("env", &env.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>())
                .finish_non_exhaustive(),
            ServerSpec::Http { url, .. } => f.debug_struct("Http").field("url", url).finish_non_exhaustive(),
        }
    }
}

/// How an HTTP server is authorised.
#[derive(Clone, Default)]
pub enum HttpAuth {
    #[default]
    None,
    /// A static header (`Authorization: Bearer …`, `X-Api-Key: …`).
    Header { name: String, value: Zeroizing<String> },
    /// OAuth access tokens (see [`oauth`]).
    Bearer(Arc<dyn TokenSource>),
}

/// Gives the access token for each request. `refresh`: the last one was refused (401), get a new one.
/// `Ok(None)`: no token (not signed in): the request goes without and the server's 401 says what is needed.
pub trait TokenSource: Send + Sync {
    fn token(&self, refresh: bool) -> Result<Option<Zeroizing<String>>, McpError>;
}

/// Client settings.
#[derive(Clone, Debug)]
pub struct ClientOptions {
    /// `clientInfo.name` / `title` / `version`.
    pub name: String,
    pub title: String,
    pub version: String,
    /// Longest wait for one answer (a tool call included). Also the connect timeout on HTTP.
    pub timeout: Duration,
    /// How long the stdio `server/discover` probe may stay unanswered before the server counts as legacy.
    pub probe_timeout: Duration,
    /// The era found last time (skips the probe; re-probed if it fails).
    pub era_hint: Option<Era>,
}

impl Default for ClientOptions {
    fn default() -> Self {
        ClientOptions {
            name: "folio".into(),
            title: "Folio".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            timeout: Duration::from_secs(60),
            probe_timeout: Duration::from_secs(5),
            era_hint: None,
        }
    }
}

/// Kinds of failure, for the UI to choose what to offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// The program could not be started (not found, not executable).
    Spawn,
    /// Could not reach the server, or the connection broke.
    Transport,
    Timeout,
    Cancelled,
    /// The server needs a sign-in, a new token, or more access (`challenge` says which).
    Auth,
    /// The server said something Folio does not understand, or broke the protocol.
    Protocol,
    /// The server speaks only something Folio does not (another version, the 2024 transport, `input_required`).
    Unsupported,
    /// A JSON-RPC error from the server (its code).
    Rpc(i64),
}

/// A client error. `message` is short Spanish for the UI; it never holds a header, token or argument.
#[derive(Clone, Debug)]
pub struct McpError {
    pub kind: ErrorKind,
    pub message: String,
    /// The `WWW-Authenticate` challenge of a 401/403, parsed.
    pub challenge: Option<oauth::Challenge>,
    /// HTTP status of the failure, if it was an HTTP answer.
    pub status: Option<u16>,
    /// The JSON-RPC error object the server sent, if any (era detection reads its code).
    pub rpc: Option<Value>,
}

/// A word for the log.
pub(crate) fn kind_word(k: &ErrorKind) -> &'static str {
    match k {
        ErrorKind::Spawn => "arranque",
        ErrorKind::Transport => "transporte",
        ErrorKind::Timeout => "tiempo_agotado",
        ErrorKind::Cancelled => "cancelado",
        ErrorKind::Auth => "autenticacion",
        ErrorKind::Protocol => "protocolo",
        ErrorKind::Unsupported => "no_soportado",
        ErrorKind::Rpc(_) => "rpc",
    }
}

/// An error as log fields: its kind, the JSON-RPC code, the HTTP status and what the server said, which is a
/// technical text (the server's own error message, cut), not Folio's Spanish one.
pub(crate) fn error_fields(e: &McpError) -> Vec<(&'static str, folio_log::Value)> {
    let mut v: Vec<(&'static str, folio_log::Value)> = vec![("tipo", kind_word(&e.kind).into()), ("mensaje", folio_log::text(&e.message))];
    if let ErrorKind::Rpc(code) = e.kind {
        v.push(("codigo_rpc", code.into()));
    } else if let Some(c) = e.rpc_code() {
        v.push(("codigo_rpc", c.into()));
    }
    if let Some(s) = e.status {
        v.push(("estado_http", s.into()));
    }
    if let Some(m) = e.rpc.as_ref().and_then(|r| r.get("message")).and_then(Value::as_str) {
        v.push(("rpc_mensaje", folio_log::text(m)));
    }
    if let Some(c) = &e.challenge {
        v.push(("desafio", folio_log::text(format!("{c:?}").chars().take(200).collect::<String>())));
    }
    v
}

/// Where a server is, for the log: the program's file name or the host of its address.
fn place_of(spec: &ServerSpec) -> (&'static str, String) {
    match spec {
        ServerSpec::Stdio { command, .. } => ("stdio", std::path::Path::new(command.trim()).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default()),
        ServerSpec::Http { url, .. } => ("http", url.split("://").nth(1).unwrap_or(url).split(['/', '?', '#']).next().unwrap_or("").to_string()),
    }
}

impl McpError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        McpError { kind, message: message.into(), challenge: None, status: None, rpc: None }
    }
    pub(crate) fn cancelled() -> Self {
        Self::new(ErrorKind::Cancelled, "Se detuvo.")
    }
    pub(crate) fn timeout() -> Self {
        Self::new(ErrorKind::Timeout, "El servidor MCP tardó demasiado en responder.")
    }
    pub(crate) fn protocol(what: &str) -> Self {
        Self::new(ErrorKind::Protocol, format!("El servidor MCP respondió algo que Folio no entiende ({what})."))
    }
    fn rpc_code(&self) -> Option<i64> {
        self.rpc.as_ref().and_then(|e| e.get("code")).and_then(Value::as_i64)
    }
}

impl std::fmt::Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for McpError {}

/// A JSON-RPC error object as an [`McpError`] (`Rpc(code)`, the server's message shortened).
pub(crate) fn rpc_error(e: &Value) -> McpError {
    let code = e.get("code").and_then(Value::as_i64).unwrap_or(0);
    let msg: String = e.get("message").and_then(Value::as_str).unwrap_or("").chars().take(200).collect();
    let text = if msg.trim().is_empty() { format!("El servidor MCP devolvió un error ({code}).") } else { format!("El servidor MCP devolvió un error: {msg}") };
    let mut err = McpError::new(ErrorKind::Rpc(code), text);
    err.rpc = Some(e.clone());
    err
}

/// Modern JSON-RPC errors a dual-era client recognises (codes allocated by MCP 2026-07-28: `-32020` HeaderMismatch,
/// `-32021` MissingRequiredClientCapability, `-32022` UnsupportedProtocolVersion; the sub-range is reserved for
/// protocol-defined errors).
fn is_modern_error(code: i64) -> bool {
    (-32029..=-32020).contains(&code)
}

/// The server as it describes itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerInfo {
    pub name: String,
    pub title: Option<String>,
    pub version: Option<String>,
    /// `instructions` for the model, if any (shortened to 2 000 characters).
    pub instructions: Option<String>,
}

/// One tool of a server.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteTool {
    pub name: String,
    pub title: Option<String>,
    pub description: String,
    /// JSON Schema of the arguments (an object schema; `{"type":"object"}` when the server gave none).
    pub input_schema: Value,
    /// `annotations` as the server sent them (hints only: never trusted for permissions).
    pub annotations: Option<Value>,
}

impl RemoteTool {
    /// The server says the tool only reads (`readOnlyHint`). Information only.
    pub fn read_only_hint(&self) -> bool {
        self.annotations.as_ref().and_then(|a| a.get("readOnlyHint")).and_then(Value::as_bool).unwrap_or(false)
    }
    /// The server says the tool may destroy something (`destructiveHint`, `true` by default in the spec when not read-only).
    pub fn destructive_hint(&self) -> bool {
        let a = self.annotations.as_ref();
        !self.read_only_hint() && a.and_then(|a| a.get("destructiveHint")).and_then(Value::as_bool).unwrap_or(true)
    }
}

/// One piece of a tool result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Text(String),
    /// An image (its MIME type); not kept.
    Image(String),
    Audio(String),
    /// A link to a resource (its URI and name).
    ResourceLink { uri: String, name: Option<String> },
    /// An embedded resource (its URI); its contents are not kept.
    Resource { uri: String },
    /// Something this version does not know (its `type`).
    Other(String),
}

/// What `tools/call` returned.
#[derive(Clone, Debug, PartialEq)]
pub struct CallResult {
    pub content: Vec<Content>,
    /// `structuredContent`, if the server sent it.
    pub structured: Option<Value>,
    /// `isError`: the tool ran and failed (the model can read why).
    pub is_error: bool,
}

impl CallResult {
    /// The result as text for a model: the text pieces, the rest named in Spanish («(imagen no incluida)»…), and the
    /// structured content as JSON when there is no text. At most `max_chars` characters (cut with a note).
    pub fn to_text(&self, max_chars: usize) -> String {
        let mut parts: Vec<String> = Vec::new();
        for c in &self.content {
            parts.push(match c {
                Content::Text(t) => t.clone(),
                Content::Image(m) => format!("(imagen no incluida{})", if m.is_empty() { String::new() } else { format!(": {m}") }),
                Content::Audio(_) => "(audio no incluido)".into(),
                Content::ResourceLink { uri, name } => format!("(enlace a un recurso no incluido: {})", name.clone().unwrap_or_else(|| uri.clone())),
                Content::Resource { uri } => format!("(recurso no incluido: {uri})"),
                Content::Other(t) => format!("(contenido de tipo «{t}» no incluido)"),
            });
        }
        if !self.content.iter().any(|c| matches!(c, Content::Text(_)))
            && let Some(s) = &self.structured
        {
            parts.push(s.to_string());
        }
        let text = parts.join("\n\n");
        cut_chars(&text, max_chars)
    }
}

/// `text` cut to `max` characters with a note saying so.
pub fn cut_chars(text: &str, max: usize) -> String {
    let n = text.chars().count();
    if n <= max {
        return text.to_string();
    }
    let kept: String = text.chars().take(max).collect();
    format!("{kept}\n… (recortado: el resultado tenía {n} caracteres y Folio pasa {max})")
}

/// Parse one `content` item of a tool result.
fn parse_content(c: &Value) -> Content {
    let s = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    match c.get("type").and_then(Value::as_str).unwrap_or("") {
        "text" => Content::Text(s("text")),
        "image" => Content::Image(s("mimeType")),
        "audio" => Content::Audio(s("mimeType")),
        "resource_link" => Content::ResourceLink { uri: s("uri"), name: c.get("name").and_then(Value::as_str).map(str::to_string) },
        "resource" => Content::Resource { uri: c.pointer("/resource/uri").and_then(Value::as_str).unwrap_or("").to_string() },
        other => Content::Other(other.to_string()),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The wire: one transport, one request at a time.

/// HTTP-only headers that go with a request (stdio ignores them).
#[derive(Clone, Debug, Default)]
pub(crate) struct Mirror {
    /// `MCP-Protocol-Version` (modern: the request's version; legacy: the negotiated one, after `initialize`).
    pub version: Option<String>,
    /// Modern only: `Mcp-Method`, `Mcp-Name` and `Mcp-Param-*`.
    pub method: Option<String>,
    pub name: Option<String>,
    pub params: Vec<(String, String)>,
}

pub(crate) trait Wire: Send {
    /// Send a request and return its JSON-RPC response object (`result` or `error`). Transport and HTTP failures are
    /// `Err` (with `status` / `rpc` / `challenge` filled when known).
    fn request(&mut self, msg: &Value, mirror: &Mirror, timeout: Duration, cancel: &dyn Fn() -> bool) -> Result<Value, McpError>;
    /// Send a notification (no answer expected).
    fn notify(&mut self, msg: &Value, mirror: &Mirror) -> Result<(), McpError>;
    /// A legacy session started: its id (HTTP) and version, for the requests after it.
    fn legacy_session(&mut self, _version: &str) {}
    /// The session is over (HTTP: forget the session id).
    fn reset(&mut self) {}
    /// Whether the transport still works (stdio: the program has not exited).
    fn alive(&mut self) -> bool {
        true
    }
}

/// A connected MCP server.
pub struct McpClient {
    spec: ServerSpec,
    opts: ClientOptions,
    wire: Mutex<Box<dyn Wire>>,
    era: Era,
    version: String,
    info: ServerInfo,
    next_id: AtomicU64,
    /// Modern HTTP: per tool, the `x-mcp-header` mirrors of its schema (`(header name, property path)`).
    header_params: Mutex<HashMap<String, Vec<(String, Vec<String>)>>>,
}

impl std::fmt::Debug for McpClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpClient").field("era", &self.era).field("version", &self.version).field("server", &self.info.name).finish_non_exhaustive()
    }
}

fn open_wire(spec: &ServerSpec, opts: &ClientOptions) -> Result<Box<dyn Wire>, McpError> {
    match spec {
        ServerSpec::Stdio { command, args, env, cwd } => Ok(Box::new(stdio::StdioWire::spawn(command, args, env, cwd.as_deref())?)),
        ServerSpec::Http { url, auth } => Ok(Box::new(remote::HttpWire::new(url, auth.clone(), opts.timeout)?)),
    }
}

impl McpClient {
    /// Start (stdio) or reach (HTTP) the server and agree on a protocol version. Blocking.
    pub fn connect(spec: ServerSpec, opts: ClientOptions, cancel: &dyn Fn() -> bool) -> Result<McpClient, McpError> {
        let t = std::time::Instant::now();
        let (transport, place) = place_of(&spec);
        folio_log::info("mcp: conectando con un servidor externo", &[("transporte", transport.into()), ("destino", folio_log::text(&place)), ("era_conocida", opts.era_hint.map(Era::id).into())]);
        let wire = match open_wire(&spec, &opts) {
            Ok(w) => w,
            Err(e) => {
                let mut f = vec![("transporte", transport.into()), ("destino", folio_log::text(&place)), ("fase", "abrir".into()), ("tiempo_ms", folio_log::since(t))];
                f.extend(error_fields(&e));
                folio_log::warn("mcp: no se pudo conectar con el servidor externo", &f);
                return Err(e);
            }
        };
        let mut c = McpClient {
            spec,
            opts,
            wire: Mutex::new(wire),
            era: Era::Legacy,
            version: String::new(),
            info: ServerInfo::default(),
            next_id: AtomicU64::new(1),
            header_params: Mutex::new(HashMap::new()),
        };
        if let Err(e) = c.agree(cancel) {
            let mut f = vec![("transporte", transport.into()), ("destino", folio_log::text(&place)), ("fase", "negociar".into()), ("tiempo_ms", folio_log::since(t))];
            f.extend(error_fields(&e));
            if e.kind == ErrorKind::Cancelled {
                folio_log::info("mcp: conexión cancelada", &f);
            } else {
                folio_log::warn("mcp: no se pudo negociar con el servidor externo", &f);
            }
            return Err(e);
        }
        folio_log::info(
            "mcp: conectado con el servidor externo",
            &[
                ("transporte", transport.into()),
                ("destino", folio_log::text(&place)),
                ("era", c.era.id().into()),
                ("version_protocolo", folio_log::text(&c.version)),
                ("servidor", folio_log::text(&c.info.name)),
                ("servidor_version", c.info.version.as_deref().map(folio_log::text).into()),
                ("tiempo_ms", folio_log::since(t)),
            ],
        );
        Ok(c)
    }

    pub fn era(&self) -> Era {
        self.era
    }
    /// The protocol version in use.
    pub fn version(&self) -> &str {
        &self.version
    }
    pub fn server_info(&self) -> &ServerInfo {
        &self.info
    }

    fn id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    fn meta(&self, version: &str) -> Value {
        json!({
            META_VERSION: version,
            META_CLIENT_INFO: { "name": self.opts.name, "title": self.opts.title, "version": self.opts.version },
            META_CLIENT_CAPS: {},
        })
    }

    /// Era detection and the handshake (see the module docs).
    fn agree(&mut self, cancel: &dyn Fn() -> bool) -> Result<(), McpError> {
        let stdio = matches!(self.spec, ServerSpec::Stdio { .. });
        if self.opts.era_hint == Some(Era::Legacy) {
            match self.initialize(cancel) {
                Ok(()) => return Ok(()),
                Err(e) if matches!(e.kind, ErrorKind::Cancelled | ErrorKind::Auth | ErrorKind::Spawn) => return Err(e),
                Err(e) => {
                    folio_log::debug("mcp: la pista de era antigua falló, se vuelve a sondear", &[("tipo", kind_word(&e.kind).into())]);
                    self.respawn_if_dead()?
                }
            }
        }
        match self.discover(cancel, stdio) {
            Ok(()) => Ok(()),
            Err(Probe::Fatal(e)) => Err(e),
            Err(Probe::Legacy) => {
                folio_log::debug("mcp: el servidor no habla la versión moderna, se usa initialize", &[]);
                self.respawn_if_dead()?;
                self.initialize(cancel)
            }
        }
    }

    fn respawn_if_dead(&mut self) -> Result<(), McpError> {
        let dead = !self.wire.lock().unwrap_or_else(|p| p.into_inner()).alive();
        if dead {
            folio_log::info("mcp: el proceso del servidor murió durante la negociación, se arranca otra vez", &[]);
            *self.wire.lock().unwrap_or_else(|p| p.into_inner()) = open_wire(&self.spec, &self.opts)?;
        }
        Ok(())
    }

    /// `server/discover` with our modern version.
    fn discover(&mut self, cancel: &dyn Fn() -> bool, stdio: bool) -> Result<(), Probe> {
        let ours = MODERN_VERSIONS[0];
        let msg = json!({ "jsonrpc": "2.0", "id": self.id(), "method": "server/discover", "params": { "_meta": self.meta(ours) } });
        let mirror = Mirror { version: Some(ours.into()), method: Some("server/discover".into()), ..Default::default() };
        let timeout = if stdio { self.opts.probe_timeout } else { self.opts.timeout };
        let r = self.wire.lock().unwrap_or_else(|p| p.into_inner()).request(&msg, &mirror, timeout, cancel);
        let resp = match r {
            Ok(v) => v,
            Err(e) => {
                return match e.kind {
                    ErrorKind::Cancelled | ErrorKind::Auth | ErrorKind::Spawn => Err(Probe::Fatal(e)),
                    // HTTP: a 4xx with a modern error body is a modern server that refuses something of ours
                    _ if e.rpc_code().is_some_and(is_modern_error) => Err(Probe::Fatal(self.modern_refusal(e.rpc.as_ref()))),
                    ErrorKind::Transport if !stdio && e.status.is_none() => Err(Probe::Fatal(e)),
                    _ => Err(Probe::Legacy),
                };
            }
        };
        if let Some(err) = resp.get("error") {
            let code = err.get("code").and_then(Value::as_i64).unwrap_or(0);
            return if is_modern_error(code) { Err(Probe::Fatal(self.modern_refusal(Some(err)))) } else { Err(Probe::Legacy) };
        }
        let Some(result) = resp.get("result") else { return Err(Probe::Legacy) };
        let Some(supported) = result.get("supportedVersions").and_then(Value::as_array) else { return Err(Probe::Legacy) };
        let theirs: Vec<&str> = supported.iter().filter_map(Value::as_str).collect();
        let Some(v) = MODERN_VERSIONS.iter().find(|v| theirs.contains(v)) else {
            // A server that answers discover but supports none of our modern versions may still take initialize.
            if theirs.iter().any(|v| LEGACY_VERSIONS.contains(v)) {
                return Err(Probe::Legacy);
            }
            return Err(Probe::Fatal(unsupported_versions(&theirs)));
        };
        self.era = Era::Modern;
        self.version = v.to_string();
        self.info = server_info_of(result.pointer("/_meta/io.modelcontextprotocol~1serverInfo").or(result.get("serverInfo")), result.get("instructions"));
        Ok(())
    }

    fn modern_refusal(&self, err: Option<&Value>) -> McpError {
        let code = err.and_then(|e| e.get("code")).and_then(Value::as_i64).unwrap_or(0);
        if code == -32022 {
            let theirs: Vec<&str> = err.and_then(|e| e.pointer("/data/supported")).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            return unsupported_versions(&theirs);
        }
        let mut e = McpError::new(ErrorKind::Unsupported, "El servidor MCP rechazó la petición de Folio (versión moderna del protocolo).");
        e.rpc = err.cloned();
        e
    }

    /// The legacy handshake.
    fn initialize(&mut self, cancel: &dyn Fn() -> bool) -> Result<(), McpError> {
        let id = self.id();
        let mut wire = self.wire.lock().unwrap_or_else(|p| p.into_inner());
        let (v, info) = handshake(&mut **wire, &self.opts, id, cancel)?;
        drop(wire);
        self.era = Era::Legacy;
        self.version = v;
        self.info = info;
        Ok(())
    }

    /// One request in the agreed era; the `result` object, or the error. A legacy HTTP session that expired (404) is
    /// opened again once.
    fn call(&self, method: &str, mut params: Map<String, Value>, name: Option<&str>, header_params: Vec<(String, String)>, cancel: &dyn Fn() -> bool) -> Result<Value, McpError> {
        let mut mirror = Mirror { version: Some(self.version.clone()), ..Default::default() };
        if self.era == Era::Modern {
            params.insert("_meta".into(), self.meta(&self.version));
            mirror.method = Some(method.to_string());
            mirror.name = name.map(str::to_string);
            mirror.params = header_params;
        }
        let msg = json!({ "jsonrpc": "2.0", "id": self.id(), "method": method, "params": params });
        let mut wire = self.wire.lock().unwrap_or_else(|p| p.into_inner());
        let resp = match wire.request(&msg, &mirror, self.opts.timeout, cancel) {
            // A legacy HTTP session the server forgot (404 with our `Mcp-Session-Id`): a new one, then the same request.
            Err(e) if self.era == Era::Legacy && e.status == Some(404) && matches!(self.spec, ServerSpec::Http { .. }) => {
                let (v, _) = handshake(&mut **wire, &self.opts, self.id(), cancel)?;
                if v != self.version {
                    return Err(McpError::new(ErrorKind::Transport, "El servidor MCP cerró la sesión y cambió de versión. Vuelve a conectar."));
                }
                let mut msg = msg;
                msg["id"] = json!(self.id());
                wire.request(&msg, &mirror, self.opts.timeout, cancel)?
            }
            r => r?,
        };
        drop(wire);
        if let Some(err) = resp.get("error") {
            return Err(rpc_error(err));
        }
        resp.get("result").cloned().ok_or_else(|| McpError::protocol("respuesta sin resultado"))
    }

    /// Every tool of the server (`tools/list`, following `nextCursor`), at most [`MAX_TOOLS`]. Tools with a broken
    /// `x-mcp-header` are left out, as the spec asks (modern HTTP).
    pub fn list_tools(&self, cancel: &dyn Fn() -> bool) -> Result<Vec<RemoteTool>, McpError> {
        let t = std::time::Instant::now();
        let (_, place) = place_of(&self.spec);
        let r = self.list_tools_inner(cancel);
        match &r {
            Ok(tools) => folio_log::info("mcp: herramientas del servidor externo listadas", &[("destino", folio_log::text(&place)), ("herramientas", tools.len().into()), ("tiempo_ms", folio_log::since(t))]),
            Err(e) => {
                let mut f = vec![("destino", folio_log::text(&place)), ("tiempo_ms", folio_log::since(t))];
                f.extend(error_fields(e));
                folio_log::warn("mcp: no se pudo listar las herramientas del servidor externo", &f);
            }
        }
        r
    }

    fn list_tools_inner(&self, cancel: &dyn Fn() -> bool) -> Result<Vec<RemoteTool>, McpError> {
        let mut out: Vec<RemoteTool> = Vec::new();
        let mut cursor: Option<String> = None;
        let mut headers = HashMap::new();
        let http = matches!(self.spec, ServerSpec::Http { .. });
        for _ in 0..MAX_PAGES {
            let mut params = Map::new();
            if let Some(c) = &cursor {
                params.insert("cursor".into(), json!(c));
            }
            let r = self.call("tools/list", params, None, Vec::new(), cancel)?;
            for t in r.get("tools").and_then(Value::as_array).into_iter().flatten() {
                let Some(tool) = parse_tool(t) else { continue };
                if http && self.era == Era::Modern {
                    match header_mirrors(&tool.input_schema) {
                        Ok(h) if !h.is_empty() => {
                            headers.insert(tool.name.clone(), h);
                        }
                        Ok(_) => {}
                        Err(_) => continue,
                    }
                }
                if out.len() < MAX_TOOLS && !out.iter().any(|o| o.name == tool.name) {
                    out.push(tool);
                }
            }
            cursor = r.get("nextCursor").and_then(Value::as_str).filter(|c| !c.is_empty()).map(str::to_string);
            if cursor.is_none() || out.len() >= MAX_TOOLS {
                break;
            }
        }
        *self.header_params.lock().unwrap_or_else(|p| p.into_inner()) = headers;
        Ok(out)
    }

    /// Call a tool. `args` must be a JSON object. A tool that failed is `Ok` with `is_error`.
    pub fn call_tool(&self, name: &str, args: Value, cancel: &dyn Fn() -> bool) -> Result<CallResult, McpError> {
        let t = std::time::Instant::now();
        let (_, place) = place_of(&self.spec);
        // Only the size of the arguments: they can hold what the user asked.
        let args_bytes = args.to_string().len();
        let r = self.call_tool_inner(name, args, cancel);
        let mut f: Vec<(&'static str, folio_log::Value)> = vec![("destino", folio_log::text(&place)), ("herramienta", folio_log::text(name)), ("args_bytes", args_bytes.into()), ("tiempo_ms", folio_log::since(t))];
        match &r {
            Ok(res) => {
                f.push(("ok", (!res.is_error).into()));
                f.push(("partes", res.content.len().into()));
                f.push(("chars_texto", res.content.iter().map(|c| if let Content::Text(t) = c { t.chars().count() } else { 0 }).sum::<usize>().into()));
                if res.is_error {
                    // The tool ran and failed: what it says may hold data, so its text is not logged.
                    folio_log::warn("mcp: la herramienta externa devolvió un error", &f);
                } else {
                    folio_log::info("mcp: herramienta externa llamada", &f);
                }
            }
            Err(e) if e.kind == ErrorKind::Cancelled => folio_log::info("mcp: llamada a herramienta externa cancelada", &f),
            Err(e) => {
                f.extend(error_fields(e));
                folio_log::warn("mcp: la llamada a la herramienta externa falló", &f);
            }
        }
        r
    }

    fn call_tool_inner(&self, name: &str, args: Value, cancel: &dyn Fn() -> bool) -> Result<CallResult, McpError> {
        let args = match args {
            Value::Object(m) => Value::Object(m),
            Value::Null => Value::Object(Map::new()),
            _ => return Err(McpError::new(ErrorKind::Protocol, "Los argumentos de la herramienta tienen que ser un objeto JSON.")),
        };
        let header_params = match self.header_params.lock().unwrap_or_else(|p| p.into_inner()).get(name) {
            Some(paths) => paths.iter().filter_map(|(h, path)| header_value(&args, path).map(|v| (h.clone(), v))).collect(),
            None => Vec::new(),
        };
        let mut params = Map::new();
        params.insert("name".into(), json!(name));
        params.insert("arguments".into(), args);
        for _ in 0..=MAX_INPUT_RETRIES {
            let r = self.call("tools/call", params.clone(), Some(name), header_params.clone(), cancel)?;
            match r.get("resultType").and_then(Value::as_str) {
                None | Some("complete") => return Ok(parse_call_result(&r)),
                Some("input_required") => {
                    if r.get("inputRequests").and_then(Value::as_object).is_some_and(|m| !m.is_empty()) {
                        return Err(McpError::new(ErrorKind::Unsupported, "El servidor MCP pide datos al usuario durante la llamada, y Folio todavía no sabe darlos."));
                    }
                    match r.get("requestState") {
                        Some(s) => {
                            params.insert("requestState".into(), s.clone());
                        }
                        None => {
                            params.remove("requestState");
                        }
                    }
                }
                Some(_) => return Err(McpError::protocol("tipo de resultado desconocido")),
            }
        }
        Err(McpError::new(ErrorKind::Unsupported, "El servidor MCP siguió pidiendo datos y Folio dejó de intentarlo."))
    }
}

/// `initialize` → `notifications/initialized` on `wire` (legacy era): the version agreed and the server's info.
fn handshake(wire: &mut dyn Wire, opts: &ClientOptions, id: u64, cancel: &dyn Fn() -> bool) -> Result<(String, ServerInfo), McpError> {
    let msg = json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "initialize",
        "params": {
            "protocolVersion": LEGACY_VERSIONS[0],
            "capabilities": {},
            "clientInfo": { "name": opts.name, "title": opts.title, "version": opts.version },
        }
    });
    wire.reset();
    let resp = match wire.request(&msg, &Mirror::default(), opts.timeout, cancel) {
        Ok(r) => r,
        Err(e) if e.status == Some(405) || (e.status == Some(404) && e.rpc.is_none()) => {
            return Err(McpError::new(
                ErrorKind::Unsupported,
                "Esa dirección no responde como un servidor MCP «Streamable HTTP». Si es un servidor antiguo (HTTP+SSE de 2024), Folio no lo admite: revisa la URL (suele acabar en /mcp).",
            ));
        }
        Err(e) => return Err(e),
    };
    if let Some(err) = resp.get("error") {
        return Err(rpc_error(err));
    }
    let result = resp.get("result").ok_or_else(|| McpError::protocol("initialize sin resultado"))?;
    let v = result.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
    if !LEGACY_VERSIONS.contains(&v) {
        return Err(unsupported_versions(&[v]));
    }
    let info = server_info_of(result.get("serverInfo"), result.get("instructions"));
    wire.legacy_session(v);
    let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    wire.notify(&note, &Mirror { version: Some(v.to_string()), ..Default::default() })?;
    Ok((v.to_string(), info))
}

enum Probe {
    /// Not a modern server: try `initialize`.
    Legacy,
    /// Stop: the error to report.
    Fatal(McpError),
}

fn unsupported_versions(theirs: &[&str]) -> McpError {
    let list = theirs.iter().filter(|v| !v.is_empty()).copied().collect::<Vec<_>>().join(", ");
    let mut msg = String::from("El servidor MCP usa una versión del protocolo que Folio no conoce");
    if !list.is_empty() {
        msg.push_str(&format!(" ({list})"));
    }
    msg.push_str(". Folio habla 2026-07-28, 2025-11-25, 2025-06-18 y 2025-03-26.");
    McpError::new(ErrorKind::Unsupported, msg)
}

fn server_info_of(info: Option<&Value>, instructions: Option<&Value>) -> ServerInfo {
    let s = |k: &str| info.and_then(|i| i.get(k)).and_then(Value::as_str).map(str::to_string);
    ServerInfo {
        name: s("name").unwrap_or_default(),
        title: s("title"),
        version: s("version"),
        instructions: instructions.and_then(Value::as_str).map(|t| t.chars().take(2000).collect()),
    }
}

fn parse_tool(t: &Value) -> Option<RemoteTool> {
    let name = t.get("name").and_then(Value::as_str)?.to_string();
    if name.is_empty() || name.len() > 256 {
        return None;
    }
    let schema = match t.get("inputSchema") {
        Some(Value::Object(m)) => Value::Object(m.clone()),
        _ => json!({ "type": "object" }),
    };
    Some(RemoteTool {
        name,
        title: t.get("title").and_then(Value::as_str).map(str::to_string).or_else(|| t.pointer("/annotations/title").and_then(Value::as_str).map(str::to_string)),
        description: t.get("description").and_then(Value::as_str).unwrap_or("").to_string(),
        input_schema: schema,
        annotations: t.get("annotations").filter(|a| a.is_object()).cloned(),
    })
}

fn parse_call_result(r: &Value) -> CallResult {
    CallResult {
        content: r.get("content").and_then(Value::as_array).map(|a| a.iter().map(parse_content).collect()).unwrap_or_default(),
        structured: r.get("structuredContent").filter(|v| !v.is_null()).cloned(),
        is_error: r.get("isError").and_then(Value::as_bool).unwrap_or(false),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// `x-mcp-header` (Streamable HTTP, 2026-07-28 «Custom Headers from Tool Parameters»).

/// The `x-mcp-header` annotations of a tool schema: `(header name, property path)`. `Err`: an annotation breaks the
/// rules (the tool must then be left out).
pub(crate) fn header_mirrors(schema: &Value) -> Result<Vec<(String, Vec<String>)>, ()> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    walk_headers(schema, &mut Vec::new(), true, &mut out)?;
    let mut seen: Vec<String> = Vec::new();
    for (h, _) in &out {
        let l = h.to_ascii_lowercase();
        if seen.contains(&l) {
            return Err(());
        }
        seen.push(l);
    }
    Ok(out.into_iter().map(|(h, p)| (format!("Mcp-Param-{h}"), p)).collect())
}

fn walk_headers(v: &Value, path: &mut Vec<String>, reachable: bool, out: &mut Vec<(String, Vec<String>)>) -> Result<(), ()> {
    let Some(o) = v.as_object() else { return Ok(()) };
    if let Some(h) = o.get("x-mcp-header") {
        let h = h.as_str().ok_or(())?;
        let token_ok = !h.is_empty() && h.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
        let ty = o.get("type").and_then(Value::as_str).unwrap_or("");
        if !reachable || !token_ok || !matches!(ty, "string" | "integer" | "boolean") || path.is_empty() {
            return Err(());
        }
        out.push((h.to_string(), path.clone()));
    }
    for (k, sub) in o {
        match k.as_str() {
            "properties" => {
                for (name, p) in sub.as_object().into_iter().flatten() {
                    path.push(name.clone());
                    walk_headers(p, path, reachable, out)?;
                    path.pop();
                }
            }
            // Anything under these is not statically reachable: an annotation there is invalid.
            "items" | "prefixItems" | "additionalProperties" | "oneOf" | "anyOf" | "allOf" | "not" | "if" | "then" | "else" | "$defs" | "definitions" => {
                for s in sub.as_array().map(|a| a.iter().collect::<Vec<_>>()).unwrap_or_else(|| vec![sub]) {
                    walk_headers(s, path, false, out)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn header_value(args: &Value, path: &[String]) -> Option<String> {
    let mut v = args;
    for k in path {
        v = v.get(k)?;
    }
    let s = match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) if n.is_i64() || n.is_u64() => n.to_string(),
        _ => return None,
    };
    Some(encode_header_value(&s))
}

/// A header value as the spec's «Value Encoding» asks: plain visible ASCII as is, anything else (or a value that looks
/// like the sentinel) as `=?base64?…?=`.
pub(crate) fn encode_header_value(s: &str) -> String {
    use base64::Engine;
    let plain = !s.is_empty()
        && s.bytes().all(|b| (0x20..=0x7e).contains(&b) || b == b'\t')
        && !s.starts_with([' ', '\t'])
        && !s.ends_with([' ', '\t'])
        && !(s.starts_with("=?base64?") && s.ends_with("?="));
    if plain { s.to_string() } else { format!("=?base64?{}?=", base64::engine::general_purpose::STANDARD.encode(s.as_bytes())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_values_are_encoded_when_needed() {
        assert_eq!(encode_header_value("us-west1"), "us-west1");
        assert_eq!(encode_header_value("Hello, 世界"), "=?base64?SGVsbG8sIOS4lueVjA==?=");
        assert_eq!(encode_header_value(" padded "), "=?base64?IHBhZGRlZCA=?=");
        assert_eq!(encode_header_value("line1\nline2"), "=?base64?bGluZTEKbGluZTI=?=");
        assert_eq!(encode_header_value("=?base64?literal?="), "=?base64?PT9iYXNlNjQ/bGl0ZXJhbD89?=");
    }

    #[test]
    fn x_mcp_header_rules() {
        let ok = json!({"type":"object","properties":{"region":{"type":"string","x-mcp-header":"Region"},"q":{"type":"string"},
            "nested":{"type":"object","properties":{"n":{"type":"integer","x-mcp-header":"N"}}}}});
        let h = header_mirrors(&ok).unwrap();
        assert_eq!(h, vec![("Mcp-Param-Region".to_string(), vec!["region".to_string()]), ("Mcp-Param-N".to_string(), vec!["nested".to_string(), "n".to_string()])]);
        assert_eq!(header_value(&json!({"region":"eu","nested":{"n":42}}), &["nested".into(), "n".into()]).as_deref(), Some("42"));
        assert!(header_value(&json!({}), &["region".into()]).is_none());
        // under items: invalid; number type: invalid; duplicate (case-insensitive): invalid
        assert!(header_mirrors(&json!({"properties":{"a":{"type":"array","items":{"type":"string","x-mcp-header":"A"}}}})).is_err());
        assert!(header_mirrors(&json!({"properties":{"a":{"type":"number","x-mcp-header":"A"}}})).is_err());
        assert!(header_mirrors(&json!({"properties":{"a":{"type":"string","x-mcp-header":"A"},"b":{"type":"string","x-mcp-header":"a"}}})).is_err());
        assert!(header_mirrors(&json!({"properties":{"a":{"type":"string","x-mcp-header":"bad header"}}})).is_err());
    }

    #[test]
    fn results_become_text_for_the_model() {
        let r = parse_call_result(&json!({"content":[{"type":"text","text":"Hola"},{"type":"image","data":"xx","mimeType":"image/png"},
            {"type":"resource","resource":{"uri":"file:///a","text":"secreto"}},{"type":"resource_link","uri":"u","name":"Doc"}],"isError":false}));
        let t = r.to_text(10_000);
        assert!(t.starts_with("Hola"));
        assert!(t.contains("(imagen no incluida: image/png)"));
        assert!(t.contains("(recurso no incluido: file:///a)") && !t.contains("secreto"));
        assert!(t.contains("Doc"));
        let s = parse_call_result(&json!({"content":[],"structuredContent":{"n":1}}));
        assert_eq!(s.to_text(100), "{\"n\":1}");
        let long = parse_call_result(&json!({"content":[{"type":"text","text":"abcdefghij"}]}));
        assert!(long.to_text(4).starts_with("abcd\n… (recortado"));
    }

    #[test]
    fn hints_are_read_but_default_to_unsafe() {
        let t = |a: Value| RemoteTool { name: "x".into(), title: None, description: String::new(), input_schema: json!({}), annotations: Some(a) };
        assert!(t(json!({"readOnlyHint":true})).read_only_hint());
        assert!(!t(json!({"readOnlyHint":true})).destructive_hint());
        assert!(t(json!({})).destructive_hint());
        assert!(!t(json!({"destructiveHint":false})).destructive_hint());
    }
}
