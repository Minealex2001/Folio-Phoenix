//! Manual check against real MCP clients (MCP Inspector, mcp-remote): a server with one `echo` tool that
//! approves every client. Never shipped.
//!
//!   ./x.ps1 run -p folio-mcp --example serve -- <port> <token>

use std::sync::Arc;

use folio_mcp::{ClientInfo, McpConfig, McpHost, McpServer, RequestEvent, ToolDescriptor, ToolResult};
use serde_json::{Value, json};

struct Echo;

impl McpHost for Echo {
    fn approve_client(&self, client: &ClientInfo) -> bool {
        eprintln!("approve {:?} ({})", client.name, client.protocol_version);
        true
    }
    fn list_tools(&self, _: &ClientInfo) -> Vec<ToolDescriptor> {
        vec![ToolDescriptor {
            name: "echo".into(),
            title: Some("Eco".into()),
            description: "Devuelve el texto".into(),
            input_schema: json!({"type":"object","properties":{"text":{"type":"string"}},"required":["text"]}),
            annotations: Some(json!({"readOnlyHint": true})),
        }]
    }
    fn call_tool(&self, _: &ClientInfo, _: &str, args: Value) -> ToolResult {
        ToolResult::ok(args["text"].as_str().unwrap_or_default().to_string())
    }
    fn call_tool_with_meta(&self, c: &ClientInfo, name: &str, args: Value, meta: Option<&Value>) -> ToolResult {
        eprintln!("call {name} meta {}", meta.map(Value::to_string).unwrap_or_default());
        self.call_tool(c, name, args)
    }
    fn on_request(&self, e: &RequestEvent) {
        eprintln!("{} {:?} -> {} in {:?}", e.method, e.tool, e.status, e.elapsed);
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let port: u16 = args.next().and_then(|p| p.parse().ok()).unwrap_or(folio_mcp::DEFAULT_PORT);
    let token = args.next().unwrap_or_else(folio_mcp::new_token);
    let mut cfg = McpConfig::new(token);
    cfg.port = port;
    let srv = McpServer::start(cfg, Arc::new(Echo)).unwrap_or_else(|e| panic!("{e}"));
    eprintln!("listening on {}", srv.url());
    loop {
        std::thread::park();
    }
}
