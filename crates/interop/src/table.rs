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

thread_local! {
    /// What is around the databases being written, by their block ([`meet`]).
    static AROUND: std::cell::RefCell<std::collections::HashMap<String, folio_core::database::Around>> = Default::default();
}

/// Read what the databases among `blocks` say of others: their relations, and what is worked out through them.
pub(crate) fn meet(store: &folio_store::Store, blocks: &[folio_core::Block]) {
    for b in blocks.iter().filter(|b| b.kind == "database" && !b.id.is_empty()) {
        match store.database(b) {
            Ok(Some(db)) => drop(AROUND.with_borrow_mut(|a| a.insert(b.id.clone(), db.around))),
            Ok(None) => {}
            Err(e) => folio_log::warn("export: what is around a database could not be read", &[("error", folio_log::err(&e))]),
        }
    }
}

/// Another notebook, or the same one later: nothing of before holds.
pub(crate) fn forget() {
    AROUND.with_borrow_mut(|a| a.clear());
}

/// The database of a block, with what [`meet`] found around it.
pub(crate) fn read(b: &folio_core::Block) -> Option<folio_core::database::Database> {
    let mut db = folio_core::database::Database::parse_in(&b.text, folio_core::database::place_in(&b.extra))?;
    let id = b.extra.get(crate::panel::OF).and_then(Value::as_str).unwrap_or(&b.id);
    if let Some(a) = AROUND.with_borrow(|a| a.get(id).cloned()) {
        db.around = a;
    }
    Some(db)
}

/// A `database` block as rows of text: the header and the rows of its active view, sorted as
/// the view sorts them (its filter is not applied: an export keeps every row). `None` when the
/// block cannot be read.
pub fn database_rows(b: &folio_core::Block) -> Option<Vec<Vec<String>>> {
    let db = read(b)?;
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

/// A `database` block as the blocks of text that say the same: its name, and a table, or one for each of its groups with
/// the group's name over it. What the view works out of a column goes in a last row. `None` for any other block. A chart
/// (`with_rows` off) gives only its name: it is drawn apart.
pub fn database_as_blocks(b: &folio_core::Block, with_rows: bool) -> Option<Vec<folio_core::Block>> {
    use folio_core::database::{ViewType, layout, view_rows};
    if b.kind != "database" {
        return None;
    }
    let db = read(b)?;
    let of = |kind: &str, text: String| folio_core::Block { id: String::new(), kind: kind.into(), text, depth: b.depth, checked: None, extra: Default::default() };
    let mut out = Vec::new();
    if let Some(t) = title(b) {
        out.push(of("h3", t.to_string()));
    }
    if !with_rows {
        return Some(out);
    }
    let ctx = now();
    let mut view = db.active_view().clone();
    // A form is what it asks, not what has been answered.
    if view.ty == ViewType::Form {
        let form = &view.form;
        let title = if form.title.is_empty() { &view.name } else { &form.title };
        out.push(of("paragraph", bold(title)));
        out.extend((!form.intro.is_empty()).then(|| of("paragraph", plain(&form.intro))));
        out.extend(db.questions(&view).into_iter().map(|q| of("bullet", plain(&format!("{}{}", q.ask, if q.must { " *" } else { "" })))));
        return Some(out);
    }
    // (an export keeps every row)
    if crate::panel::share(b).is_none() {
        view.filter = None;
    }
    let rows = view_rows(&db, &view, ctx, "");
    let props = db.visible_properties(&view);
    let head: Vec<String> = props.iter().map(|p| p.name.clone()).collect();
    let table = |out: &mut Vec<folio_core::Block>, rows: &[usize]| {
        let mut all = vec![head.clone()];
        all.extend(folio_core::database::export_rows(&db, rows, ctx).into_iter().map(|r| r.into_iter().zip(&props).map(|(c, p)| link_cell(Some(p.ty), c)).collect()));
        let sums = layout::totals(&db, &view, rows, ctx);
        if sums.iter().any(|s| props.iter().any(|p| p.id == s.prop)) {
            all.push(props.iter().map(|p| sums.iter().find(|s| s.prop == p.id).map_or(String::new(), |s| format!("{}: {}", s.what, s.value))).collect());
        }
        out.push(of("table", encode(&all)));
        out.len() - 1
    };
    match layout::sections(&db, &view, &rows, ctx) {
        None => drop(table(&mut out, &rows)),
        Some(all) => {
            for s in all.iter().filter(|s| !s.rows.is_empty()) {
                let at = table(&mut out, &s.rows);
                out.insert(at, of("paragraph", bold(&s.name)));
            }
        }
    }
    // (what points at the block finds the first of them)
    if let Some(first) = out.first_mut() {
        first.id = b.id.clone();
    }
    Some(out)
}

/// The name a database has in its page.
pub fn title(b: &folio_core::Block) -> Option<&str> {
    b.extra.get(folio_core::database::TITLE).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty())
}

fn plain(s: &str) -> String {
    crate::inline::to_folio(&[folio_core::Span { text: s.to_string(), marks: Default::default(), link: None }])
}

fn bold(s: &str) -> String {
    crate::inline::to_folio(&[folio_core::Span { text: s.to_string(), marks: folio_core::Marks { bold: true, ..Default::default() }, link: None }])
}

pub(crate) fn now() -> folio_core::database::Ctx {
    let now_ms = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    folio_core::database::Ctx { now_ms, offset_ms: 0 }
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
