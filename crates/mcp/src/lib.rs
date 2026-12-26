//! Folio's local MCP server (Model Context Protocol).
//!
//! Protocol + transport + security; it knows nothing about notebooks. The app implements [`McpHost`]
//! (which tools exist, what they do, whether a client is allowed) and starts an [`McpServer`].
//!
//! # Transport
//!
//! Streamable HTTP on `POST /mcp`, bound only to `127.0.0.1` (default port [`DEFAULT_PORT`], as the old
//! app). Replies are always `application/json` (the spec lets the server pick JSON or SSE per request;
//! we never need to stream). `GET` answers 405 and `DELETE` ends a legacy session.
//!
//! # Protocol versions ("dual-era" server)
//!
//! - Modern, stateless: **2026-07-28** (current revision). Every request carries its version, client
//!   info and capabilities in `params._meta`, mirrored in `MCP-Protocol-Version`, `Mcp-Method` and
//!   `Mcp-Name` headers (validated, `-32020` HeaderMismatch); `server/discover`, `tools/list`,
//!   `tools/call`; results carry `resultType` and `_meta["io.modelcontextprotocol/serverInfo"]`;
//!   unsupported versions get `-32022` with the supported list.
//!   - https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning
//!   - https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http
//!   - https://modelcontextprotocol.io/specification/2026-07-28/basic/index (`_meta`, error codes)
//!   - https://modelcontextprotocol.io/specification/2026-07-28/server/discover
//!   - https://modelcontextprotocol.io/specification/2026-07-28/server/tools
//! - Legacy, with the `initialize` handshake and an `Mcp-Session-Id`: **2025-11-25**, **2025-06-18**,
//!   **2025-03-26** (the first with Streamable HTTP; the only one with JSON-RPC batches, which are
//!   accepted only in a session negotiated at that version). `initialize`, `notifications/initialized`,
//!   `ping`, `tools/list`, `tools/call`. An unknown requested version negotiates to 2025-11-25.
//!   2024-11-05 used the old HTTP+SSE transport and is not served.
//!   - https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle
//!   - https://modelcontextprotocol.io/specification/2025-11-25/basic/transports
//!   - https://modelcontextprotocol.io/specification/2025-06-18/changelog (batching removed)
//!
//! Clients today (Claude Desktop through `mcp-remote`, Cursor) still speak the legacy era.
//!
//! # Security
//!
//! - Listens on 127.0.0.1 only; a busy port is an error ([`StartError::PortInUse`]), never another port.
//! - `Host` must be `127.0.0.1:<port>` or `localhost:<port>` and `Origin`, when present, must be in the
//!   allow-list (403 otherwise): DNS rebinding (spec "Security Warning" of both transports pages).
//! - `Authorization: Bearer <token>` on every request, compared in constant time; otherwise 401 with a
//!   JSON-RPC error `-32001` like the old app.
//! - A client name seen for the first time is put to the user through [`McpHost::approve_client`].
//! - Bodies are limited ([`McpConfig::max_body_bytes`]); nothing from bodies is logged.

//! # Client
//!
//! [`client`] is the other direction: Quill using other MCP servers (stdio and Streamable HTTP, both eras,
//! OAuth). See its module docs.

pub mod bridge;
pub mod client;
mod http;
mod protocol;
mod server;

pub use server::McpServer;

use std::fmt;
use web_time::Duration;

/// Port of the old Folio integrations bridge, kept so existing client configs keep working.
pub const DEFAULT_PORT: u16 = 45831;

/// Modern (stateless, per-request `_meta`) protocol versions, newest first.
pub const MODERN_VERSIONS: &[&str] = &["2026-07-28"];
/// Legacy (initialize handshake + session) protocol versions served over Streamable HTTP, newest first.
pub const LEGACY_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];

/// Every supported protocol version, newest first.
pub fn supported_versions() -> Vec<&'static str> {
    MODERN_VERSIONS.iter().chain(LEGACY_VERSIONS).copied().collect()
}

/// JSON-RPC error code for a missing or wrong bearer token (same as the old app; HTTP 401).
pub const ERR_UNAUTHORIZED: i64 = -32001;
/// JSON-RPC error code when the user did not allow this client (application-defined, outside the
/// JSON-RPC reserved range as MCP 2026-07-28 asks for new codes).
pub const ERR_CLIENT_DENIED: i64 = -31001;

/// Server settings. Build with [`McpConfig::new`] and change the fields you need.
#[derive(Clone)]
pub struct McpConfig {
    /// Port on 127.0.0.1. `0` picks a free one (tests); read it back with [`McpServer::local_addr`].
    pub port: u16,
    /// Bearer token clients must send. At least 32 visible ASCII characters (see [`new_token`]).
    pub token: String,
    /// Browser origins allowed to call (e.g. `http://localhost:6274` for the MCP Inspector). Requests
    /// without `Origin` (desktop clients) are always allowed; any other `Origin` gets 403.
    pub allowed_origins: Vec<String>,
    /// Largest accepted request body, in bytes (413 above it).
    pub max_body_bytes: usize,
    /// `serverInfo.name`.
    pub server_name: String,
    /// `serverInfo.title` (display name).
    pub server_title: String,
    /// `serverInfo.version`.
    pub server_version: String,
    /// Optional `instructions` for the model, returned by `initialize` / `server/discover`.
    pub instructions: Option<String>,
}

impl McpConfig {
    pub fn new(token: impl Into<String>) -> Self {
        McpConfig {
            port: DEFAULT_PORT,
            token: token.into(),
            allowed_origins: Vec::new(),
            max_body_bytes: 4 * 1024 * 1024,
            server_name: "folio".into(),
            server_title: "Folio".into(),
            server_version: env!("CARGO_PKG_VERSION").into(),
            instructions: None,
        }
    }
}

impl fmt::Debug for McpConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never print the token.
        f.debug_struct("McpConfig")
            .field("port", &self.port)
            .field("allowed_origins", &self.allowed_origins)
            .field("max_body_bytes", &self.max_body_bytes)
            .finish_non_exhaustive()
    }
}

/// Who is calling, as the client describes itself (self-reported: the token is the real check).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientInfo {
    /// `clientInfo.name` (e.g. `claude-ai`, `cursor-vscode`, `mcp-remote`…). Empty if the client sent
    /// none (allowed in 2026-07-28); the app should show it as an unnamed app.
    pub name: String,
    /// The bridge in between, split off the name: `"claude-ai (via mcp-remote 0.18.3)"` arrives as
    /// `name: "claude-ai"`, `via: Some("mcp-remote 0.18.3")`. Approve by `name`.
    pub via: Option<String>,
    /// `clientInfo.title`, if any.
    pub title: Option<String>,
    /// `clientInfo.version`, if any.
    pub version: Option<String>,
    /// Protocol version in use for this request or session.
    pub protocol_version: String,
}

/// One tool as listed to clients.
#[derive(Clone, Debug)]
pub struct ToolDescriptor {
    /// Unique name: 1–128 of `A-Z a-z 0-9 _ - .` (spec SHOULD).
    pub name: String,
    /// Optional display name (omitted for clients on 2025-03-26, which has no `title`).
    pub title: Option<String>,
    pub description: String,
    /// JSON Schema object for the arguments (never `null`; `{"type":"object","additionalProperties":false}`
    /// for no arguments).
    pub input_schema: serde_json::Value,
    /// Optional `annotations` (`readOnlyHint`, `destructiveHint`…).
    pub annotations: Option<serde_json::Value>,
}

/// What a tool call returns: one text block. `is_error` marks an execution error the model can act on
/// (locked notebook, page not readable, permission denied…), not a protocol error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolResult {
    pub text: String,
    pub is_error: bool,
}

impl ToolResult {
    pub fn ok(text: impl Into<String>) -> Self {
        ToolResult { text: text.into(), is_error: false }
    }
    pub fn error(text: impl Into<String>) -> Self {
        ToolResult { text: text.into(), is_error: true }
    }
}

/// One line for the app's log: no bodies, no arguments, no tokens.
#[derive(Clone, Debug)]
pub struct RequestEvent {
    /// JSON-RPC method (`tools/call`…), `batch`, or the HTTP method when there was no JSON-RPC message.
    pub method: String,
    /// Tool name for `tools/call`.
    pub tool: Option<String>,
    pub status: u16,
    pub elapsed: Duration,
}

/// What the app provides. Every method runs on a connection thread and may block (a permission dialog):
/// the server keeps serving other connections meanwhile and holds no lock across these calls, except
/// that `approve_client` calls for the same client name are serialised, so the user is asked once.
pub trait McpHost: Send + Sync + 'static {
    /// Called for the `initialize` of a legacy session (not for mcp-remote's transport probe, which is
    /// asked on its first tool request instead) and for every modern `tools/list` / `tools/call`. Return quickly for a name already approved (the app keeps the list and revokes it
    /// in Settings; also call [`McpServer::forget_client`] then). Block while asking the user otherwise.
    fn approve_client(&self, client: &ClientInfo) -> bool;
    /// Tools available to this client now (deterministic order). With no notebook open or a locked one,
    /// return the tools anyway and answer each call with a clear [`ToolResult::error`].
    fn list_tools(&self, client: &ClientInfo) -> Vec<ToolDescriptor>;
    /// Runs a tool that `list_tools` returned (the server checks the name first). `args` is a JSON object.
    fn call_tool(&self, client: &ClientInfo, name: &str, args: serde_json::Value) -> ToolResult;
    /// [`McpHost::call_tool`] with the request's `params._meta`, which the server calls. Default: ignores it.
    /// (GitHub Copilot CLI 1.0.127 puts its ACP tool call id there as `com.github.copilot/toolCallId`.)
    fn call_tool_with_meta(&self, client: &ClientInfo, name: &str, args: serde_json::Value, _meta: Option<&serde_json::Value>) -> ToolResult {
        self.call_tool(client, name, args)
    }
    /// One event per HTTP exchange, for the app's log. Default: nothing.
    fn on_request(&self, _event: &RequestEvent) {}
}

/// Why the server did not start. `Display` is in Spanish, ready for the settings screen.
#[derive(Debug)]
pub enum StartError {
    /// Another program already listens on the port.
    PortInUse(u16),
    /// The system does not let Folio use the port (e.g. a Windows excluded port range).
    PortNotAllowed(u16),
    /// The token is shorter than 32 characters or has spaces / non-ASCII characters.
    InvalidToken,
    Io(std::io::Error),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartError::PortInUse(p) => {
                write!(f, "{}", folio_i18n::tr!("net-mcp-port-in-use", port = p.to_string()))
            }
            StartError::PortNotAllowed(p) => {
                write!(f, "{}", folio_i18n::tr!("net-mcp-port-not-allowed", port = p.to_string()))
            }
            StartError::InvalidToken => write!(f, "{}", folio_i18n::tr!("net-mcp-bad-token")),
            StartError::Io(e) => write!(f, "{}", folio_i18n::tr!("net-mcp-server-open", why = e.to_string())),
        }
    }
}

impl std::error::Error for StartError {}

/// Which client a configuration snippet is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientKind {
    /// `claude_desktop_config.json`: Claude Desktop only launches local (stdio) servers from this file,
    /// so it goes through the `mcp-remote` bridge with `npx` (needs Node.js), as the old app did.
    /// Header passed through `env` because Claude Desktop on Windows does not escape spaces in `args`;
    /// `--no-oauth` so a 401 is reported instead of opening a browser for an OAuth sign-in.
    /// Source: mcp-remote README (npm `mcp-remote` 0.18.3, https://github.com/punkpeye/mcp-remote).
    ClaudeDesktop,
    /// Cursor `mcp.json` (`~/.cursor/mcp.json` or `.cursor/mcp.json`): `url` + `headers`.
    /// Source: https://cursor.com/docs/context/mcp
    Cursor,
    /// Claude Code: a command to run in a terminal, `claude mcp add --transport http --scope user …
    /// --header "Authorization: Bearer …"` (user scope, so no project file carries the token).
    /// Source: https://code.claude.com/docs/en/mcp (read 2026-12-15).
    ClaudeCode,
    /// GitHub Copilot: `copilot mcp add --transport http --header "…" folio <url>`, which writes
    /// `~/.copilot/mcp-config.json`; VS Code's Copilot chat reads that same file. Copilot Business and Enterprise
    /// need the organization's «MCP servers in Copilot» policy («disabled by default»).
    /// Sources: https://docs.github.com/en/copilot/how-tos/copilot-cli/customize-copilot/add-mcp-servers,
    /// https://code.visualstudio.com/docs/copilot/customization/mcp-servers and
    /// https://docs.github.com/en/copilot/concepts/context/mcp (read 2026-12-15).
    Copilot,
    /// URL and header only, for any client that takes a Streamable HTTP server.
    Generic,
}

/// What a user pastes to connect a client: the JSON for its configuration file (pretty-printed) or, for the
/// clients with an `mcp add` command, that command (double quotes: the same line works in PowerShell, cmd, bash
/// and zsh, as the token is hex and the URL has no spaces). `url` is [`McpServer::url`]; the token goes in the
/// clear because these files are how clients store it.
pub fn client_config(kind: ClientKind, url: &str, token: &str) -> String {
    use serde_json::json;
    let bearer = format!("Bearer {token}");
    let value = match kind {
        ClientKind::ClaudeCode => {
            return format!("claude mcp add --transport http --scope user folio {url} --header \"Authorization: {bearer}\"");
        }
        ClientKind::Copilot => {
            return format!("copilot mcp add --transport http --header \"Authorization: {bearer}\" folio {url}");
        }
        ClientKind::ClaudeDesktop => json!({
            "mcpServers": {
                "folio": {
                    "command": "npx",
                    "args": ["-y", "mcp-remote", url, "--header", "Authorization:${AUTH_HEADER}", "--no-oauth"],
                    "env": { "AUTH_HEADER": bearer }
                }
            }
        }),
        ClientKind::Cursor => json!({
            "mcpServers": {
                "folio": { "url": url, "headers": { "Authorization": bearer } }
            }
        }),
        ClientKind::Generic => json!({ "url": url, "headers": { "Authorization": bearer } }),
    };
    serde_json::to_string_pretty(&value).unwrap_or_default()
}

/// A new bearer token: 32 bytes from the OS random generator, as 64 hex characters.
pub fn new_token() -> String {
    random_hex(32)
}

pub fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    getrandom::fill(&mut b).expect("operating system random generator failed");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_64_hex_and_random() {
        let a = new_token();
        let b = new_token();
        assert_eq!(a.len(), 64);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn client_configs_carry_url_and_header() {
        let url = "http://127.0.0.1:45831/mcp";
        let tok = "abc";
        let cd: serde_json::Value = serde_json::from_str(&client_config(ClientKind::ClaudeDesktop, url, tok)).unwrap();
        let s = &cd["mcpServers"]["folio"];
        assert_eq!(s["command"], "npx");
        assert_eq!(s["args"][1], "mcp-remote");
        assert_eq!(s["args"][2], url);
        assert_eq!(s["args"][4], "Authorization:${AUTH_HEADER}");
        assert!(s["args"].as_array().unwrap().iter().all(|a| !a.as_str().unwrap().contains(' ')));
        assert_eq!(s["env"]["AUTH_HEADER"], "Bearer abc");
        let cu: serde_json::Value = serde_json::from_str(&client_config(ClientKind::Cursor, url, tok)).unwrap();
        assert_eq!(cu["mcpServers"]["folio"]["url"], url);
        assert_eq!(cu["mcpServers"]["folio"]["headers"]["Authorization"], "Bearer abc");
        let g: serde_json::Value = serde_json::from_str(&client_config(ClientKind::Generic, url, tok)).unwrap();
        assert_eq!(g["headers"]["Authorization"], "Bearer abc");
        assert_eq!(
            client_config(ClientKind::ClaudeCode, url, tok),
            "claude mcp add --transport http --scope user folio http://127.0.0.1:45831/mcp --header \"Authorization: Bearer abc\""
        );
        assert_eq!(
            client_config(ClientKind::Copilot, url, tok),
            "copilot mcp add --transport http --header \"Authorization: Bearer abc\" folio http://127.0.0.1:45831/mcp"
        );
    }

    #[test]
    fn versions_newest_first() {
        let v = supported_versions();
        assert_eq!(v[0], "2026-07-28");
        assert_eq!(v.last().copied(), Some("2025-03-26"));
    }
}
