//! YAML front matter: written as `key: <JSON value>` lines (JSON is valid YAML), read with a small
//! reader of the subset notes use (scalars, quoted strings, JSON/flow values, `- item` lists).
//! Anything it does not understand is kept as text.

use serde_json::{Map, Value};

/// Split `---\n…\n---` off the top of a file. Returns (fields, body).
pub fn split(src: &str) -> (Map<String, Value>, &str) {
    let s = src.strip_prefix('\u{feff}').unwrap_or(src);
    let Some(rest) = s.strip_prefix("---\n").or_else(|| s.strip_prefix("---\r\n")) else { return (Map::new(), s) };
    let mut off = 0;
    for line in rest.split_inclusive('\n') {
        let l = line.trim_end_matches(['\r', '\n']);
        if l == "---" || l == "..." {
            let body = &rest[off + line.len()..];
            return (parse(&rest[..off]), body);
        }
        off += line.len();
    }
    (Map::new(), s)
}

fn scalar(v: &str) -> Value {
    let v = v.trim();
    if v.is_empty() || v == "~" || v == "null" {
        return Value::Null;
    }
    if v.starts_with(['"', '{', '[']) {
        if let Ok(j) = serde_json::from_str::<Value>(v) {
            return j;
        }
        if let Some(inner) = v.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
            return Value::Array(inner.split(',').map(|x| scalar(x)).filter(|x| !x.is_null()).collect());
        }
    }
    if let Some(inner) = v.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')) {
        return Value::String(inner.replace("''", "'"));
    }
    match v {
        "true" => return Value::Bool(true),
        "false" => return Value::Bool(false),
        _ => {}
    }
    if let Ok(n) = v.parse::<i64>() {
        return Value::from(n);
    }
    let v = match v.find(" #") {
        Some(i) => v[..i].trim_end(),
        None => v,
    };
    Value::String(v.to_string())
}

fn parse(block: &str) -> Map<String, Value> {
    let mut out = Map::new();
    let mut cur: Option<(String, Vec<String>)> = None;
    let flush = |out: &mut Map<String, Value>, cur: &mut Option<(String, Vec<String>)>| {
        if let Some((k, lines)) = cur.take() {
            let items: Vec<&str> = lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
            let v = if !items.is_empty() && items.iter().all(|l| l.starts_with("- ") || *l == "-") {
                Value::Array(items.iter().map(|l| scalar(l.trim_start_matches('-'))).collect())
            } else if items.is_empty() {
                Value::Null
            } else {
                Value::String(lines.join("\n"))
            };
            out.insert(k, v);
        }
    };
    for line in block.lines() {
        if line.trim_start().starts_with('#') && !line.starts_with(' ') {
            continue;
        }
        let indented = line.starts_with([' ', '\t']) || line.trim_start().starts_with("- ");
        if indented {
            if let Some((_, l)) = cur.as_mut() {
                l.push(line.to_string());
            }
            continue;
        }
        let Some((k, v)) = line.split_once(':') else { continue };
        flush(&mut out, &mut cur);
        let k = k.trim().trim_matches(['"', '\'']).to_string();
        if k.is_empty() {
            continue;
        }
        if v.trim().is_empty() {
            cur = Some((k, Vec::new()));
        } else {
            out.insert(k, scalar(v));
        }
    }
    flush(&mut out, &mut cur);
    out
}

/// `---` block for `fields` (values written as JSON, which YAML reads too).
pub fn write(fields: &[(String, Value)]) -> String {
    let mut o = String::from("---\n");
    for (k, v) in fields {
        let key = if k.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') && !k.is_empty() { k.clone() } else { Value::String(k.clone()).to_string() };
        o.push_str(&format!("{key}: {v}\n"));
    }
    o.push_str("---\n\n");
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_it_writes_and_common_obsidian_shapes() {
        let fm = write(&[("title".into(), Value::from("Hola: \"mundo\"")), ("order".into(), Value::from(3)), ("folio".into(), serde_json::json!({"a":[1,"x"]}))]);
        let src = fm + "cuerpo";
        let (m, body) = split(&src);
        assert_eq!(m["title"], "Hola: \"mundo\"");
        assert_eq!(m["order"], 3);
        assert_eq!(m["folio"]["a"][1], "x");
        assert_eq!(body, "\ncuerpo");
        let (m, body) = split("---\ntags:\n  - uno\n  - dos\naliases: [a, b]\ntitle: 'It''s'\ndate: 2024-01-02 # comment\n---\n# H\n");
        assert_eq!(m["tags"], serde_json::json!(["uno", "dos"]));
        assert_eq!(m["aliases"], serde_json::json!(["a", "b"]));
        assert_eq!(m["title"], "It's");
        assert_eq!(m["date"], "2024-01-02");
        assert_eq!(body, "# H\n");
        assert_eq!(split("no front matter").1, "no front matter");
        assert_eq!(split("---\nunclosed").1, "---\nunclosed");
    }
}
