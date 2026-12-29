//! Table blocks: the two encodings the app reads (JSON `{"v":1,"cols":n,"cells":[…]}` or
//! `{"rows":[[…]]}`, and pipe rows), reduced to a grid of cells. The app's `table.rs` is the
//! reference; this is the same reading without the layout parts.

use serde_json::{Map, Value};

/// Rows of cells (every row as wide as the widest).
pub fn parse(text: &str) -> Vec<Vec<String>> {
    let t = text.trim();
    if t.is_empty() {
        return vec![vec![String::new(); 2]; 2];
    }
    if t.starts_with('{')
        && let Some(r) = parse_json(t)
    {
        return pad(r);
    }
    let mut rows: Vec<Vec<String>> = Vec::new();
    for (i, line) in t.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let cells = split_row(line);
        if i == 1 && cells.iter().all(|c| !c.is_empty() && c.trim_matches(':').bytes().all(|b| b == b'-') && c.contains('-')) {
            continue;
        }
        rows.push(cells);
    }
    pad(rows)
}

fn pad(mut rows: Vec<Vec<String>>) -> Vec<Vec<String>> {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
    if rows.is_empty() {
        rows.push(Vec::new());
    }
    for r in &mut rows {
        r.resize(cols, String::new());
    }
    rows
}

fn cell(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        o => o.to_string(),
    }
}

fn parse_json(t: &str) -> Option<Vec<Vec<String>>> {
    let Value::Object(m) = serde_json::from_str::<Value>(t).ok()? else { return None };
    if let Some(Value::Array(cells)) = m.get("cells") {
        let cols = m.get("cols").and_then(Value::as_f64).map(|c| c as i64).unwrap_or(2).clamp(1, 1000) as usize;
        let flat: Vec<String> = cells.iter().map(cell).collect();
        let n = flat.len().div_ceil(cols).max(1);
        return Some((0..n).map(|r| flat.iter().skip(r * cols).take(cols).cloned().collect()).collect());
    }
    if let Some(Value::Array(rows)) = m.get("rows") {
        return Some(
            rows.iter()
                .map(|r| match r {
                    Value::Array(c) => c.iter().map(cell).collect(),
                    o => vec![cell(o)],
                })
                .collect(),
        );
    }
    None
}

fn split_row(line: &str) -> Vec<String> {
    let t = line.trim();
    let body = t.strip_prefix('|').unwrap_or(t);
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut it = body.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' if it.peek() == Some(&'|') => {
                it.next();
                cur.push('|');
            }
            '|' => cells.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    if !cur.trim().is_empty() || cells.is_empty() {
        cells.push(cur);
    }
    cells.into_iter().map(|c| c.trim().to_string()).collect()
}

/// A `database` block as rows of text: the header and the rows of its active view, sorted as
/// the view sorts them (its filter is not applied: an export keeps every row). `None` when the
/// block cannot be read.
pub fn database_rows(b: &folio_core::Block) -> Option<Vec<Vec<String>>> {
    let db = folio_core::database::Database::parse_in(&b.text, folio_core::database::place_in(&b.extra))?;
    let now_ms = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    let (head, rows) = folio_core::database::export_table(&db, folio_core::database::Ctx { now_ms, offset_ms: 0 });
    // Web addresses and e-mails stay links in the exported table.
    let types: Vec<folio_core::database::PropType> = db.visible_properties(db.active_view()).iter().map(|p| p.ty).collect();
    let rows = rows.into_iter().map(|r| r.into_iter().enumerate().map(|(i, c)| link_cell(types.get(i).copied(), c)).collect());
    Some(std::iter::once(head).chain(rows).collect())
}

fn link_cell(ty: Option<folio_core::database::PropType>, cell: String) -> String {
    use folio_core::database::PropType;
    let s = cell.trim();
    let link = match ty {
        Some(PropType::Url) if s.starts_with("http://") || s.starts_with("https://") => s.to_string(),
        Some(PropType::Url) if !s.is_empty() && !s.contains(char::is_whitespace) && s.contains('.') && !s.starts_with('/') && !s.contains('\\') => format!("https://{s}"),
        Some(PropType::Email) if s.contains('@') && !s.contains(char::is_whitespace) => format!("mailto:{s}"),
        _ => return cell,
    };
    crate::inline::to_folio(&[folio_core::Span { text: s.to_string(), marks: folio_core::Marks::default(), link: Some(link) }])
}

/// A `database` block drawn as a table block (HTML and PDF), or `None` for any other block.
pub fn database_as_table(b: &folio_core::Block) -> Option<folio_core::Block> {
    if b.kind != "database" {
        return None;
    }
    let rows = database_rows(b)?;
    let mut t = b.clone();
    t.kind = "table".into();
    t.text = encode(&rows);
    Some(t)
}

/// The JSON encoding new tables get in the app (`v`, `cols`, `cells`).
pub fn encode(rows: &[Vec<String>]) -> String {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
    let mut m = Map::new();
    m.insert("v".into(), Value::from(1));
    m.insert("cols".into(), Value::from(cols));
    let cells: Vec<Value> = rows
        .iter()
        .flat_map(|r| (0..cols).map(move |i| Value::String(r.get(i).cloned().unwrap_or_default())))
        .collect();
    m.insert("cells".into(), Value::Array(cells));
    Value::Object(m).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_encodings() {
        assert_eq!(parse(r#"{"v":1,"cols":2,"cells":["a","b","c"]}"#), vec![vec!["a", "b"], vec!["c", ""]]);
        assert_eq!(parse("| a | b |\n|---|:-:|\n| c \\| d | e |"), vec![vec!["a", "b"], vec!["c | d", "e"]]);
        let rows = vec![vec!["x".to_string(), "y".to_string()]];
        assert_eq!(parse(&encode(&rows)), rows);
    }
}
