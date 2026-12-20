//! Quill using other apps' MCP servers (Ajustes › Quill › «Herramientas externas (MCP)»; docs/QUILL_ARQUITECTURA.md,
//! «Herramientas externas (cliente MCP)»). The protocol is `folio_mcp::client`; the naming and trimming for the model
//! `folio_quill::external`; the permission cards `host.rs` / `changes.rs`; the page `settings_ext_mcp.rs`.
//!
//! - **Definitions per installation** (`quill.json`, key `externalMcp`): name, on/off, how to reach it (a program of
//!   this computer: order, arguments, the *names* of its variables, folder; or a remote address with no
//!   authentication, a header, or OAuth sign-in), the tools last listed with their on/off and rule. The tools are
//!   used with the open notebook, like Quill.
//! - **Secrets** only in the system keyring, one entry per server `quill/mcp-server/<id>` holding a small JSON
//!   (`header`, `env` values, `oauth` session). Never in `quill.json`, logs or errors; without a keyring, only for
//!   this session (`keys.rs`).
//! - **Connections** are kept open while used ([`client`]) and dropped after [`IDLE`] unused, when the server's
//!   definition changes or it is switched off; a local program dies with its connection.
//! - **Per question** ([`turn_tools`]): only enabled servers, enabled tools and tools not in «Nunca», as listed last
//!   time («Probar» or the last connection), at most `folio_quill::external::MAX_TOOLS`.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use folio_i18n::tr;
use folio_llm::{CancelToken, ToolSpec};
use folio_mcp::client::oauth::{self, OAuthTokens, StoredAuth};
use folio_mcp::client::{CallResult, ClientOptions, Era, ErrorKind, HttpAuth, McpClient, McpError, RemoteTool, ServerSpec};
use folio_quill::external;
use folio_quill::tools::Rule;
use serde_json::{Map, Value, json};
use zeroize::Zeroizing;

use super::keys::{self, KeyPlace};

/// The keyring entry of a server's secrets.
pub fn secret_entry(id: &str) -> String {
    format!("quill/mcp-server/{id}")
}

/// A connection unused this long is closed (a local program is stopped).
pub const IDLE: Duration = Duration::from_secs(10 * 60);
/// Longest wait for one call of an external tool.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(90);

// ------------------------------------------------------------------ definitions

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteAuth {
    None,
    /// A fixed header (`Authorization: Bearer …`, `X-Api-Key: …`): its name here, its value in the keyring.
    Header { name: String },
    /// Sign-in in the browser (MCP authorization). `client_id`: one the server's administrator gave (empty: Folio
    /// registers itself).
    OAuth { client_id: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Transport {
    /// A program of this computer, spoken to over stdin/stdout. `env`: the variables' names (values in the keyring).
    Local { command: String, args: Vec<String>, env: Vec<String>, cwd: String },
    Remote { url: String, auth: RemoteAuth },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExtTool {
    pub name: String,
    pub title: Option<String>,
    pub description: String,
    pub schema: Value,
    /// What the server says about it (hints; Folio asks anyway).
    pub read_only: bool,
    pub destructive: bool,
    pub enabled: bool,
    pub rule: Rule,
}

impl ExtTool {
    pub fn label(&self) -> String {
        self.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| self.name.clone())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExtServer {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub transport: Transport,
    /// As listed last time.
    pub tools: Vec<ExtTool>,
    /// The protocol era found last time (`modern` / `legacy`), to skip the probe.
    pub era: Option<String>,
}

impl ExtServer {
    pub fn new(name: &str, transport: Transport) -> Self {
        Self { id: folio_mcp::random_hex(8), name: name.trim().to_string(), enabled: true, transport, tools: Vec::new(), era: None }
    }

    /// The name shown («Servidor sin nombre» when empty).
    pub fn label(&self) -> String {
        if self.name.trim().is_empty() { tr!("quillset-ext-unnamed") } else { self.name.trim().to_string() }
    }

    /// Where it runs, in a few words.
    pub fn place(&self) -> String {
        match &self.transport {
            Transport::Local { command, .. } => {
                let prog = std::path::Path::new(command.trim()).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_else(|| command.clone());
                tr!("quillset-ext-place-local", prog = prog.as_str())
            }
            Transport::Remote { url, .. } => tr!("quillset-ext-place-remote", host = host_of(url)),
        }
    }

    /// Whether a `place()` text (stored in an ask, possibly in the other language) is a remote server.
    pub fn place_is_remote(place: &str) -> bool {
        place.starts_with("Remoto") || place.starts_with("Remote")
    }

    pub fn is_remote(&self) -> bool {
        matches!(self.transport, Transport::Remote { .. })
    }

    pub fn uses_oauth(&self) -> bool {
        matches!(self.transport, Transport::Remote { auth: RemoteAuth::OAuth { .. }, .. })
    }

    fn key(&self) -> String {
        transport_json(&self.transport).to_string()
    }
}

pub fn host_of(url: &str) -> String {
    url.split("://").nth(1).unwrap_or(url).split(['/', '?', '#']).next().unwrap_or(url).to_string()
}

/// All the servers (per installation).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExtPrefs {
    pub servers: Vec<ExtServer>,
}

fn transport_json(t: &Transport) -> Value {
    match t {
        Transport::Local { command, args, env, cwd } => json!({ "type": "local", "command": command, "args": args, "env": env, "cwd": cwd }),
        Transport::Remote { url, auth } => {
            let auth = match auth {
                RemoteAuth::None => json!({ "kind": "none" }),
                RemoteAuth::Header { name } => json!({ "kind": "header", "name": name }),
                RemoteAuth::OAuth { client_id } => json!({ "kind": "oauth", "clientId": client_id }),
            };
            json!({ "type": "remote", "url": url, "auth": auth })
        }
    }
}

fn strs(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

fn transport_from(v: &Value) -> Option<Transport> {
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    match v.get("type").and_then(Value::as_str)? {
        "local" => Some(Transport::Local { command: s("command"), args: strs(v.get("args")), env: strs(v.get("env")), cwd: s("cwd") }),
        "remote" => {
            let a = v.get("auth").cloned().unwrap_or(Value::Null);
            let a_s = |k: &str| a.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            let auth = match a.get("kind").and_then(Value::as_str).unwrap_or("none") {
                "header" => RemoteAuth::Header { name: a_s("name") },
                "oauth" => RemoteAuth::OAuth { client_id: a_s("clientId") },
                _ => RemoteAuth::None,
            };
            Some(Transport::Remote { url: s("url"), auth })
        }
        _ => None,
    }
}

impl ExtPrefs {
    pub fn from_json(v: Option<&Value>) -> Self {
        let Some(list) = v.and_then(|v| v.get("servers")).and_then(Value::as_array) else { return Self::default() };
        let servers = list
            .iter()
            .filter_map(|s| {
                let id = s.get("id")?.as_str()?.to_string();
                let tools = s
                    .get("tools")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|t| {
                                Some(ExtTool {
                                    name: t.get("name")?.as_str()?.to_string(),
                                    title: t.get("title").and_then(Value::as_str).map(str::to_string),
                                    description: t.get("description").and_then(Value::as_str).unwrap_or("").to_string(),
                                    schema: t.get("schema").cloned().unwrap_or_else(|| json!({ "type": "object" })),
                                    read_only: t.get("readOnly").and_then(Value::as_bool).unwrap_or(false),
                                    destructive: t.get("destructive").and_then(Value::as_bool).unwrap_or(false),
                                    enabled: t.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                                    rule: t.get("rule").and_then(|r| serde_json::from_value(r.clone()).ok()).unwrap_or_default(),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                Some(ExtServer {
                    id,
                    name: s.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                    enabled: s.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                    transport: transport_from(s.get("transport")?)?,
                    tools,
                    era: s.get("era").and_then(Value::as_str).map(str::to_string),
                })
            })
            .collect();
        Self { servers }
    }

    pub fn to_json(&self) -> Value {
        let servers: Vec<Value> = self
            .servers
            .iter()
            .map(|s| {
                let tools: Vec<Value> = s
                    .tools
                    .iter()
                    .map(|t| {
                        json!({
                            "name": t.name, "title": t.title, "description": t.description, "schema": t.schema,
                            "readOnly": t.read_only, "destructive": t.destructive, "enabled": t.enabled, "rule": t.rule,
                        })
                    })
                    .collect();
                json!({ "id": s.id, "name": s.name, "enabled": s.enabled, "transport": transport_json(&s.transport), "tools": tools, "era": s.era })
            })
            .collect();
        json!({ "servers": servers })
    }

    pub fn get(&self, id: &str) -> Option<&ExtServer> {
        self.servers.iter().find(|s| s.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut ExtServer> {
        self.servers.iter_mut().find(|s| s.id == id)
    }
}

/// The tools just listed, keeping the user's on/off and rule of the ones already known.
pub fn merge_tools(old: &[ExtTool], new: &[RemoteTool]) -> Vec<ExtTool> {
    new.iter()
        .map(|t| {
            let prev = old.iter().find(|o| o.name == t.name);
            ExtTool {
                name: t.name.clone(),
                title: t.title.clone(),
                description: t.description.clone(),
                schema: t.input_schema.clone(),
                read_only: t.read_only_hint(),
                destructive: t.destructive_hint(),
                enabled: prev.map(|p| p.enabled).unwrap_or(true),
                rule: prev.map(|p| p.rule).unwrap_or_default(),
            }
        })
        .collect()
}

// ------------------------------------------------------------------ secrets

/// A server's secrets (in the keyring as one JSON).
#[derive(Clone, Default)]
pub struct Secrets {
    pub header: Option<Zeroizing<String>>,
    pub env: BTreeMap<String, Zeroizing<String>>,
    pub oauth: Option<StoredAuth>,
}

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Secrets").field("header", &self.header.is_some()).field("env", &self.env.keys().collect::<Vec<_>>()).field("oauth", &self.oauth.is_some()).finish()
    }
}

impl Secrets {
    fn to_json(&self) -> Zeroizing<String> {
        let env: Map<String, Value> = self.env.iter().map(|(k, v)| (k.clone(), json!(v.as_str()))).collect();
        Zeroizing::new(json!({ "header": self.header.as_ref().map(|h| h.as_str()), "env": env, "oauth": self.oauth.as_ref().map(StoredAuth::to_json) }).to_string())
    }

    fn from_json(s: &str) -> Self {
        let Ok(v) = serde_json::from_str::<Value>(s) else { return Self::default() };
        Self {
            header: v.get("header").and_then(Value::as_str).map(|h| Zeroizing::new(h.to_string())),
            env: v.get("env").and_then(Value::as_object).map(|m| m.iter().filter_map(|(k, x)| Some((k.clone(), Zeroizing::new(x.as_str()?.to_string())))).collect()).unwrap_or_default(),
            oauth: v.get("oauth").and_then(StoredAuth::from_json),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.header.is_none() && self.env.is_empty() && self.oauth.is_none()
    }
}

/// Read a server's secrets (blocking: off the UI thread).
pub fn load_secrets(id: &str) -> (Secrets, Option<KeyPlace>) {
    match keys::read_named(&secret_entry(id)) {
        Some((s, place)) => (Secrets::from_json(&s), Some(place)),
        None => (Secrets::default(), None),
    }
}

/// Save a server's secrets (blocking). Empty secrets remove the entry.
pub fn save_secrets(id: &str, s: &Secrets) -> Result<Option<KeyPlace>, String> {
    if s.is_empty() {
        keys::erase_named(&secret_entry(id));
        return Ok(None);
    }
    keys::put_named(&secret_entry(id), &s.to_json()).map(Some)
}

pub fn delete_secrets(id: &str) {
    keys::erase_named(&secret_entry(id));
}

// ------------------------------------------------------------------ connections

fn options(server: &ExtServer) -> ClientOptions {
    ClientOptions {
        name: "folio".into(),
        title: "Folio (Quill)".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        timeout: CALL_TIMEOUT,
        probe_timeout: Duration::from_secs(5),
        era_hint: server.era.as_deref().and_then(Era::from_id),
    }
}

/// How to reach a server, with its secrets (blocking: reads the keyring).
pub fn spec_of(server: &ExtServer) -> ServerSpec {
    let (sec, _) = load_secrets(&server.id);
    match &server.transport {
        Transport::Local { command, args, env, cwd } => ServerSpec::Stdio {
            command: command.trim().to_string(),
            args: args.clone(),
            env: env.iter().filter_map(|k| Some((k.clone(), sec.env.get(k)?.clone()))).collect(),
            cwd: (!cwd.trim().is_empty()).then(|| std::path::PathBuf::from(cwd.trim())),
        },
        Transport::Remote { url, auth } => {
            let auth = match auth {
                RemoteAuth::None => HttpAuth::None,
                RemoteAuth::Header { name } => match &sec.header {
                    Some(v) => HttpAuth::Header { name: name.trim().to_string(), value: v.clone() },
                    None => HttpAuth::None,
                },
                RemoteAuth::OAuth { .. } => {
                    let id = server.id.clone();
                    // a refreshed (rotated) session is kept; a finished one forgotten
                    HttpAuth::Bearer(OAuthTokens::new(sec.oauth.clone(), move |s| {
                        let (mut cur, _) = load_secrets(&id);
                        cur.oauth = s.cloned();
                        let _ = save_secrets(&id, &cur);
                    }))
                }
            };
            ServerSpec::Http { url: url.trim().to_string(), auth }
        }
    }
}

struct Entry {
    key: String,
    client: Arc<McpClient>,
    used: Instant,
}

fn pool() -> &'static Mutex<HashMap<String, Entry>> {
    static P: OnceLock<Mutex<HashMap<String, Entry>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Close idle connections (called with every use and by the settings page).
pub fn prune() {
    let old: Vec<Entry> = {
        let mut p = lock(pool());
        let ids: Vec<String> = p.iter().filter(|(_, e)| e.used.elapsed() > IDLE).map(|(k, _)| k.clone()).collect();
        ids.into_iter().filter_map(|k| p.remove(&k)).collect()
    };
    if !old.is_empty() {
        crate::diag::info("mcp: idle external connections closed", &[("connections", old.len().into()), ("idle_s", IDLE.as_secs().into())]);
    }
    drop(old); // outside the lock: a local program may take a moment to stop
}

/// Close a server's connection (its definition or secrets changed, it was switched off or removed).
pub fn forget(id: &str) {
    let e = lock(pool()).remove(id);
    if e.is_some() {
        crate::diag::debug("mcp: external connection closed", &[("server", crate::diag::text(id))]);
    }
    drop(e);
}

/// An open connection to the server (opened now if needed). Blocking.
pub fn client(server: &ExtServer, cancel: &dyn Fn() -> bool) -> Result<Arc<McpClient>, McpError> {
    prune();
    let key = server.key();
    if let Some(e) = lock(pool()).get_mut(&server.id).filter(|e| e.key == key) {
        e.used = Instant::now();
        return Ok(e.client.clone());
    }
    forget(&server.id);
    crate::diag::debug("mcp: opening an external connection", &[("server", crate::diag::text(&server.id)), ("transport", if server.is_remote() { "remote" } else { "local" }.into()), ("oauth", server.uses_oauth().into())]);
    let c = Arc::new(McpClient::connect(spec_of(server), options(server), cancel)?);
    lock(pool()).insert(server.id.clone(), Entry { key, client: c.clone(), used: Instant::now() });
    Ok(c)
}

/// What «Probar» found.
#[derive(Clone, Debug)]
pub struct Probe {
    pub era: Era,
    pub version: String,
    pub server_name: String,
    pub tools: Vec<RemoteTool>,
}

/// Connect afresh and list the tools («Probar», and after a sign-in). Blocking.
pub fn probe(server: &ExtServer, cancel: &dyn Fn() -> bool) -> Result<Probe, McpError> {
    forget(&server.id);
    let mut s = server.clone();
    s.era = None;
    let c = client(&s, cancel)?;
    let tools = c.list_tools(cancel)?;
    crate::diag::info("mcp: external server test done", &[("server", crate::diag::text(&server.id)), ("era", c.era().id().into()), ("tools", tools.len().into())]);
    Ok(Probe { era: c.era(), version: c.version().to_string(), server_name: c.server_info().name.clone(), tools })
}

/// Run one tool. A connection that died (the program ended, the session expired) is opened again once.
pub fn call(server: &ExtServer, tool: &str, args: Value, cancel: &CancelToken) -> Result<CallResult, McpError> {
    let stop = || cancel.is_cancelled();
    let c = client(server, &stop)?;
    match c.call_tool(tool, args.clone(), &stop) {
        Err(e) if e.kind == ErrorKind::Transport => {
            crate::diag::info("mcp: external connection was broken, opening another and retrying the call", &[("server", crate::diag::text(&server.id)), ("tool", crate::diag::text(tool)), ("message", crate::diag::text(&e.message))]);
            forget(&server.id);
            client(server, &stop)?.call_tool(tool, args, &stop)
        }
        r => r,
    }
}

/// A message for the user from a client error (never secrets: `McpError` messages carry none).
pub fn error_text(e: &McpError) -> String {
    match e.kind {
        ErrorKind::Auth => tr!("quillset-ext-auth-check", message = e.message.as_str()),
        _ => e.message.clone(),
    }
}

// ------------------------------------------------------------------ the browser sign-in

/// Prepare the browser sign-in of a remote server (blocking): its page, and the wait for it.
pub fn sign_in_begin(server: &ExtServer) -> Result<oauth::Pending, McpError> {
    let Transport::Remote { url, auth: RemoteAuth::OAuth { client_id } } = &server.transport else {
        return Err(McpError::new(ErrorKind::Auth, tr!("quillset-ext-no-sign-in")));
    };
    let preset = (!client_id.trim().is_empty()).then(|| oauth::ClientReg::public(client_id));
    oauth::begin(url.trim(), None, "Folio", preset)
}

/// Keep a finished sign-in in the keyring and drop the old connection.
pub fn sign_in_keep(id: &str, s: StoredAuth) -> Result<Option<KeyPlace>, String> {
    let (mut sec, _) = load_secrets(id);
    sec.oauth = Some(s);
    let r = save_secrets(id, &sec);
    forget(id);
    r
}

// ------------------------------------------------------------------ per question

/// One external tool offered in a question.
#[derive(Clone, Debug)]
pub struct Target {
    pub server: ExtServer,
    pub tool: ExtTool,
}

/// The external tools of a question.
#[derive(Clone, Debug, Default)]
pub struct TurnTools {
    pub specs: Vec<ToolSpec>,
    pub targets: HashMap<String, Target>,
    /// Tools that were not offered because of the limit.
    pub left_out: usize,
}


/// The tools offered to the model this question: enabled servers' enabled tools not in «Nunca», a few of each server
/// in turn (so one server with many tools does not take every place), up to the limit.
pub fn turn_tools(prefs: &ExtPrefs) -> TurnTools {
    let servers: Vec<&ExtServer> = prefs.servers.iter().filter(|s| s.enabled).collect();
    let lists: Vec<Vec<&ExtTool>> = servers.iter().map(|s| s.tools.iter().filter(|t| t.enabled && t.rule != Rule::Never).collect()).collect();
    let total: usize = lists.iter().map(Vec::len).sum();
    let mut picked: Vec<(usize, &ExtTool)> = Vec::new();
    let mut round = 0;
    while picked.len() < external::MAX_TOOLS && picked.len() < total {
        for (i, l) in lists.iter().enumerate() {
            if let Some(t) = l.get(round)
                && picked.len() < external::MAX_TOOLS
            {
                picked.push((i, t));
            }
        }
        round += 1;
    }
    // keep each server's tools together in the list the model sees
    picked.sort_by_key(|(i, _)| *i);
    let pairs: Vec<(String, String)> = picked.iter().map(|(i, t)| (external::server_slug(&servers[*i].name), t.name.clone())).collect();
    let names = external::names(&pairs);
    let mut out = TurnTools { left_out: total - picked.len(), ..Default::default() };
    for ((i, t), name) in picked.into_iter().zip(names) {
        let s = servers[i];
        out.specs.push(external::spec(&name, &s.label(), t.title.as_deref(), &t.description, &t.schema));
        out.targets.insert(name, Target { server: s.clone(), tool: t.clone() });
    }
    out
}

/// The arguments a card shows: `clave: valor` lines (values cut), at most `max`.
pub fn args_lines(args: &Value, max: usize) -> Vec<(String, String)> {
    let cut = |s: String| if s.chars().count() > 160 { format!("{}…", s.chars().take(160).collect::<String>()) } else { s };
    match args.as_object() {
        Some(o) if !o.is_empty() => o
            .iter()
            .take(max)
            .map(|(k, v)| (k.clone(), cut(match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            })))
            .collect(),
        _ => Vec::new(),
    }
}

// ------------------------------------------------------------------ status of the settings page

/// What the page shows of a server (in memory, this session).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Unknown,
    Working(String),
    /// `about`: the server's own name and the protocol version it speaks.
    Connected { tools: usize, about: String },
    Error(String),
    /// OAuth without a session (or it ended).
    NeedsSignIn,
}

fn statuses() -> &'static Mutex<HashMap<String, Status>> {
    static S: OnceLock<Mutex<HashMap<String, Status>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn status(id: &str) -> Status {
    lock(statuses()).get(id).cloned().unwrap_or(Status::Unknown)
}

pub fn set_status(id: &str, s: Status) {
    lock(statuses()).insert(id.to_string(), s);
}

// ------------------------------------------------------------------ import (Claude Desktop, VS Code, Cursor…)

/// A server found in a pasted configuration.
#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    pub server: ExtServer,
    /// Secrets to save with it (env values, header value).
    pub env: Vec<(String, String)>,
    pub header: Option<String>,
    /// What could not be taken (said under its row).
    pub note: Option<String>,
}

/// Read a configuration as Claude Desktop (`mcpServers`), Cursor (`mcpServers` with `url`) or VS Code (`servers`,
/// or `mcp.servers` in settings.json) write it. Placeholders like `${input:…}` are kept as written.
pub fn parse_import(text: &str) -> Result<Vec<Imported>, String> {
    let v: Value = serde_json::from_str(text.trim()).map_err(|_| tr!("quillset-ext-bad-json"))?;
    let map = v
        .get("mcpServers")
        .or_else(|| v.get("servers"))
        .or_else(|| v.pointer("/mcp/servers"))
        .and_then(Value::as_object)
        .ok_or_else(|| tr!("quillset-ext-no-servers-key"))?;
    let mut out = Vec::new();
    for (name, s) in map {
        let str_of = |k: &str| s.get(k).and_then(Value::as_str).map(str::to_string);
        let kind = str_of("type").unwrap_or_default().to_lowercase();
        let env: Vec<(String, String)> = s.get("env").and_then(Value::as_object).map(|m| m.iter().map(|(k, x)| (k.clone(), x.as_str().map(str::to_string).unwrap_or_else(|| x.to_string()))).collect()).unwrap_or_default();
        if let Some(command) = str_of("command") {
            let transport = Transport::Local { command, args: strs(s.get("args")), env: env.iter().map(|e| e.0.clone()).collect(), cwd: str_of("cwd").unwrap_or_default() };
            out.push(Imported { server: ExtServer::new(name, transport), env, header: None, note: None });
            continue;
        }
        if let Some(url) = str_of("url").or_else(|| str_of("serverUrl")) {
            if kind == "sse" {
                out.push(Imported {
                    server: ExtServer { enabled: false, ..ExtServer::new(name, Transport::Remote { url, auth: RemoteAuth::None }) },
                    env: Vec::new(),
                    header: None,
                    note: Some(tr!("quillset-ext-note-sse")),
                });
                continue;
            }
            let headers: Vec<(String, String)> = s.get("headers").and_then(Value::as_object).map(|m| m.iter().filter_map(|(k, x)| Some((k.clone(), x.as_str()?.to_string()))).collect()).unwrap_or_default();
            let pick = headers.iter().find(|h| h.0.eq_ignore_ascii_case("authorization")).or_else(|| headers.first()).cloned();
            let note = (headers.len() > 1).then(|| tr!("quillset-ext-note-headers"));
            let auth = match &pick {
                Some((n, _)) => RemoteAuth::Header { name: n.clone() },
                None => RemoteAuth::None,
            };
            out.push(Imported { server: ExtServer::new(name, Transport::Remote { url, auth }), env: Vec::new(), header: pick.map(|p| p.1), note });
            continue;
        }
        out.push(Imported {
            server: ExtServer { enabled: false, ..ExtServer::new(name, Transport::Local { command: String::new(), args: Vec::new(), env: Vec::new(), cwd: String::new() }) },
            env: Vec::new(),
            header: None,
            note: Some(tr!("quillset-ext-note-incomplete")),
        });
    }
    if out.is_empty() {
        return Err(tr!("quillset-ext-no-server"));
    }
    Ok(out)
}

// ------------------------------------------------------------------ GitHub Copilot

/// One server as Copilot gets it (ACP `McpServer`), with its name for Copilot (no `-`: Copilot joins `<server>-<tool>`)
/// and the server it is.
pub struct CopilotServer {
    pub acp_name: String,
    pub server_id: String,
    pub value: Value,
    /// `<acp_name>-<tool>` for each enabled tool not in «Nunca» (empty when the tools were never listed: the whole
    /// server).
    pub available: Vec<String>,
}

/// The external servers for Copilot (blocking: reads the keyring and may refresh a sign-in).
pub fn copilot_servers(prefs: &ExtPrefs) -> Vec<CopilotServer> {
    // (`folio`: the name Ajustes suggests for Folio's external server in the user's own Copilot set-up; the other, Quill's own tools)
    let mut used: Vec<String> = vec!["folio".into(), folio_quill::prompt::AGENT_SERVER.into()];
    let mut out = Vec::new();
    for s in prefs.servers.iter().filter(|s| s.enabled) {
        let base = external::server_slug(&s.name).replace('-', "_").to_lowercase();
        let mut name = base.clone();
        let mut k = 2;
        while used.contains(&name) {
            name = format!("{base}_{k}");
            k += 1;
        }
        used.push(name.clone());
        let value = match spec_of(s) {
            ServerSpec::Stdio { command, args, env, cwd } => {
                let mut v = json!({ "name": name, "command": command, "args": args, "env": env.iter().map(|(k, v)| json!({ "name": k, "value": v.as_str() })).collect::<Vec<_>>() });
                if let Some(c) = cwd {
                    v["cwd"] = json!(c.to_string_lossy());
                }
                v
            }
            ServerSpec::Http { url, auth } => {
                let headers: Vec<Value> = match auth {
                    HttpAuth::None => Vec::new(),
                    HttpAuth::Header { name, value } => vec![json!({ "name": name, "value": value.as_str() })],
                    HttpAuth::Bearer(src) => match src.token(false) {
                        Ok(Some(t)) => vec![json!({ "name": "Authorization", "value": format!("Bearer {}", t.as_str()) })],
                        _ => Vec::new(),
                    },
                };
                json!({ "type": "http", "name": name, "url": url, "headers": headers })
            }
        };
        let available: Vec<String> = s.tools.iter().filter(|t| t.enabled && t.rule != Rule::Never).map(|t| format!("{name}-{}", t.name)).collect();
        if !s.tools.is_empty() && available.is_empty() {
            continue; // every tool off: not offered at all
        }
        out.push(CopilotServer { acp_name: name, server_id: s.id.clone(), value, available });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(name: &str, tools: &[(&str, bool, Rule)]) -> ExtServer {
        let mut s = ExtServer::new(name, Transport::Local { command: "/usr/bin/jira-mcp".into(), args: vec!["--x".into()], env: vec!["TOKEN".into()], cwd: String::new() });
        s.tools = tools
            .iter()
            .map(|(n, on, r)| ExtTool { name: n.to_string(), title: None, description: format!("Tool {n}"), schema: json!({"type": "object"}), read_only: false, destructive: false, enabled: *on, rule: *r })
            .collect();
        s
    }

    #[test]
    fn ext_mcp_prefs_round_trip_without_secrets() {
        let mut p = ExtPrefs::default();
        p.servers.push(local("Jira", &[("search", true, Rule::Always), ("delete", false, Rule::Never)]));
        p.servers.push(ExtServer::new("Empresa", Transport::Remote { url: "https://mcp.empresa.example/mcp".into(), auth: RemoteAuth::OAuth { client_id: String::new() } }));
        p.servers.push(ExtServer::new("Con cabecera", Transport::Remote { url: "https://x.example/mcp".into(), auth: RemoteAuth::Header { name: "X-Api-Key".into() } }));
        let j = p.to_json();
        assert_eq!(ExtPrefs::from_json(Some(&j)), p);
        // only names of variables and headers, never values
        let text = j.to_string();
        assert!(text.contains("TOKEN") && text.contains("X-Api-Key"));
        assert_eq!(p.servers[0].place(), "Programa de este equipo · jira-mcp");
        assert_eq!(p.servers[1].place(), "Remoto · mcp.empresa.example");
    }

    #[test]
    fn ext_mcp_turn_tools_skip_off_and_never_and_share_the_limit() {
        let mut p = ExtPrefs::default();
        p.servers.push(local("Jira", &[("search", true, Rule::Ask), ("delete", true, Rule::Never), ("off", false, Rule::Ask)]));
        let mut big = local("Big", &[]);
        big.tools = (0..60).map(|i| ExtTool { name: format!("t{i}"), title: None, description: String::new(), schema: json!({}), read_only: false, destructive: false, enabled: true, rule: Rule::Ask }).collect();
        p.servers.push(big);
        let mut off = local("Apagado", &[("x", true, Rule::Ask)]);
        off.enabled = false;
        p.servers.push(off);
        let t = turn_tools(&p);
        assert_eq!(t.specs.len(), external::MAX_TOOLS);
        assert_eq!(t.left_out, 61 - external::MAX_TOOLS);
        assert_eq!(t.specs[0].name, "Jira__search");
        assert!(t.targets.contains_key("Jira__search") && !t.targets.contains_key("Jira__delete") && !t.targets.contains_key("Jira__off"));
        assert!(t.specs.iter().all(|s| !s.name.starts_with("Apagado")));
        assert_eq!(t.targets["Big__t0"].tool.name, "t0");
        assert!(t.specs[1].description.starts_with("[Big]"));
    }

    #[test]
    fn ext_mcp_merge_keeps_choices() {
        let old = local("J", &[("a", false, Rule::Always)]).tools;
        let new = vec![
            RemoteTool { name: "a".into(), title: None, description: "A".into(), input_schema: json!({}), annotations: Some(json!({"readOnlyHint": true})) },
            RemoteTool { name: "b".into(), title: Some("B".into()), description: String::new(), input_schema: json!({}), annotations: None },
        ];
        let m = merge_tools(&old, &new);
        assert_eq!((m[0].enabled, m[0].rule, m[0].read_only), (false, Rule::Always, true));
        assert_eq!((m[1].enabled, m[1].rule), (true, Rule::Ask));
        assert_eq!(m[1].label(), "B");
    }

    #[test]
    fn ext_mcp_import_claude_desktop_vscode_and_cursor() {
        let claude = r#"{"mcpServers":{"jira":{"command":"npx","args":["-y","mcp-jira"],"env":{"JIRA_TOKEN":"abc"}},"web":{"url":"https://mcp.example.com/mcp","headers":{"Authorization":"Bearer zzz","X-Other":"1"}}}}"#;
        let r = parse_import(claude).unwrap();
        assert_eq!(r.len(), 2);
        let jira = r.iter().find(|i| i.server.name == "jira").unwrap();
        assert_eq!(jira.server.transport, Transport::Local { command: "npx".into(), args: vec!["-y".into(), "mcp-jira".into()], env: vec!["JIRA_TOKEN".into()], cwd: String::new() });
        assert_eq!(jira.env, vec![("JIRA_TOKEN".to_string(), "abc".to_string())]);
        let web = r.iter().find(|i| i.server.name == "web").unwrap();
        assert_eq!(web.server.transport, Transport::Remote { url: "https://mcp.example.com/mcp".into(), auth: RemoteAuth::Header { name: "Authorization".into() } });
        assert_eq!(web.header.as_deref(), Some("Bearer zzz"));
        assert!(web.note.is_some());
        let vscode = r#"{"servers":{"gh":{"type":"http","url":"https://api.example.com/mcp"},"old":{"type":"sse","url":"https://old.example.com/sse"}}}"#;
        let r = parse_import(vscode).unwrap();
        assert!(r.iter().any(|i| i.server.name == "gh" && i.server.enabled));
        assert!(r.iter().any(|i| i.server.name == "old" && !i.server.enabled && i.note.is_some()));
        assert!(parse_import(r#"{"mcp":{"servers":{"a":{"command":"a"}}}}"#).is_ok());
        assert!(parse_import("no es json").is_err());
        assert!(parse_import("{}").is_err());
    }

    #[test]
    fn ext_mcp_args_for_the_card() {
        let l = args_lines(&json!({"q": "abiertas", "n": 5, "long": "x".repeat(400)}), 2);
        assert_eq!(l.len(), 2);
        assert!(l.iter().any(|(k, v)| k == "n" && v == "5"));
        assert!(args_lines(&json!({}), 5).is_empty());
    }

    #[test]
    fn ext_mcp_secrets_json_round_trip() {
        let mut s = Secrets { header: Some(Zeroizing::new("Bearer x".into())), ..Default::default() };
        s.env.insert("A".into(), Zeroizing::new("b".into()));
        let back = Secrets::from_json(&s.to_json());
        assert_eq!(back.header.as_deref().map(|s| s.as_str()), Some("Bearer x"));
        assert_eq!(back.env["A"].as_str(), "b");
        assert!(!format!("{back:?}").contains("Bearer x"));
    }
}
