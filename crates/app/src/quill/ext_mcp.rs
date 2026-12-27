//! The MCP servers of other apps, on a computer: what is common with the phone is `folio_quill::ext_mcp`; here, the
//! system's keyring and what GitHub Copilot is given of them.

use folio_mcp::client::{HttpAuth, ServerSpec};
use folio_quill::external;
use folio_quill::tools::Rule;
use serde_json::{Value, json};
use zeroize::Zeroizing;

pub use folio_quill::ext_mcp::*;

use super::keys;

struct Keyring;

impl Vault for Keyring {
    fn put(&self, name: &str, value: &str) -> Result<KeyPlace, String> {
        keys::put_named(name, value)
    }

    fn get(&self, name: &str) -> Option<(Zeroizing<String>, KeyPlace)> {
        keys::read_named(name)
    }

    fn erase(&self, name: &str) {
        keys::erase_named(name)
    }
}

/// Before anything is asked of a server.
pub fn install() {
    set_vault(Keyring);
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
