//! Quill's own tools for GitHub Copilot inside Quill (docs/QUILL_ARQUITECTURA.md, «GitHub Copilot como proveedor»,
//! «Dejar que GitHub Copilot use herramientas»).
//!
//! Copilot inside Quill *is* Quill's model, so it gets Quill's tools with Quill's chat behaviour, not the rules of an
//! outside MCP client: for each question a private [`McpServer`] listens on 127.0.0.1 (a free port, a random token
//! that only this question's Copilot gets) and every `tools/call` runs on the question's [`ChatHost`], exactly as in
//! Quill's own loop: reads answer at once (no read list), changes go through the rule of their kind of action and
//! the permission card in the conversation, are recorded in `quill_changes` with the conversation, and the memory
//! tools keep their rules. What the turn read (a meeting, another app's data) is kept in [`TurnTaint`], shared with
//! the external servers' cards, so a change after it asks without «Siempre».
//!
//! The card goes to the tool row of the call: Copilot announces each call (ACP `tool_call`, with its id) before its
//! MCP request reaches this server, so `backend::copilot_with_tools` queues the ids per tool ([`PendingCalls`]) and
//! [`BridgeHost::call_tool`] gives the call the oldest one of its tool.
//!
//! The server is named [`folio_quill::prompt::AGENT_SERVER`] for Copilot (see `folio_llm::acp`'s module docs).

use folio_i18n::tr;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use web_time::Duration;

use folio_llm::{CancelToken, ToolCall};
use folio_mcp::{ClientInfo, McpConfig, McpHost, McpServer, RequestEvent, StartError, ToolDescriptor, ToolResult};
use folio_quill::agent::ToolHost;
use folio_quill::tools::{self, Action, Taint};
use folio_quill::{Source, SourceKind};
use serde_json::{Value, json};

use super::host::ChatHost;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where Copilot CLI puts its ACP tool call id in an MCP `tools/call` (`params._meta`).
pub const COPILOT_CALL_ID: &str = "com.github.copilot/toolCallId";

/// Copilot's ids of the calls to Folio's tools it announced and whose MCP request has not arrived yet, per tool, oldest
/// first.
#[derive(Default)]
pub struct PendingCalls(Mutex<HashMap<String, VecDeque<String>>>);

impl PendingCalls {
    /// Copilot announced a call of `tool` (its bare name, without the server).
    pub fn push(&self, tool: &str, id: String) {
        lock(&self.0).entry(tool.to_string()).or_default().push_back(id);
    }

    /// The id of the oldest announced call of `tool` (`None`: none announced).
    /// Copilot named the call itself (`_meta`): forget it in the queue, wherever it is.
    pub fn take(&self, tool: &str, id: &str) {
        let mut m = lock(&self.0);
        if let Some(q) = m.get_mut(tool) {
            q.retain(|x| x != id);
            if q.is_empty() {
                m.remove(tool);
            }
        }
    }

    pub fn pop(&self, tool: &str) -> Option<String> {
        let mut m = lock(&self.0);
        let q = m.get_mut(tool)?;
        let id = q.pop_front();
        if q.is_empty() {
            m.remove(tool);
        }
        id
    }
}

/// What the turn read so far, for the rules of what comes after it.
#[derive(Default)]
pub struct TurnTaint(Mutex<Taint>);

impl TurnTaint {
    pub fn get(&self) -> Taint {
        *lock(&self.0)
    }
    pub fn add(&self, t: Taint) {
        let mut g = lock(&self.0);
        *g = g.merge(t);
    }
}

/// What the bridge shares with Copilot's callbacks (`backend::copilot_with_tools`).
pub struct BridgeState {
    host: Mutex<Option<ChatHost>>,
    /// The question's stop, to free a call still waiting on a card when the answer has already ended.
    cancel: Mutex<Option<CancelToken>>,
    pub pending: PendingCalls,
    pub taint: Arc<TurnTaint>,
    /// Calls being served now (`folio_llm::acp::AcpTools::busy`).
    pub busy: Arc<AtomicUsize>,
    /// What Folio's reads found, numbered after the question's sources (for the answer's citations), and the next number.
    found: Mutex<(Vec<Source>, u32)>,
    fresh: AtomicU64,
}

impl BridgeState {
    fn new() -> Self {
        Self {
            host: Mutex::new(None),
            cancel: Mutex::new(None),
            pending: PendingCalls::default(),
            taint: Arc::default(),
            busy: Arc::default(),
            found: Mutex::new((Vec::new(), 1)),
            fresh: AtomicU64::new(1),
        }
    }
}

/// What `backend::copilot_with_tools` needs: where Copilot reaches the server, and the shared state.
#[derive(Clone)]
pub struct BridgeLink {
    pub url: String,
    pub token: String,
    pub state: Arc<BridgeState>,
}

/// The running bridge of one question. Dropping it stops the server.
pub struct CopilotBridge {
    state: Arc<BridgeState>,
    server: McpServer,
    token: String,
}

impl CopilotBridge {
    /// A server on a free port of 127.0.0.1. It answers every tool with an error until [`Self::serve`].
    pub fn start() -> Result<Self, StartError> {
        let token = folio_mcp::new_token();
        let mut cfg = McpConfig::new(token.clone());
        cfg.port = 0;
        cfg.server_title = "Folio (Quill)".into();
        let state = Arc::new(BridgeState::new());
        let server = McpServer::start(cfg, Arc::new(BridgeHost(state.clone())))?;
        crate::diag::info("quill: copilot bridge started", &[("address", crate::diag::text(server.local_addr().to_string()))]);
        Ok(Self { state, server, token })
    }

    pub fn link(&self) -> BridgeLink {
        BridgeLink { url: self.server.url(), token: self.token.clone(), state: self.state.clone() }
    }

    /// From now on the calls run on `host`. `sources`: what the question already gives the model (their numbers come
    /// first; a meeting among them taints the turn, as in Quill's own loop).
    pub fn serve(&self, host: ChatHost, sources: &[Source]) {
        self.state.taint.add(Taint { meeting_text: sources.iter().any(|s| s.kind == SourceKind::Meeting), ..Taint::NONE });
        lock(&self.state.found).1 = sources.iter().map(|s| s.n).max().unwrap_or(0) + 1;
        *lock(&self.state.cancel) = Some(host.cancel.clone());
        *lock(&self.state.host) = Some(host);
    }

    /// What Folio's reads found so far (numbered after the question's sources).
    pub fn found(&self) -> Vec<Source> {
        lock(&self.state.found).0.clone()
    }

    /// Stops the server and gives the host back (drop it so the question's channel can close). A call still waiting on
    /// a card (Copilot gave up on it) is refused through the question's stop.
    pub fn finish(mut self) -> Option<ChatHost> {
        self.server.stop();
        for _ in 0..20 {
            if let Ok(mut g) = self.state.host.try_lock() {
                return g.take();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        crate::diag::info("quill: copilot bridge: a call was still running when the answer ended", &[]);
        if let Some(c) = lock(&self.state.cancel).as_ref() {
            c.cancel();
        }
        lock(&self.state.host).take()
    }
}

/// The MCP side: Quill's registry and the question's host.
pub struct BridgeHost(pub Arc<BridgeState>);

/// Counts a call as served while it lives.
struct Busy(Arc<AtomicUsize>);
impl Drop for Busy {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The tools Copilot gets: all of Quill's (memory included), with MCP's hints.
pub fn descriptors() -> Vec<ToolDescriptor> {
    tools::all()
        .iter()
        .map(|t| {
            let annotations = match t.action {
                None if tools::is_memory_write(t.name) => json!({"readOnlyHint": false, "destructiveHint": false, "openWorldHint": false}),
                None => json!({"readOnlyHint": true, "openWorldHint": false}),
                Some(a) => json!({
                    "readOnlyHint": false,
                    "destructiveHint": matches!(a, Action::Trash | Action::DeleteForever | Action::EditPage),
                    "idempotentHint": false,
                    "openWorldHint": false,
                }),
            };
            ToolDescriptor { name: t.name.to_string(), title: None, description: t.description.to_string(), input_schema: t.parameters.clone(), annotations: Some(annotations) }
        })
        .collect()
}

impl McpHost for BridgeHost {
    /// The random token of this question is the check (and the server listens on 127.0.0.1 only).
    fn approve_client(&self, _client: &ClientInfo) -> bool {
        true
    }

    fn list_tools(&self, _client: &ClientInfo) -> Vec<ToolDescriptor> {
        descriptors()
    }

    fn call_tool(&self, client: &ClientInfo, name: &str, args: Value) -> ToolResult {
        self.call_tool_with_meta(client, name, args, None)
    }

    fn call_tool_with_meta(&self, _client: &ClientInfo, name: &str, args: Value, meta: Option<&Value>) -> ToolResult {
        let st = &self.0;
        st.busy.fetch_add(1, Ordering::SeqCst);
        let _busy = Busy(st.busy.clone());
        // Copilot CLI 1.0.127 says which ACP call this is in `_meta` (seen against the real CLI, 2026-12-16); older ones
        // do not, and then the queue of announced calls (tool_call comes before the MCP call) gives it.
        let named = meta.and_then(|m| m.get(COPILOT_CALL_ID)).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
        let announced = match named {
            Some(id) => {
                st.pending.take(name, &id);
                Some(id)
            }
            None => st.pending.pop(name),
        };
        let matched = announced.is_some();
        let id = announced.unwrap_or_else(|| format!("{}-{}", folio_quill::prompt::AGENT_SERVER, st.fresh.fetch_add(1, Ordering::Relaxed)));
        crate::diag::debug("quill: copilot bridge: tool call", &[("tool", crate::diag::text(name)), ("matched_announced_call", matched.into())]);
        let mut call = ToolCall { id, name: name.to_string(), raw: args.to_string(), valid_json: true, arguments: args };
        // Old (Spanish) tool and argument names are still understood.
        tools::normalize_call(&mut call);
        let mut g = lock(&st.host);
        let Some(host) = g.as_mut() else {
            return ToolResult::error(json!({"error": "Folio is not answering this question any more."}).to_string());
        };
        let mut out = host.call(&call, st.taint.get());
        drop(g);
        // what a read found, numbered after everything the turn already has (as Quill's own loop does)
        if !out.sources.is_empty() {
            let mut found = lock(&st.found);
            let offset = found.1 - 1;
            out.content = folio_quill::prompt::renumber_sources(&out.content, &|k| k + offset);
            for s in &mut out.sources {
                s.n += offset;
            }
            found.1 = out.sources.iter().map(|s| s.n).max().unwrap_or(offset) + 1;
            found.0.extend(out.sources.iter().cloned());
        }
        st.taint.add(out.taint.merge(Taint { meeting_text: out.sources.iter().any(|s| s.kind == SourceKind::Meeting), ..Taint::NONE }));
        ToolResult { text: out.content, is_error: !out.ok }
    }

    fn on_request(&self, e: &RequestEvent) {
        crate::diag::debug("quill: copilot bridge: request", &[("method", crate::diag::text(&e.method)), ("status", e.status.into()), ("ms", (e.elapsed.as_millis() as u64).into())]);
    }
}

/// The line under a tool row when Folio's tool failed: the model's error text (`{"error": …}`) or the text itself.
/// That text is written for the model (English), so it is shown only when the interface is English; otherwise a short
/// line in the interface language (the model explains the failure in its answer).
pub fn failure_line(text: &str) -> String {
    if folio_i18n::lang() != folio_i18n::Lang::En {
        return tr!("quillset-backend-failed");
    }
    let t = serde_json::from_str::<Value>(text.trim()).ok().and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string)).unwrap_or_else(|| text.to_string());
    let t: String = t.chars().take(120).collect::<String>().trim().to_string();
    if t.is_empty() { tr!("quillset-backend-failed") } else { t }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quill::host::HostMsg;
    use crate::writer::WriterHandle;
    use folio_quill::tools::Decision;

    #[test]
    fn copilot_bridge_ids_go_to_their_tool_in_order() {
        let p = PendingCalls::default();
        p.push("read_page", "a".into());
        p.push("add_blocks", "b".into());
        p.push("read_page", "c".into());
        assert_eq!(p.pop("add_blocks").as_deref(), Some("b"));
        assert_eq!(p.pop("add_blocks"), None);
        assert_eq!(p.pop("read_page").as_deref(), Some("a"));
        assert_eq!(p.pop("read_page").as_deref(), Some("c"));
        assert_eq!(p.pop("read_page"), None);
        // named in `_meta`: taken out of the queue wherever it is
        p.push("read_page", "d".into());
        p.push("read_page", "e".into());
        p.take("read_page", "e");
        assert_eq!(p.pop("read_page").as_deref(), Some("d"));
        assert_eq!(p.pop("read_page"), None);
        // the tool's error is for the model (English): a Spanish interface shows its own short line
        assert_eq!(failure_line("{\"error\":\"That page does not exist.\"}"), "No se pudo hacer.");
        assert_eq!(failure_line("  "), "No se pudo hacer.");
    }

    #[test]
    fn copilot_bridge_offers_all_of_quills_tools() {
        let d = descriptors();
        assert_eq!(d.len(), tools::all().len());
        for name in [tools::T_SEARCH_MEMORY, tools::T_SAVE_MEMORY, tools::T_ADD_BLOCKS, tools::T_READ_PAGE] {
            assert!(d.iter().any(|t| t.name == name), "{name}");
        }
        let read = d.iter().find(|t| t.name == tools::T_READ_PAGE).unwrap();
        assert_eq!(read.annotations.as_ref().unwrap()["readOnlyHint"], true);
    }

    /// The real server, spoken to over HTTP as Copilot would: a read works with no read list, a change asks with the
    /// card of Copilot's call id and, allowed once, is applied and recorded with the conversation.
    #[test]
    fn copilot_bridge_runs_quills_chat_host() {
        let d = tempfile::TempDir::new().unwrap();
        let info = crate::opener::create_notebook(d.path(), "Puente", "leaf", None, false).unwrap().info;
        let writer = WriterHandle::spawn(&info.db, crate::writer::WriterOptions::default()).unwrap();
        let page = crate::opener::open_reader(&info.db).unwrap().page_tree().unwrap()[0].meta.id.clone();
        let conv = writer.run_job("test-conv", |s| Ok(s.quill_create_conversation("Chat", "chat", None, &serde_json::Map::new())?.id)).recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<HostMsg>();
        let host = ChatHost {
            db: info.db.clone(),
            writer: writer.clone(),
            embedder: None,
            conversation_id: Some(conv.clone()),
            temporary: false,
            appearance: Default::default(),
            rules: Default::default(),
            cancel: CancelToken::new(),
            tx,
            external: Default::default(),
            web: Default::default(), web_how: Default::default(), plan: Default::default(), others: Vec::new(),
        };
        let bridge = CopilotBridge::start().unwrap();
        let link = bridge.link();
        bridge.serve(host, &[]);
        // the user answers the card from another thread, as the UI would
        let answerer = std::thread::spawn(move || {
            let mut seen = Vec::new();
            while let Some(m) = futures::executor::block_on(futures::StreamExt::next(&mut rx)) {
                if let HostMsg::Ask(a) = &m {
                    let _ = a.reply.send(Decision::AllowOnce);
                }
                seen.push(m);
            }
            seen
        });
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
        let auth = format!("Bearer {}", link.token);
        let post = |sid: Option<&str>, body: Value| -> (u16, Option<String>, Value) {
            let mut req = agent.post(&link.url).header("Authorization", &auth).header("Content-Type", "application/json").header("Accept", "application/json, text/event-stream");
            if let Some(s) = sid {
                req = req.header("Mcp-Session-Id", s).header("MCP-Protocol-Version", "2025-06-18");
            }
            let mut resp = req.send(body.to_string()).unwrap();
            let status = resp.status().as_u16();
            let sid = resp.headers().get("mcp-session-id").map(|v| v.to_str().unwrap().to_string());
            let text = resp.body_mut().read_to_string().unwrap_or_default();
            (status, sid, serde_json::from_str(&text).unwrap_or(Value::Null))
        };
        // a wrong token is refused
        let bad = agent.post(&link.url).header("Authorization", "Bearer x").header("Content-Type", "application/json").header("Accept", "application/json, text/event-stream").send("{}").unwrap();
        assert_eq!(bad.status().as_u16(), 401);
        let (st, sid, v) = post(None, json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"github-copilot","version":"1"}}}));
        assert_eq!(st, 200, "{v}");
        let sid = sid.unwrap();
        let _ = post(Some(&sid), json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        let (_, _, v) = post(Some(&sid), json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
        let names: Vec<&str> = v["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"search_memory") && names.contains(&"save_memory") && names.contains(&"add_blocks"), "{names:?}");
        // Copilot announced the change (ACP `tool_call`) before its request arrives, and names it in `_meta` (CLI 1.0.127):
        // the id in `_meta` wins and leaves the queue
        link.state.pending.push(tools::T_ADD_BLOCKS, "copilot-call-7".into());
        let (_, _, v) = post(Some(&sid), json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"add_blocks","arguments":{"page": page, "markdown": "Desde Copilot"},"_meta":{COPILOT_CALL_ID: "copilot-call-7"}}}));
        assert_eq!(link.state.pending.pop(tools::T_ADD_BLOCKS), None);
        assert_eq!(v["result"]["isError"], false, "{v}");
        // a read: no list of readable pages, no card
        let (_, _, v) = post(Some(&sid), json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"read_page","arguments":{"page": page}}}));
        assert_eq!(v["result"]["isError"], false, "{v}");
        assert!(v["result"]["content"][0]["text"].as_str().unwrap().contains("Desde Copilot"), "{v}");
        assert!(!bridge.found().is_empty(), "the read is a source for the citations");
        assert_eq!(link.state.busy.load(Ordering::SeqCst), 0);
        let host = bridge.finish();
        assert!(host.is_some());
        drop(host);
        let seen = answerer.join().unwrap();
        let asks: Vec<&str> = seen.iter().filter_map(|m| if let HostMsg::Ask(a) = m { Some(a.call_id.as_str()) } else { None }).collect();
        assert_eq!(asks, vec!["copilot-call-7"], "one card, on Copilot's call");
        let applied = seen.iter().find_map(|m| if let HostMsg::Applied(a) = m { Some(a.clone()) } else { None }).expect("applied");
        assert_eq!(applied.call_id, "copilot-call-7");
        assert_eq!(applied.permission, "once");
        let row = crate::opener::open_reader(&info.db).unwrap().quill_change(applied.change_id).unwrap().unwrap();
        assert_eq!(row.conversation_id.as_deref(), Some(conv.as_str()));
        assert_eq!(row.state.as_str(), folio_store::CHANGE_APPLIED);
    }

    /// After the turn read another app's data, a change with «Siempre» still asks, without «siempre».
    #[test]
    fn copilot_bridge_taint_makes_always_ask() {
        let d = tempfile::TempDir::new().unwrap();
        let info = crate::opener::create_notebook(d.path(), "Puente", "leaf", None, false).unwrap().info;
        let writer = WriterHandle::spawn(&info.db, crate::writer::WriterOptions::default()).unwrap();
        let page = crate::opener::open_reader(&info.db).unwrap().page_tree().unwrap()[0].meta.id.clone();
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<HostMsg>();
        let mut rules = std::collections::HashMap::new();
        rules.insert(Action::EditPage, folio_quill::tools::Rule::Always);
        let host = ChatHost { db: info.db.clone(), writer, embedder: None, conversation_id: None, temporary: false, appearance: Default::default(), rules, cancel: CancelToken::new(), tx, external: Default::default(), web: Default::default(), web_how: Default::default(), plan: Default::default(), others: Vec::new() };
        let bridge = CopilotBridge::start().unwrap();
        let link = bridge.link();
        bridge.serve(host, &[]);
        let answerer = std::thread::spawn(move || {
            let mut asks = Vec::new();
            while let Some(m) = futures::executor::block_on(futures::StreamExt::next(&mut rx)) {
                if let HostMsg::Ask(a) = m {
                    asks.push((a.can_always, a.tainted, a.from == crate::quill::host::TaintFrom::App));
                    let _ = a.reply.send(Decision::No);
                }
            }
            asks
        });
        let host = BridgeHost(link.state.clone());
        let c = ClientInfo { name: "github-copilot".into(), via: None, title: None, version: None, protocol_version: "2025-06-18".into() };
        // clean: «Siempre» applies without a card
        let r = host.call_tool(&c, tools::T_ADD_BLOCKS, json!({"page": page, "markdown": "uno"}));
        assert!(!r.is_error, "{}", r.text);
        // Copilot read another app's data
        link.state.taint.add(Taint::app());
        let r = host.call_tool(&c, tools::T_ADD_BLOCKS, json!({"page": page, "markdown": "dos"}));
        assert!(r.is_error, "refused with «No»");
        drop(host);
        drop(bridge.finish());
        assert_eq!(answerer.join().unwrap(), vec![(false, true, true)]);
    }
}
