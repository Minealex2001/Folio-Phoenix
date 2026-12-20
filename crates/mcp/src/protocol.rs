//! JSON-RPC 2.0 over MCP, both eras (see the crate docs for versions and spec links).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use base64::Engine;
use serde_json::{Map, Value, json};

use crate::http::Head;
use crate::server::Shared;
use crate::{ClientInfo, ERR_CLIENT_DENIED, LEGACY_VERSIONS, MODERN_VERSIONS, ToolDescriptor, supported_versions};

// JSON-RPC 2.0 codes (https://www.jsonrpc.org/specification#error_object).
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
// MCP 2026-07-28 codes (https://modelcontextprotocol.io/specification/2026-07-28/basic/index#error-codes).
const HEADER_MISMATCH: i64 = -32020;
const UNSUPPORTED_VERSION: i64 = -32022;

const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CLIENT_INFO: &str = "io.modelcontextprotocol/clientInfo";
const META_CLIENT_CAPS: &str = "io.modelcontextprotocol/clientCapabilities";
const META_SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";

/// The only legacy version that allowed JSON-RPC batches (removed in 2025-06-18).
const BATCH_VERSION: &str = "2025-03-26";
/// Legacy sessions kept at most; the least recently used goes first.
const MAX_SESSIONS: usize = 64;

pub(crate) struct Outcome {
    pub status: u16,
    pub body: Option<Value>,
    pub session_id: Option<String>,
    pub method: String,
    pub tool: Option<String>,
}

impl Outcome {
    fn new(status: u16, body: Option<Value>, method: &str) -> Self {
        Outcome { status, body, session_id: None, method: method.to_string(), tool: None }
    }
}

// ---------------------------------------------------------------------------------------------------
// Legacy sessions (2025-03-26 … 2025-11-25): created by `initialize`, named by `Mcp-Session-Id`.

#[derive(Clone)]
struct Session {
    client: ClientInfo,
    /// False only for a transport probe opened without asking (see [`PROBE_CLIENT`]): its first
    /// `tools/list` / `tools/call` asks then.
    approved: bool,
    last_used: Instant,
}

#[derive(Default)]
pub(crate) struct Sessions {
    map: Mutex<HashMap<String, Session>>,
}

impl Sessions {
    fn create(&self, client: ClientInfo, approved: bool) -> String {
        let id = crate::random_hex(16);
        let mut map = self.map.lock().unwrap();
        while map.len() >= MAX_SESSIONS {
            let Some(oldest) = map.iter().min_by_key(|(_, s)| s.last_used).map(|(k, _)| k.clone()) else { break };
            map.remove(&oldest);
        }
        map.insert(id.clone(), Session { client, approved, last_used: Instant::now() });
        id
    }

    fn get(&self, id: &str) -> Option<(ClientInfo, bool)> {
        let mut map = self.map.lock().unwrap();
        let s = map.get_mut(id)?;
        s.last_used = Instant::now();
        Some((s.client.clone(), s.approved))
    }

    fn set_approved(&self, id: &str) {
        if let Some(s) = self.map.lock().unwrap().get_mut(id) {
            s.approved = true;
        }
    }

    pub fn remove(&self, id: &str) -> bool {
        self.map.lock().unwrap().remove(id).is_some()
    }

    pub fn remove_client(&self, name: &str) {
        self.map.lock().unwrap().retain(|_, s| s.client.name != name);
    }

    pub fn clear(&self) {
        self.map.lock().unwrap().clear();
    }
}

// ---------------------------------------------------------------------------------------------------

fn error(id: Option<&Value>, code: i64, message: impl Into<String>, data: Option<Value>) -> Value {
    let mut err = json!({ "code": code, "message": message.into() });
    if let Some(d) = data {
        err["data"] = d;
    }
    let mut v = json!({ "jsonrpc": "2.0", "error": err });
    if let Some(id) = id {
        v["id"] = id.clone();
    }
    v
}

fn success(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// A parsed JSON-RPC message from the client.
struct Msg<'a> {
    obj: &'a Map<String, Value>,
    method: Option<&'a str>,
    /// `Some` for a request (string or integer id; MCP forbids null).
    id: Option<&'a Value>,
}

impl<'a> Msg<'a> {
    fn parse(v: &'a Value) -> Result<Msg<'a>, Value> {
        let Some(obj) = v.as_object() else {
            return Err(error(None, INVALID_REQUEST, "Invalid Request: not a JSON-RPC object", None));
        };
        let id = obj.get("id");
        let id_ok = id.map(|i| i.is_string() || i.is_i64() || i.is_u64());
        if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") || id_ok == Some(false) {
            let id = id.filter(|i| i.is_string() || i.is_number());
            return Err(error(id, INVALID_REQUEST, "Invalid Request", None));
        }
        let method = match obj.get("method") {
            None => None,
            Some(Value::String(m)) => Some(m.as_str()),
            Some(_) => return Err(error(id, INVALID_REQUEST, "Invalid Request: method must be a string", None)),
        };
        if let Some(p) = obj.get("params")
            && !p.is_object()
            && !p.is_array()
        {
            return Err(error(id, INVALID_REQUEST, "Invalid Request: params must be structured", None));
        }
        Ok(Msg { obj, method, id })
    }

    fn params(&self) -> Option<&'a Map<String, Value>> {
        self.obj.get("params").and_then(Value::as_object)
    }

    fn meta(&self) -> Option<&'a Map<String, Value>> {
        self.params()?.get("_meta")?.as_object()
    }

    fn is_response(&self) -> bool {
        self.method.is_none() && (self.obj.contains_key("result") || self.obj.contains_key("error"))
    }
}

/// Handles one POST and logs what a person reading the log needs: JSON-RPC errors with their code, the era, and
/// (in `call_tool`, `initialize`, `approve`) the client and the tool. Never a request body or a result.
pub(crate) fn handle_post(shared: &Shared, head: &Head, body: &[u8]) -> Outcome {
    let out = handle_post_inner(shared, head, body);
    let errors: Vec<(i64, String)> = match &out.body {
        Some(Value::Array(items)) => items.iter().filter_map(rpc_error_of).collect(),
        Some(v) => rpc_error_of(v).into_iter().collect(),
        None => Vec::new(),
    };
    for (code, message) in errors {
        // Our own messages (Parse error, Unknown tool: x, Header mismatch…): technical, never the user's text.
        folio_log::warn(
            "mcp: JSON-RPC error returned to client",
            &[
                ("method", folio_log::text(&out.method)),
                ("rpc_code", code.into()),
                ("message", folio_log::text(&message)),
                ("status", out.status.into()),
                ("client_protocol_version", head.header("mcp-protocol-version").map(folio_log::text).into()),
                ("body_bytes", body.len().into()),
            ],
        );
    }
    out
}

fn rpc_error_of(v: &Value) -> Option<(i64, String)> {
    let e = v.get("error")?;
    Some((e.get("code").and_then(Value::as_i64).unwrap_or(0), e.get("message").and_then(Value::as_str).unwrap_or("").to_string()))
}

fn handle_post_inner(shared: &Shared, head: &Head, body: &[u8]) -> Outcome {
    let value: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(_) => return Outcome::new(400, Some(error(None, PARSE_ERROR, "Parse error", None)), "-"),
    };
    if let Value::Array(items) = &value {
        return handle_batch(shared, head, items);
    }
    let msg = match Msg::parse(&value) {
        Ok(m) => m,
        Err(e) => return Outcome::new(400, Some(e), "-"),
    };
    let method = msg.method.unwrap_or("-");
    if msg.is_response() {
        // We never send requests, so there is nothing to match it with; legacy clients may still send
        // responses (accepted, 202), modern ones must not.
        if msg.meta().is_none() && head.header("mcp-session-id").is_some() {
            return Outcome::new(202, None, "response");
        }
        return Outcome::new(400, Some(error(None, INVALID_REQUEST, "Clients must not send responses", None)), "response");
    }
    if msg.method.is_none() {
        return Outcome::new(400, Some(error(msg.id, INVALID_REQUEST, "Invalid Request: missing method", None)), "-");
    }
    if is_modern(head, &msg) { modern(shared, head, &msg) } else { legacy(shared, head, &msg, method) }
}

/// Which era a single message belongs to (the "dual-era server" rules of 2026-07-28 versioning).
fn is_modern(head: &Head, msg: &Msg) -> bool {
    if msg.meta().is_some_and(|m| m.contains_key(META_VERSION)) {
        return true;
    }
    match msg.method {
        Some("initialize") => return false,
        Some("server/discover") => return true,
        _ => {}
    }
    if head.header("mcp-session-id").is_some() {
        return false;
    }
    match head.header("mcp-protocol-version") {
        Some(v) => !LEGACY_VERSIONS.contains(&v),
        None => false,
    }
}

fn server_info(shared: &Shared) -> Value {
    let c = &shared.config;
    json!({ "name": c.server_name, "title": c.server_title, "version": c.server_version })
}

/// `clientInfo.name` of the throwaway `initialize` that `mcp-remote` (the bridge Claude Desktop uses)
/// sends to test the transport before the real one (seen with mcp-remote 0.18.3). It gets a session
/// without asking the user; tools still need approval.
const PROBE_CLIENT: &str = "mcp-remote-fallback-test";

fn client_from(info: Option<&Value>, protocol_version: &str) -> ClientInfo {
    let s = |k: &str| info.and_then(|i| i.get(k)).and_then(Value::as_str).map(str::to_string);
    let (name, via) = split_via(&s("name").unwrap_or_default());
    ClientInfo { name, via, title: s("title"), version: s("version"), protocol_version: protocol_version.to_string() }
}

/// `"claude-ai (via mcp-remote 0.18.3)"` → (`"claude-ai"`, `Some("mcp-remote 0.18.3")`): mcp-remote appends
/// itself to the real client's name; approving per bare name avoids asking again on every bridge update.
fn split_via(raw: &str) -> (String, Option<String>) {
    if let Some(open) = raw.rfind(" (via ")
        && raw.ends_with(')')
    {
        let name = raw[..open].trim();
        let via = raw[open + 6..raw.len() - 1].trim();
        if !name.is_empty() && !via.is_empty() {
            return (name.to_string(), Some(via.to_string()));
        }
    }
    (raw.to_string(), None)
}

/// Asks the host, one question at a time per client name.
fn approve(shared: &Shared, client: &ClientInfo) -> bool {
    let gate = {
        let mut gates = shared.approval_gates.lock().unwrap();
        gates.entry(client.name.clone()).or_insert_with(|| Arc::new(Mutex::new(()))).clone()
    };
    let _turn = gate.lock().unwrap_or_else(|p| p.into_inner());
    let t = Instant::now();
    let ok = shared.host.approve_client(client);
    // The wait can be the user answering a card, so the time says whether he was asked.
    let level = if ok { folio_log::Level::Debug } else { folio_log::Level::Info };
    folio_log::log(
        level,
        if ok { "mcp: client approved" } else { "mcp: client not approved" },
        &[("client", folio_log::text(&client.name)), ("client_version", client.version.as_deref().map(folio_log::text).into()), ("via", client.via.as_deref().map(folio_log::text).into()), ("protocol", folio_log::text(&client.protocol_version)), ("wait_ms", folio_log::since(t))],
    );
    ok
}

/// What the client (and its model) reads: in English, like every tool answer.
fn denied_message(client: &ClientInfo) -> String {
    let who = if client.name.is_empty() { "this app".to_string() } else { format!("\"{}\"", client.name) };
    format!("The Folio user has not allowed {who} to use this notebook. Approve it in Folio and try again.")
}

fn tool_json(t: &ToolDescriptor, with_title: bool) -> Value {
    let mut v = json!({ "name": t.name, "description": t.description, "inputSchema": t.input_schema });
    if with_title && let Some(title) = &t.title {
        v["title"] = json!(title);
    }
    if let Some(a) = &t.annotations {
        v["annotations"] = a.clone();
    }
    v
}

/// `tools/call` shared by both eras: `Err` is a protocol error (JSON-RPC), `Ok` the tool result object.
fn call_tool(shared: &Shared, client: &ClientInfo, msg: &Msg) -> Result<(Value, String), (i64, String)> {
    let params = msg.params().ok_or((INVALID_PARAMS, "Invalid params: missing params".to_string()))?;
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or((INVALID_PARAMS, "Invalid params: missing tool name".to_string()))?;
    let args = match params.get("arguments") {
        None | Some(Value::Null) => Value::Object(Map::new()),
        Some(v @ Value::Object(_)) => v.clone(),
        Some(_) => return Err((INVALID_PARAMS, "Invalid params: arguments must be an object".into())),
    };
    if !shared.host.list_tools(client).iter().any(|t| t.name == name) {
        return Err((INVALID_PARAMS, format!("Unknown tool: {name}")));
    }
    let args_bytes = args.to_string().len();
    let t = Instant::now();
    let r = shared.host.call_tool_with_meta(client, name, args, params.get("_meta"));
    // Arguments and result can hold notebook text: only their sizes.
    let fields = [
        ("tool", folio_log::text(name)),
        ("client", folio_log::text(&client.name)),
        ("client_version", client.version.as_deref().map(folio_log::text).into()),
        ("ok", (!r.is_error).into()),
        ("args_bytes", args_bytes.into()),
        ("resultado_chars", r.text.chars().count().into()),
        ("ms", folio_log::since(t)),
    ];
    if r.is_error {
        folio_log::info("mcp: Folio tool finished with error", &fields);
    } else {
        folio_log::info("mcp: Folio tool called", &fields);
    }
    Ok((json!({ "content": [{ "type": "text", "text": r.text }], "isError": r.is_error }), name.to_string()))
}

// ---------------------------------------------------------------------------------------------------
// Modern era: 2026-07-28, stateless.

fn modern(shared: &Shared, head: &Head, msg: &Msg) -> Outcome {
    let method = msg.method.unwrap_or("-");
    let id = msg.id;
    let bad = |code: i64, text: String, data: Option<Value>| Outcome::new(400, Some(error(id, code, text, data)), method);
    let meta = msg.meta();
    let meta_version = meta.and_then(|m| m.get(META_VERSION)).and_then(Value::as_str);
    let header_version = head.header("mcp-protocol-version");
    let requested = meta_version.or(header_version);
    if let Some(v) = requested
        && !MODERN_VERSIONS.contains(&v)
    {
        if LEGACY_VERSIONS.contains(&v) && meta_version.is_none() {
            return bad(INVALID_REQUEST, "Missing Mcp-Session-Id: send initialize first".into(), None);
        }
        let data = json!({ "supported": supported_versions(), "requested": v });
        return bad(UNSUPPORTED_VERSION, "Unsupported protocol version".into(), Some(data));
    }
    let Some(version) = meta_version else {
        return bad(INVALID_PARAMS, format!("Invalid params: missing _meta \"{META_VERSION}\""), None);
    };
    // Notifications: none are defined client-to-server on Streamable HTTP in this revision; accept and ignore.
    if id.is_none() {
        return Outcome::new(202, None, method);
    }
    if header_version != Some(version) {
        return bad(HEADER_MISMATCH, "Header mismatch: MCP-Protocol-Version must match the request _meta".into(), None);
    }
    if !meta.and_then(|m| m.get(META_CLIENT_CAPS)).is_some_and(Value::is_object) {
        return bad(INVALID_PARAMS, format!("Invalid params: missing _meta \"{META_CLIENT_CAPS}\""), None);
    }
    if head.header("mcp-method") != Some(method) {
        return bad(HEADER_MISMATCH, "Header mismatch: Mcp-Method must match the request method".into(), None);
    }
    let id = id.unwrap();
    let client = client_from(meta.and_then(|m| m.get(META_CLIENT_INFO)), version);
    let complete = |mut result: Value| {
        result["resultType"] = json!("complete");
        result["_meta"] = json!({ META_SERVER_INFO: server_info(shared) });
        result
    };
    match method {
        "server/discover" => {
            let mut r = json!({
                "supportedVersions": supported_versions(),
                "capabilities": { "tools": {} },
                "ttlMs": 3_600_000,
                "cacheScope": "private",
            });
            if let Some(i) = &shared.config.instructions {
                r["instructions"] = json!(i);
            }
            Outcome::new(200, Some(success(id, complete(r))), method)
        }
        "tools/list" | "tools/call" => {
            if method == "tools/call" {
                let body_name = msg.params().and_then(|p| p.get("name")).and_then(Value::as_str);
                let header_name = head.header("mcp-name").map(decode_header_value);
                if body_name.is_some() && header_name.as_ref().and_then(|h| h.as_deref()) != body_name {
                    return bad(HEADER_MISMATCH, "Header mismatch: Mcp-Name must match params.name".into(), None);
                }
            }
            if !approve(shared, &client) {
                let e = error(Some(id), ERR_CLIENT_DENIED, denied_message(&client), None);
                return Outcome::new(403, Some(e), method);
            }
            if method == "tools/list" {
                let tools: Vec<Value> = shared.host.list_tools(&client).iter().map(|t| tool_json(t, true)).collect();
                let r = json!({ "tools": tools, "ttlMs": 30_000, "cacheScope": "private" });
                return Outcome::new(200, Some(success(id, complete(r))), method);
            }
            match call_tool(shared, &client, msg) {
                Ok((r, name)) => {
                    let mut o = Outcome::new(200, Some(success(id, complete(r))), method);
                    o.tool = Some(name);
                    o
                }
                Err((code, text)) => Outcome::new(200, Some(error(Some(id), code, text, None)), method),
            }
        }
        // `ping` was removed in 2026-07-28; unknown methods are 404 + -32601 on this transport.
        _ => Outcome::new(404, Some(error(Some(id), METHOD_NOT_FOUND, format!("Method not found: {method}"), None)), method),
    }
}

/// `Mcp-Name` may be `=?base64?…?=` (2026-07-28 "Value Encoding"). `None` if the encoding is broken.
fn decode_header_value(v: &str) -> Option<String> {
    match v.strip_prefix("=?base64?").and_then(|r| r.strip_suffix("?=")) {
        Some(b64) => base64::engine::general_purpose::STANDARD.decode(b64).ok().and_then(|b| String::from_utf8(b).ok()),
        None => Some(v.to_string()),
    }
}

// ---------------------------------------------------------------------------------------------------
// Legacy era: 2025-03-26 … 2025-11-25, initialize handshake and session.

fn legacy(shared: &Shared, head: &Head, msg: &Msg, method: &str) -> Outcome {
    if method == "initialize" {
        return initialize(shared, msg);
    }
    let Some(sid) = head.header("mcp-session-id") else {
        let e = error(msg.id, INVALID_REQUEST, "Missing Mcp-Session-Id: send initialize first", None);
        return Outcome::new(400, Some(e), method);
    };
    let Some((client, approved)) = shared.sessions.get(sid) else {
        let e = error(msg.id, INVALID_REQUEST, "Unknown or expired session: send initialize again", None);
        return Outcome::new(404, Some(e), method);
    };
    if !approved && matches!(method, "tools/list" | "tools/call") {
        if !approve(shared, &client) {
            return Outcome::new(200, Some(error(msg.id, ERR_CLIENT_DENIED, denied_message(&client), None)), method);
        }
        shared.sessions.set_approved(sid);
    }
    if let Some(v) = head.header("mcp-protocol-version")
        && !LEGACY_VERSIONS.contains(&v)
    {
        let data = json!({ "supported": LEGACY_VERSIONS, "requested": v });
        let e = error(msg.id, INVALID_REQUEST, "Unsupported MCP-Protocol-Version", Some(data));
        return Outcome::new(400, Some(e), method);
    }
    let (body, tool) = legacy_in_session(shared, &client, msg);
    let mut o = match body {
        Some(b) => Outcome::new(200, Some(b), method),
        None => Outcome::new(202, None, method),
    };
    o.tool = tool;
    o
}

/// One message inside an existing session. `None` for notifications (202, no body).
fn legacy_in_session(shared: &Shared, client: &ClientInfo, msg: &Msg) -> (Option<Value>, Option<String>) {
    let method = msg.method.unwrap_or("-");
    let Some(id) = msg.id else {
        // notifications/initialized, notifications/cancelled, …: nothing to do.
        return (None, None);
    };
    match method {
        "ping" => (Some(success(id, json!({}))), None),
        "tools/list" => {
            let with_title = client.protocol_version != BATCH_VERSION;
            let tools: Vec<Value> = shared.host.list_tools(client).iter().map(|t| tool_json(t, with_title)).collect();
            (Some(success(id, json!({ "tools": tools }))), None)
        }
        "tools/call" => match call_tool(shared, client, msg) {
            Ok((r, name)) => (Some(success(id, r)), Some(name)),
            Err((code, text)) => (Some(error(Some(id), code, text, None)), None),
        },
        "initialize" => (Some(error(Some(id), INVALID_REQUEST, "Session already initialized", None)), None),
        _ => (Some(error(Some(id), METHOD_NOT_FOUND, format!("Method not found: {method}"), None)), None),
    }
}

fn initialize(shared: &Shared, msg: &Msg) -> Outcome {
    let method = "initialize";
    let Some(id) = msg.id else {
        return Outcome::new(400, Some(error(None, INVALID_REQUEST, "initialize must be a request", None)), method);
    };
    let params = msg.params();
    let Some(requested) = params.and_then(|p| p.get("protocolVersion")).and_then(Value::as_str) else {
        let e = error(Some(id), INVALID_PARAMS, "Invalid params: missing protocolVersion", None);
        return Outcome::new(200, Some(e), method);
    };
    // Same version if we support it, otherwise our latest (2025-11-25 lifecycle, "Version Negotiation").
    let version = if LEGACY_VERSIONS.contains(&requested) { requested } else { LEGACY_VERSIONS[0] };
    let client = client_from(params.and_then(|p| p.get("clientInfo")), version);
    let probe = client.name == PROBE_CLIENT;
    if !probe && !approve(shared, &client) {
        let e = error(Some(id), ERR_CLIENT_DENIED, denied_message(&client), None);
        return Outcome::new(200, Some(e), method);
    }
    let mut info = server_info(shared);
    if version == BATCH_VERSION {
        info.as_object_mut().unwrap().remove("title");
    }
    let mut result = json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": info,
    });
    if let Some(i) = &shared.config.instructions {
        result["instructions"] = json!(i);
    }
    let mut o = Outcome::new(200, Some(success(id, result)), method);
    folio_log::info(
        "mcp: client connected",
        &[("client", folio_log::text(&client.name)), ("client_version", client.version.as_deref().map(folio_log::text).into()), ("via", client.via.as_deref().map(folio_log::text).into()), ("protocol_version", folio_log::text(version)), ("requested_version", folio_log::text(requested)), ("probe", probe.into())],
    );
    o.session_id = Some(shared.sessions.create(client, !probe));
    o
}

/// JSON-RPC batch: only in a session negotiated at 2025-03-26 (the one version that allowed it).
fn handle_batch(shared: &Shared, head: &Head, items: &[Value]) -> Outcome {
    let refuse = |text: &str| Outcome::new(400, Some(error(None, INVALID_REQUEST, text, None)), "batch");
    if items.is_empty() {
        return refuse("Invalid Request: empty batch");
    }
    let client = head.header("mcp-session-id").and_then(|sid| shared.sessions.get(sid));
    let Some((client, _)) = client.filter(|(c, approved)| *approved && c.protocol_version == BATCH_VERSION) else {
        return refuse("JSON-RPC batches are only supported in a 2025-03-26 session");
    };
    let mut out = Vec::new();
    for item in items {
        match Msg::parse(item) {
            Err(e) => out.push(e),
            Ok(m) if m.is_response() => {}
            Ok(m) if m.method.is_none() => out.push(error(m.id, INVALID_REQUEST, "Invalid Request: missing method", None)),
            Ok(m) if m.method == Some("initialize") => {
                if let Some(id) = m.id {
                    out.push(error(Some(id), INVALID_REQUEST, "initialize must not be part of a batch", None));
                }
            }
            Ok(m) => {
                if let (Some(v), _) = legacy_in_session(shared, &client, &m) {
                    out.push(v);
                }
            }
        }
    }
    if out.is_empty() { Outcome::new(202, None, "batch") } else { Outcome::new(200, Some(Value::Array(out)), "batch") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_header_values() {
        assert_eq!(decode_header_value("buscar").as_deref(), Some("buscar"));
        assert_eq!(decode_header_value("=?base64?SGVsbG8sIOS4lueVjA==?=").as_deref(), Some("Hello, 世界"));
        assert_eq!(decode_header_value("=?base64?***?="), None);
    }

    #[test]
    fn mcp_remote_suffix_is_split() {
        assert_eq!(split_via("claude-ai (via mcp-remote 0.18.3)"), ("claude-ai".into(), Some("mcp-remote 0.18.3".into())));
        assert_eq!(split_via("cursor-vscode"), ("cursor-vscode".into(), None));
        assert_eq!(split_via(" (via x)"), (" (via x)".into(), None));
    }
}
