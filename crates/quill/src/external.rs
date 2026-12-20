//! Tools of other apps (external MCP servers the user connected in Ajustes › Quill › Herramientas externas): how
//! they are named and described to the model. The connection itself is `folio_mcp::client`; the app glues both
//! (`crates/app/src/quill/ext_mcp.rs`).
//!
//! - Name for the model: `<servidor>__<herramienta>`, both sanitized to `[A-Za-z0-9_-]` (OpenAI, Claude, Gemini and
//!   Mistral all accept `^[a-zA-Z0-9_-]{1,64}$`), at most 64 characters, unique in the turn.
//! - Schema: trimmed to what every provider takes (types, properties, required, items, enum, descriptions, bounds),
//!   at most [`MAX_SCHEMA_BYTES`]; a tool whose schema is still bigger is offered with a free-form object.
//! - At most [`MAX_TOOLS`] external tools per turn (the rest are left out, the first ones of each server first):
//!   every tool costs context, and small models choose worse with many.
//! - Results: text only, at most [`MAX_RESULT_CHARS`], wrapped in `<datos_externos>` ([`crate::prompt::external_block`]).

use folio_llm::ToolSpec;
use serde_json::{Map, Value, json};

/// External tools offered in one turn, at most.
pub const MAX_TOOLS: usize = 40;
/// Characters of one external result given to the model.
pub const MAX_RESULT_CHARS: usize = 16_000;
/// Bytes of one tool's schema (JSON).
pub const MAX_SCHEMA_BYTES: usize = 8_000;
/// Characters of one tool's description.
pub const MAX_DESCRIPTION_CHARS: usize = 600;
/// Between the server and the tool in the model-facing name.
pub const SEP: &str = "__";
const MAX_NAME: usize = 64;
const MAX_SLUG: usize = 24;

/// Whether a model-facing tool name is an external one (Quill's own names never contain `__`).
pub fn is_external(name: &str) -> bool {
    name.contains(SEP)
}

fn clean(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let c = if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' };
        // no `__` inside a part: it is the separator
        if c == '_' && out.ends_with('_') {
            continue;
        }
        out.push(c);
    }
    out.trim_matches('_').to_string()
}

/// A server's part of the names: from its name in Ajustes («Jira de la empresa» → `Jira_de_la_empresa`, cut).
pub fn server_slug(name: &str) -> String {
    let folded: String = name
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'Á' => 'A',
            'É' => 'E',
            'Í' => 'I',
            'Ó' => 'O',
            'Ú' => 'U',
            'Ñ' => 'N',
            c => c,
        })
        .collect();
    let mut s = clean(&folded);
    s.truncate(MAX_SLUG);
    let s = s.trim_matches('_').to_string();
    if s.is_empty() || !s.starts_with(|c: char| c.is_ascii_alphabetic()) { format!("mcp{}", if s.is_empty() { String::new() } else { format!("_{s}") }) } else { s }
}

/// The model-facing names of `(server slug, tool name)` pairs, in order, all different (a clash gets `_2`, `_3`…).
pub fn names(pairs: &[(String, String)]) -> Vec<String> {
    let mut used: Vec<String> = Vec::new();
    for (slug, tool) in pairs {
        let mut t = clean(tool);
        if t.is_empty() {
            t = "tool".into();
        }
        let room = MAX_NAME.saturating_sub(slug.len() + SEP.len());
        let base = format!("{slug}{SEP}{}", &t[..t.len().min(room)]);
        let mut name = base.clone();
        let mut k = 2;
        while used.iter().any(|u| u.eq_ignore_ascii_case(&name)) {
            let suffix = format!("_{k}");
            let keep = base.len().min(MAX_NAME - suffix.len());
            name = format!("{}{suffix}", &base[..keep]);
            k += 1;
        }
        used.push(name);
    }
    used
}

fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut o: String = s.chars().take(max).collect();
    o.push('…');
    o
}

fn trim_node(v: &Value, depth: usize) -> Value {
    let Some(o) = v.as_object() else { return json!({}) };
    if depth > 6 {
        return json!({});
    }
    let mut out = Map::new();
    // `type`: a list like ["string","null"] becomes its first non-null member (Gemini takes only one).
    match o.get("type") {
        Some(Value::String(t)) => {
            out.insert("type".into(), json!(t));
        }
        Some(Value::Array(a)) => {
            if let Some(t) = a.iter().filter_map(Value::as_str).find(|t| *t != "null").or_else(|| a.iter().filter_map(Value::as_str).next()) {
                out.insert("type".into(), json!(t));
            }
        }
        _ => {}
    }
    if let Some(d) = o.get("description").and_then(Value::as_str) {
        out.insert("description".into(), json!(cut(d, 300)));
    }
    if let Some(e) = o.get("enum").and_then(Value::as_array) {
        let e: Vec<Value> = e.iter().filter(|x| x.is_string() || x.is_number() || x.is_boolean()).take(50).cloned().collect();
        if !e.is_empty() {
            out.insert("enum".into(), Value::Array(e));
        }
    }
    for k in ["minimum", "maximum", "minItems", "maxItems", "minLength", "maxLength", "format", "default"] {
        if let Some(x) = o.get(k).filter(|x| x.is_number() || x.is_string() || x.is_boolean()) {
            out.insert(k.into(), x.clone());
        }
    }
    if let Some(p) = o.get("properties").and_then(Value::as_object) {
        let mut props = Map::new();
        for (k, sub) in p.iter().take(60) {
            props.insert(k.clone(), trim_node(sub, depth + 1));
        }
        out.insert("properties".into(), Value::Object(props));
        if let Some(r) = o.get("required").and_then(Value::as_array) {
            let r: Vec<Value> = r.iter().filter(|x| x.as_str().is_some_and(|k| p.contains_key(k))).cloned().collect();
            if !r.is_empty() {
                out.insert("required".into(), Value::Array(r));
            }
        }
        out.entry("type").or_insert(json!("object"));
    }
    if let Some(i) = o.get("items") {
        out.insert("items".into(), trim_node(i, depth + 1));
    }
    // anyOf/oneOf: the first branch that is not just null (most providers take only plain schemas)
    if !out.contains_key("type") {
        for k in ["anyOf", "oneOf"] {
            if let Some(a) = o.get(k).and_then(Value::as_array)
                && let Some(b) = a.iter().find(|b| b.get("type").and_then(Value::as_str) != Some("null"))
            {
                let t = trim_node(b, depth + 1);
                if let Some(t) = t.as_object() {
                    for (k2, v2) in t {
                        out.entry(k2.clone()).or_insert(v2.clone());
                    }
                }
                break;
            }
        }
    }
    if out.get("type").and_then(Value::as_str) == Some("array") && !out.contains_key("items") {
        out.insert("items".into(), json!({}));
    }
    Value::Object(out)
}

/// The arguments schema the model sees: trimmed (see the module docs), always an object.
pub fn trim_schema(schema: &Value) -> Value {
    let mut t = trim_node(schema, 0);
    if t.get("type").and_then(Value::as_str) != Some("object") {
        t = json!({ "type": "object", "properties": {} });
    }
    if t.get("properties").is_none() {
        t["properties"] = json!({});
    }
    if serde_json::to_vec(&t).map(|b| b.len()).unwrap_or(usize::MAX) > MAX_SCHEMA_BYTES {
        return json!({ "type": "object", "properties": {} });
    }
    t
}

/// The tool as offered to the model. The description says whose it is.
pub fn spec(name: &str, server_label: &str, title: Option<&str>, description: &str, schema: &Value) -> ToolSpec {
    let what = if description.trim().is_empty() { title.unwrap_or("").trim().to_string() } else { description.trim().to_string() };
    let description = format!("[{}] {}", cut(server_label, 60), cut(&what, MAX_DESCRIPTION_CHARS)).trim().to_string();
    ToolSpec { name: name.to_string(), description, parameters: trim_schema(schema) }
}

/// The line shown while it runs: «Usando search_issues (Jira)».
pub fn describe(server_label: &str, tool: &str) -> String {
    folio_i18n::tr!("quillcore-tools-using", tool = tool, server = server_label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_valid_and_unique() {
        assert_eq!(server_slug("Jira de la empresa"), "Jira_de_la_empresa");
        assert_eq!(server_slug("Ñu móvil"), "Nu_movil");
        assert_eq!(server_slug("123"), "mcp_123");
        assert_eq!(server_slug("  "), "mcp");
        let n = names(&[("Jira".into(), "search issues".into()), ("Jira".into(), "search_issues".into()), ("x".into(), "a__b".into())]);
        assert_eq!(n, ["Jira__search_issues", "Jira__search_issues_2", "x__a_b"]);
        let long = names(&[("s".repeat(24), "t".repeat(80))]);
        assert_eq!(long[0].len(), 64);
        let re = |s: &str| s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        assert!(n.iter().chain(long.iter()).all(|s| re(s)));
        assert!(is_external("Jira__x") && !is_external("leer_pagina"));
    }

    #[test]
    fn schemas_are_trimmed() {
        let s = json!({
            "$schema": "http://json-schema.org/draft-07/schema#",
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "q": { "type": ["string", "null"], "description": "Consulta", "x-mcp-header": "Q" },
                "n": { "anyOf": [{ "type": "null" }, { "type": "integer", "minimum": 1 }] },
                "tags": { "type": "array" },
                "mode": { "type": "string", "enum": ["a", "b", { "no": 1 }] }
            },
            "required": ["q", "missing"]
        });
        let t = trim_schema(&s);
        assert_eq!(
            t,
            json!({
                "type": "object",
                "properties": {
                    "q": { "type": "string", "description": "Consulta" },
                    "n": { "type": "integer", "minimum": 1 },
                    "tags": { "type": "array", "items": {} },
                    "mode": { "type": "string", "enum": ["a", "b"] }
                },
                "required": ["q"]
            })
        );
        assert_eq!(trim_schema(&json!("nope")), json!({ "type": "object", "properties": {} }));
        let mut big = Map::new();
        for i in 0..60 {
            big.insert(format!("p{i}"), json!({ "type": "string", "description": "x".repeat(300) }));
        }
        assert_eq!(trim_schema(&json!({ "type": "object", "properties": big })), json!({ "type": "object", "properties": {} }));
    }

    #[test]
    fn spec_says_whose_it_is() {
        let s = spec("Jira__search", "Jira", Some("Buscar"), "", &json!({ "type": "object" }));
        assert_eq!(s.description, "[Jira] Buscar");
        assert_eq!(s.parameters, json!({ "type": "object", "properties": {} }));
    }
}
