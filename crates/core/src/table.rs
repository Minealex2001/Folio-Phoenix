//! Table blocks: parsing and writing the two encodings found in notebooks, and
//! the pure layout maths (column widths, row-count guess) behind rendering.
//!
//! No GPUI types in here.
//!
//! # Encodings
//!
//! * **JSON** (what the Flutter app writes today, `FolioTableData`):
//!   `{"v":1,"cols":2,"cells":["a","b","c","d"]}`, cells row-major. A ragged
//!   `cells` array is padded to whole rows, like the old app does. Tolerated as
//!   well: a `rows` array of arrays instead of `cols`/`cells`, and non-string cells.
//! * **Pipe** (the older, text based format and what Markdown tables look like):
//!   one row per line, cells separated by `|`, optional leading and trailing
//!   pipe, an optional separator row (`---`, `:---:`, `---:`) right after the
//!   first row that makes it a header row and sets the column alignment. `\|`
//!   is a literal pipe inside a cell. Ragged rows are padded to the widest.
//!
//! A table remembers how it was written ([`Style`]) and [`Table::encode`]
//! writes it back the same way. A block that is never edited is never
//! re-encoded, so untouched notebooks stay byte-identical; the encoder only has
//! to be stable for what it produces itself (`parse(encode(t)) == t`).

use serde_json::{Map, Value};

/// Column alignment given by a pipe table's separator row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    None,
    Left,
    Center,
    Right,
}

/// How a table was written, so it can be written back the same way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Style {
    Json {
        /// Keys were written `cells, cols, v` (the canonical, sorted form of the
        /// stress vault) instead of the app's `v, cols, cells`.
        sorted_keys: bool,
        /// The `v` key was present.
        versioned: bool,
    },
    Pipe {
        lead: bool,
        trail: bool,
        /// Cells are surrounded by a space: `| a | b |` rather than `|a|b|`.
        spaced: bool,
        crlf: bool,
        final_newline: bool,
    },
}

impl Style {
    /// The encoding new tables get.
    pub fn json() -> Style {
        Style::Json { sorted_keys: false, versioned: true }
    }
}

/// A parsed table. Every row has exactly `cols` cells.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub cols: usize,
    pub rows: Vec<Vec<String>>,
    /// The first row is a header (pipe: a separator row followed it).
    pub header: bool,
    pub aligns: Vec<Align>,
    pub style: Style,
}

impl Table {
    /// The source of a block that becomes a table, or stops being one: a table is JSON, and as text, the one of Markdown.
    pub fn converted(src: &str, from_table: bool, to_table: bool) -> String {
        match (from_table, to_table) {
            (true, false) => {
                let mut t = Table::parse(src);
                t.style = Style::Pipe { lead: true, trail: true, spaced: true, crlf: false, final_newline: false };
                t.encode()
            }
            (false, true) => {
                let mut t = Table::parse(src.trim());
                t.style = Style::json();
                t.encode()
            }
            _ => src.to_string(),
        }
    }

    /// A new table in the current (JSON) encoding.
    pub fn empty(cols: usize, rows: usize) -> Table {
        let cols = cols.max(1);
        Table {
            cols,
            rows: vec![vec![String::new(); cols]; rows.max(1)],
            header: true,
            aligns: vec![Align::None; cols],
            style: Style::json(),
        }
    }

    /// Tolerant parser: never fails, an unreadable text becomes a one-cell table.
    pub fn parse(text: &str) -> Table {
        if text.trim().is_empty() {
            return Table::empty(2, 2);
        }
        if text.trim_start().starts_with('{')
            && let Some(t) = parse_json(text)
        {
            return t;
        }
        parse_pipe(text)
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn cell(&self, row: usize, col: usize) -> &str {
        self.rows.get(row).and_then(|r| r.get(col)).map(String::as_str).unwrap_or("")
    }

    pub fn align(&self, col: usize) -> Align {
        self.aligns.get(col).copied().unwrap_or_default()
    }

    /// Set a cell; false if it does not exist or did not change.
    pub fn set_cell(&mut self, row: usize, col: usize, text: &str) -> bool {
        match self.rows.get_mut(row).and_then(|r| r.get_mut(col)) {
            Some(c) if c != text => {
                *c = text.to_string();
                true
            }
            _ => false,
        }
    }

    /// Insert an empty row so that it becomes row `at` (clamped).
    pub fn insert_row(&mut self, at: usize) {
        let at = at.min(self.rows.len());
        self.rows.insert(at, vec![String::new(); self.cols]);
    }

    /// Remove row `row`; the last row cannot be removed.
    pub fn remove_row(&mut self, row: usize) -> bool {
        if self.rows.len() <= 1 || row >= self.rows.len() {
            return false;
        }
        self.rows.remove(row);
        true
    }

    /// Insert an empty column so that it becomes column `at` (clamped).
    pub fn insert_col(&mut self, at: usize) {
        let at = at.min(self.cols);
        for r in &mut self.rows {
            r.insert(at, String::new());
        }
        self.aligns.insert(at.min(self.aligns.len()), Align::None);
        self.cols += 1;
    }

    /// Remove column `col`; the last column cannot be removed.
    pub fn remove_col(&mut self, col: usize) -> bool {
        if self.cols <= 1 || col >= self.cols {
            return false;
        }
        for r in &mut self.rows {
            r.remove(col);
        }
        if col < self.aligns.len() {
            self.aligns.remove(col);
        }
        self.cols -= 1;
        true
    }

    /// Put `grid` with its first cell at (`row`, `col`), over what there was, adding the rows and columns it needs.
    /// Returns whether anything changed.
    pub fn paste(&mut self, row: usize, col: usize, grid: &[Vec<String>]) -> bool {
        let width = grid.iter().map(Vec::len).max().unwrap_or(0);
        if width == 0 {
            return false;
        }
        let mut changed = false;
        while self.rows.len() < row + grid.len() {
            self.insert_row(self.rows.len());
            changed = true;
        }
        while self.cols < col + width {
            self.insert_col(self.cols);
            changed = true;
        }
        for (r, line) in grid.iter().enumerate() {
            for (c, text) in line.iter().enumerate() {
                changed |= self.set_cell(row + r, col + c, text);
            }
        }
        changed
    }

    /// The block text for this table, in the encoding it was read in.
    pub fn encode(&self) -> String {
        match &self.style {
            Style::Json { sorted_keys, versioned } => encode_json(self, *sorted_keys, *versioned),
            Style::Pipe { lead, trail, spaced, crlf, final_newline } => {
                encode_pipe(self, *lead, *trail, *spaced, *crlf, *final_newline)
            }
        }
    }
}

// ---------------------------------------------------------------- JSON

fn cell_text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn parse_json(text: &str) -> Option<Table> {
    let Value::Object(map) = serde_json::from_str::<Value>(text).ok()? else { return None };
    let versioned = map.contains_key("v");
    let sorted_keys = match (map.keys().position(|k| k == "cells"), map.keys().position(|k| k == "cols")) {
        (Some(a), Some(b)) => a < b,
        (Some(0), None) => true,
        _ => false,
    };
    let (cols, rows) = if let Some(Value::Array(cells)) = map.get("cells") {
        let cols = map.get("cols").and_then(Value::as_f64).map(|c| c as i64).unwrap_or(2).clamp(1, 1000) as usize;
        let flat: Vec<String> = cells.iter().map(cell_text).collect();
        let nrows = flat.len().div_ceil(cols).max(1);
        let mut rows = Vec::with_capacity(nrows);
        for r in 0..nrows {
            let mut row: Vec<String> = flat.iter().skip(r * cols).take(cols).cloned().collect();
            row.resize(cols, String::new());
            rows.push(row);
        }
        (cols, rows)
    } else if let Some(Value::Array(rows)) = map.get("rows") {
        let rows: Vec<Vec<String>> = rows
            .iter()
            .map(|r| match r {
                Value::Array(cells) => cells.iter().map(cell_text).collect(),
                other => vec![cell_text(other)],
            })
            .collect();
        let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
        let rows = rows
            .into_iter()
            .map(|mut r| {
                r.resize(cols, String::new());
                r
            })
            .collect::<Vec<_>>();
        (cols, if rows.is_empty() { vec![vec![String::new(); cols]] } else { rows })
    } else {
        return None;
    };
    Some(Table { cols, rows, header: true, aligns: vec![Align::None; cols], style: Style::Json { sorted_keys, versioned } })
}

fn encode_json(t: &Table, sorted_keys: bool, versioned: bool) -> String {
    let cells: Vec<Value> = t.rows.iter().flatten().map(|c| Value::String(c.clone())).collect();
    let mut m = Map::new();
    let put_cells = |m: &mut Map<String, Value>| m.insert("cells".into(), Value::Array(cells.clone()));
    if sorted_keys {
        put_cells(&mut m);
        m.insert("cols".into(), Value::from(t.cols));
        if versioned {
            m.insert("v".into(), Value::from(1));
        }
    } else {
        if versioned {
            m.insert("v".into(), Value::from(1));
        }
        m.insert("cols".into(), Value::from(t.cols));
        put_cells(&mut m);
    }
    serde_json::to_string(&Value::Object(m)).unwrap_or_default()
}

// ---------------------------------------------------------------- pipe

/// Split one line into cells at unescaped pipes. Also reports whether the line
/// started / ended with a pipe and whether the first cell was padded by a space.
fn split_row(line: &str) -> (Vec<String>, bool, bool, bool) {
    let t = line.trim();
    let lead = t.starts_with('|');
    let body = if lead { &t[1..] } else { t };
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                chars.next();
                cur.push('|');
            }
            '|' => {
                cells.push(std::mem::take(&mut cur));
            }
            c => cur.push(c),
        }
    }
    // A trailing pipe leaves an empty last piece that is not a cell.
    let trail = t.len() > usize::from(lead) && body.ends_with('|') && !body.ends_with("\\|");
    if !trail || !cur.is_empty() {
        cells.push(cur);
    }
    if cells.is_empty() {
        cells.push(String::new());
    }
    let spaced = body.starts_with(' ') || body.contains(" | ") || (body.is_empty() && lead);
    (cells.into_iter().map(|c| c.trim().to_string()).collect(), lead, trail, spaced)
}

fn separator_aligns(cells: &[String]) -> Option<Vec<Align>> {
    if cells.is_empty() {
        return None;
    }
    cells
        .iter()
        .map(|c| {
            let left = c.starts_with(':');
            let right = c.ends_with(':') && c.len() > 1;
            let dashes = c.trim_matches(':');
            if dashes.is_empty() || !dashes.bytes().all(|b| b == b'-') {
                return None;
            }
            Some(match (left, right) {
                (true, true) => Align::Center,
                (true, false) => Align::Left,
                (false, true) => Align::Right,
                _ => Align::None,
            })
        })
        .collect()
}

fn parse_pipe(text: &str) -> Table {
    let crlf = text.contains("\r\n");
    let final_newline = text.ends_with('\n');
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut aligns: Option<Vec<Align>> = None;
    let (mut lead, mut trail, mut spaced) = (true, true, true);
    for (i, line) in lines.by_ref().enumerate() {
        let (cells, l, t, s) = split_row(line);
        if i == 0 {
            (lead, trail, spaced) = (l, t, s);
        }
        if i == 1
            && aligns.is_none()
            && let Some(a) = separator_aligns(&cells)
        {
            aligns = Some(a);
            continue;
        }
        rows.push(cells);
    }
    let header = aligns.is_some();
    let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(aligns.as_ref().map_or(0, Vec::len)).max(1);
    for r in &mut rows {
        r.resize(cols, String::new());
    }
    if rows.is_empty() {
        rows.push(vec![String::new(); cols]);
    }
    let mut aligns = aligns.unwrap_or_default();
    aligns.resize(cols, Align::None);
    Table { cols, rows, header, aligns, style: Style::Pipe { lead, trail, spaced, crlf, final_newline } }
}

fn escape_cell(c: &str) -> String {
    // Cells are one line in a pipe table.
    let mut out = String::with_capacity(c.len());
    for ch in c.chars() {
        match ch {
            '|' => out.push_str("\\|"),
            '\n' | '\r' => out.push(' '),
            ch => out.push(ch),
        }
    }
    out
}

fn encode_pipe(t: &Table, lead: bool, trail: bool, spaced: bool, crlf: bool, final_newline: bool) -> String {
    let join = if spaced { " | " } else { "|" };
    let line = |cells: Vec<String>| {
        let mut s = String::new();
        if lead {
            s.push('|');
            if spaced {
                s.push(' ');
            }
        }
        s.push_str(&cells.join(join));
        if trail {
            if spaced {
                s.push(' ');
            }
            s.push('|');
        }
        s
    };
    let mut lines = Vec::with_capacity(t.rows.len() + 1);
    for (i, row) in t.rows.iter().enumerate() {
        lines.push(line(row.iter().map(|c| escape_cell(c)).collect()));
        if i == 0 && t.header {
            lines.push(line(
                (0..t.cols)
                    .map(|c| {
                        match t.aligns.get(c).copied().unwrap_or_default() {
                            Align::None => "---",
                            Align::Left => ":---",
                            Align::Center => ":---:",
                            Align::Right => "---:",
                        }
                        .to_string()
                    })
                    .collect(),
            ));
        }
    }
    let nl = if crlf { "\r\n" } else { "\n" };
    let mut out = lines.join(nl);
    if final_newline {
        out.push_str(nl);
    }
    out
}

// ---------------------------------------------------------------- layout

/// Pixel constants of a table cell (from the theme).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellMetrics {
    /// Average width of a character at the cell font size.
    pub char_w: f32,
    pub pad_x: f32,
    pub pad_y: f32,
    pub line_h: f32,
    pub min_w: f32,
    pub max_w: f32,
}

impl CellMetrics {
    /// Cell metrics for body text of `body` px with line height `line_h` (all in px).
    pub fn for_body(body: f32, line_h: f32) -> Self {
        CellMetrics { char_w: body * 0.52, pad_x: 10., pad_y: 6., line_h, min_w: 96., max_w: 320. }
    }
}

/// The cells in copied text: what a spreadsheet copies (tabs between cells, a cell with line breaks in quotes) or a
/// Markdown table. `None`: ordinary text.
pub fn grid_of(text: &str) -> Option<Vec<Vec<String>>> {
    let t = text.trim_matches(['\r', '\n']);
    if t.trim_start().starts_with('|') && t.lines().count() >= 2 && t.lines().nth(1).is_some_and(|l| l.contains("---")) {
        return Some(Table::parse(t).rows);
    }
    if !t.contains('\t') {
        return None;
    }
    let mut rows = vec![vec![String::new()]];
    let mut chars = t.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        let cell = rows.last_mut().and_then(|r| r.last_mut()).expect("there is always a cell");
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() => quoted = true,
            '\t' if !quoted => rows.last_mut().expect("one row").push(String::new()),
            '\n' if !quoted => rows.push(vec![String::new()]),
            '\r' => {}
            c => cell.push(c),
        }
    }
    Some(rows)
}

/// Width of `s` in character cells: wide (CJK, emoji) characters count double.
pub fn text_units(s: &str) -> f32 {
    s.chars()
        .map(|c| match c as u32 {
            0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE6F | 0xFF00..=0xFF60 | 0x1F300..=0x1FAFF => 2.,
            _ => 1.,
        })
        .sum()
}

/// Source text with the inline Markdown markers dropped (cheap approximation
/// used for sizing only).
fn visible_len(s: &str) -> f32 {
    text_units(&s.replace("**", "").replace("~~", "").replace(['*', '`'], ""))
}

/// Column widths from content, clamped to `[min_w, max_w]`.
pub fn column_widths(t: &Table, m: &CellMetrics) -> Vec<f32> {
    (0..t.cols)
        .map(|c| {
            let longest = t.rows.iter().map(|r| visible_len(&r[c])).fold(0., f32::max);
            (longest * m.char_w + m.pad_x * 2.).clamp(m.min_w, m.max_w)
        })
        .collect()
}

/// Wrapped lines of cell `text` in a column `width` px wide.
pub fn cell_lines(text: &str, width: f32, m: &CellMetrics) -> usize {
    let per_line = ((width - m.pad_x * 2.) / m.char_w).floor().max(1.);
    let mut total = 0usize;
    for line in text.split('\n') {
        total += (visible_len(line) / per_line).ceil().max(1.) as usize;
    }
    total.max(1)
}

/// Height of row `r`: the tallest cell, wrapped at its column width.
pub fn row_height(t: &Table, r: usize, widths: &[f32], m: &CellMetrics) -> f32 {
    let lines = (0..t.cols).map(|c| cell_lines(&t.rows[r][c], widths[c], m)).max().unwrap_or(1);
    lines as f32 * m.line_h + m.pad_y * 2.
}

/// Cheap row count of a table's source text without parsing it (used to guess
/// the row height of a page full of tables before any of them is shown).
pub fn quick_row_count(source: &str) -> usize {
    let trimmed = source.trim_start();
    if trimmed.starts_with('{') {
        let Some(p) = source.find("\"cells\"") else { return 2 };
        let rest = &source[p + 7..];
        let (mut quotes, mut esc) = (0usize, false);
        let mut depth_started = false;
        for b in rest.bytes() {
            if esc {
                esc = false;
                continue;
            }
            match b {
                b'\\' => esc = true,
                b'"' => quotes += 1,
                b']' if quotes % 2 == 0 && depth_started => break,
                b'[' if quotes % 2 == 0 => depth_started = true,
                _ => {}
            }
        }
        let cells = quotes / 2;
        let cols = source
            .find("\"cols\"")
            .and_then(|p| {
                source[p + 6..].trim_start_matches([':', ' ']).split(|c: char| !c.is_ascii_digit()).next()?.parse::<usize>().ok()
            })
            .unwrap_or(2)
            .max(1);
        cells.div_ceil(cols).max(1)
    } else {
        let mut lines = source.lines().filter(|l| !l.trim().is_empty());
        let n = lines.clone().count();
        let sep = lines.nth(1).is_some_and(|l| l.contains("--") && l.bytes().all(|b| matches!(b, b'-' | b':' | b'|' | b' ')));
        (n - usize::from(sep)).max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Check the parser against real table texts kept outside the repository: one file per
    /// table in the folder named by `FOLIO_TABLE_SAMPLES`. Prints counts only, never content.
    /// Run with `./x.ps1 test -p folio-app samples_from_disk -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn samples_from_disk() {
        let Some(dir) = std::env::var_os("FOLIO_TABLE_SAMPLES") else { return };
        let (mut json, mut pipe, mut stable, mut shape_ok, mut one_cell) = (0, 0, 0, 0, 0);
        let mut bad = Vec::new();
        for e in std::fs::read_dir(dir).unwrap() {
            let path = e.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let t = Table::parse(&text);
            let is_json = text.trim_start().starts_with('{');
            if is_json { json += 1 } else { pipe += 1 }
            // Informative only: an untouched table is never re-encoded, and a spacing
            // difference after an edit (for example `| |` against `|  |`) reads the same.
            if t.encode() == text {
                stable += 1;
            }
            if t.cols == 1 && t.rows.len() == 1 {
                one_cell += 1;
            }
            if !is_json {
                let lines: Vec<&str> = text.lines().collect();
                let cols = lines.iter().map(|l| l.matches('|').count() + 1).max().unwrap_or(1);
                if t.rows.len() == lines.len() && t.cols == cols {
                    shape_ok += 1;
                } else {
                    bad.push(format!(
                        "{}: {} lines x {} cols expected, parsed {} x {} (header {})",
                        path.file_name().unwrap().to_string_lossy(),
                        lines.len(),
                        cols,
                        t.rows.len(),
                        t.cols,
                        t.header
                    ));
                }
            }
        }
        println!("json={json} pipe={pipe} byte_stable={stable} pipe_shape_ok={shape_ok} one_cell={one_cell}");
        for b in bad.iter().take(20) {
            println!("  {b}");
        }
        assert!(bad.is_empty(), "{} tables did not parse as expected", bad.len());
    }

    fn grid(t: &Table) -> Vec<Vec<&str>> {
        t.rows.iter().map(|r| r.iter().map(String::as_str).collect()).collect()
    }

    #[test]
    fn json_current_format() {
        let src = r#"{"v":1,"cols":2,"cells":["a","b","c","d"]}"#;
        let t = Table::parse(src);
        assert_eq!(grid(&t), vec![vec!["a", "b"], vec!["c", "d"]]);
        assert!(t.header);
        assert_eq!(t.encode(), src);
    }

    #[test]
    fn json_sorted_key_form_of_the_stress_vault_round_trips() {
        let src = r#"{"cells":["x","dato con \"comillas\" y \\ barra","","ñ ✓"],"cols":2,"v":1}"#;
        let t = Table::parse(src);
        assert_eq!(t.cell(0, 1), "dato con \"comillas\" y \\ barra");
        assert_eq!(t.cell(1, 0), "");
        assert_eq!(t.encode(), src);
    }

    #[test]
    fn json_ragged_cells_are_padded_like_the_old_app() {
        let t = Table::parse(r#"{"cols":3,"cells":["a","b","c","d"]}"#);
        assert_eq!(grid(&t), vec![vec!["a", "b", "c"], vec!["d", "", ""]]);
        // missing cols defaults to 2; non-strings are stringified; null is empty
        let t = Table::parse(r#"{"cells":[1,null,true,"x"]}"#);
        assert_eq!(grid(&t), vec![vec!["1", ""], vec!["true", "x"]]);
        // zero or negative cols are clamped to one column
        let t = Table::parse(r#"{"cols":0,"cells":["a","b"]}"#);
        assert_eq!(t.cols, 1);
        assert_eq!(t.row_count(), 2);
    }

    #[test]
    fn json_rows_variant_and_garbage() {
        let t = Table::parse(r#"{"rows":[["a","b"],["c"]]}"#);
        assert_eq!(grid(&t), vec![vec!["a", "b"], vec!["c", ""]]);
        // json without cells/rows falls back to a one-cell pipe table with the text
        let t = Table::parse(r#"{"x":1}"#);
        assert_eq!(t.cols, 1);
        assert!(matches!(t.style, Style::Pipe { .. }));
    }

    #[test]
    fn empty_text_is_a_fresh_json_table() {
        let t = Table::parse("  ");
        assert_eq!((t.cols, t.row_count()), (2, 2));
        assert_eq!(t.encode(), r#"{"v":1,"cols":2,"cells":["","","",""]}"#);
    }

    #[test]
    fn pipe_with_header_and_alignment() {
        let src = "| Name | Qty | Note |\n| :--- | ---: | :---: |\n| a | 1 | x |\n| b | 2 | y |";
        let t = Table::parse(src);
        assert!(t.header);
        assert_eq!(grid(&t)[0], vec!["Name", "Qty", "Note"]);
        assert_eq!(t.row_count(), 3);
        assert_eq!(t.aligns, vec![Align::Left, Align::Right, Align::Center]);
        assert_eq!(t.encode(), src);
    }

    #[test]
    fn pipe_without_separator_has_no_header() {
        let src = "| a | b |\n| c | d |";
        let t = Table::parse(src);
        assert!(!t.header);
        assert_eq!(grid(&t), vec![vec!["a", "b"], vec!["c", "d"]]);
        assert_eq!(t.encode(), src);
    }

    #[test]
    fn pipe_without_outer_pipes_and_tight_spacing() {
        let t = Table::parse("a | b\nc | d");
        assert_eq!(grid(&t), vec![vec!["a", "b"], vec!["c", "d"]]);
        assert_eq!(t.encode(), "a | b\nc | d");
        let tight = "|a|b|\n|---|---|\n|1|2|";
        let t = Table::parse(tight);
        assert!(t.header);
        assert_eq!(t.encode(), tight);
    }

    #[test]
    fn pipe_escaped_pipes_empty_cells_and_ragged_rows() {
        let src = "| a \\| b | | c |\n| --- | --- | --- |\n| 1 |\n| x | y | z | extra |";
        let t = Table::parse(src);
        assert_eq!(t.cols, 4);
        assert_eq!(t.cell(0, 0), "a | b");
        assert_eq!(t.cell(0, 1), "");
        assert_eq!(t.cell(0, 3), "");
        assert_eq!(grid(&t)[1], vec!["1", "", "", ""]);
        assert_eq!(t.cell(2, 3), "extra");
        // the pipe in a cell is written escaped again
        assert!(t.encode().lines().next().unwrap().starts_with("| a \\| b |"));
        assert_eq!(Table::parse(&t.encode()), t);
    }

    #[test]
    fn pipe_trailing_empty_cell_is_kept_and_blank_lines_ignored() {
        let t = Table::parse("| a | |\n\n| b | |\n");
        assert_eq!(grid(&t), vec![vec!["a", ""], vec!["b", ""]]);
        assert_eq!(t.encode(), "| a |  |\n| b |  |\n");
        assert_eq!(Table::parse(&t.encode()), t);
    }

    #[test]
    fn pipe_crlf_is_preserved() {
        let src = "| a | b |\r\n| --- | --- |\r\n| 1 | 2 |";
        assert_eq!(Table::parse(src).encode(), src);
    }

    #[test]
    fn plain_text_becomes_a_one_cell_table() {
        let t = Table::parse("just text");
        assert_eq!((t.cols, t.row_count()), (1, 1));
        assert_eq!(t.cell(0, 0), "just text");
    }

    #[test]
    fn structure_edits_keep_the_encoding() {
        let mut t = Table::parse("| a | b |\n| --- | --- |\n| 1 | 2 |");
        t.insert_row(2);
        assert!(t.set_cell(2, 0, "new"));
        assert!(!t.set_cell(2, 0, "new"));
        t.insert_col(1);
        assert_eq!(t.cols, 3);
        assert_eq!(t.aligns.len(), 3);
        assert_eq!(t.encode(), "| a |  | b |\n| --- | --- | --- |\n| 1 |  | 2 |\n| new |  |  |");
        assert!(t.remove_col(1));
        assert!(t.remove_row(1));
        assert_eq!(t.encode(), "| a | b |\n| --- | --- |\n| new |  |");

        let mut j = Table::parse(r#"{"v":1,"cols":2,"cells":["a","b"]}"#);
        j.insert_row(1);
        j.insert_col(2);
        assert_eq!(j.encode(), r#"{"v":1,"cols":3,"cells":["a","b","","","",""]}"#);
    }

    #[test]
    fn last_row_and_column_cannot_be_removed() {
        let mut t = Table::empty(1, 1);
        assert!(!t.remove_row(0));
        assert!(!t.remove_col(0));
        assert!(!t.remove_row(5));
    }

    #[test]
    fn untouched_text_is_not_reencoded_by_parse_alone() {
        // parse never mutates; encode of an unedited legacy table with odd spacing
        // may differ, which is why the editor only encodes after an edit.
        let odd = "|a|  b  |\n|--|--|\n|1|2|";
        let t = Table::parse(odd);
        assert_eq!(Table::parse(&t.encode()), t);
    }

    fn metrics() -> CellMetrics {
        CellMetrics { char_w: 8., pad_x: 10., pad_y: 6., line_h: 20., min_w: 60., max_w: 200. }
    }

    #[test]
    fn widths_follow_content_within_limits() {
        let t = Table::parse("| a | a much longer cell of text here and more and more and more |\n| bb | c |");
        let w = column_widths(&t, &metrics());
        assert_eq!(w[0], 60.);
        assert_eq!(w[1], 200.);
        let t = Table::parse("| 12345678901234 |");
        assert_eq!(column_widths(&t, &metrics())[0], 14. * 8. + 20.);
        // markers do not take width
        let t = Table::parse("| **ab** |");
        assert_eq!(column_widths(&t, &metrics())[0], 60.);
    }

    #[test]
    fn row_height_counts_wrapped_lines() {
        let m = metrics();
        let t = Table::parse("| short | x |\n| 0123456789012345678901234567890123456789 | y |");
        let w = column_widths(&t, &m);
        assert_eq!(row_height(&t, 0, &w, &m), 20. + 12.);
        // 40 chars at (200-20)/8 = 22 per line -> 2 lines
        assert_eq!(row_height(&t, 1, &w, &m), 40. + 12.);
        assert_eq!(cell_lines("a\nb\nc", 100., &m), 3);
    }

    #[test]
    fn wide_characters_count_double() {
        assert_eq!(text_units("ab"), 2.);
        assert_eq!(text_units("日本"), 4.);
    }

    #[test]
    fn quick_row_count_matches_the_parser() {
        for src in [
            r#"{"v":1,"cols":2,"cells":["a","b","c","d"]}"#,
            r#"{"cells":["a","b \" c","","x","y","z"],"cols":3,"v":1}"#,
            r#"{"v":1,"cols":3,"cells":["a","b","c","d"]}"#,
            "| a | b |\n| --- | --- |\n| 1 | 2 |",
            "a | b\n\nc | d\n",
        ] {
            assert_eq!(quick_row_count(src), Table::parse(src).row_count(), "{src}");
        }
    }

    #[test]
    fn a_pasted_grid_fills_cells_and_grows_the_table() {
        let mut t = Table::empty(2, 2);
        t.set_cell(0, 0, "a");
        let grid = grid_of("b\tc\n\"d\ne\"\tf\n").unwrap();
        assert_eq!(grid, [["b", "c"], ["d\ne", "f"]]);
        assert!(t.paste(1, 1, &grid));
        assert_eq!((t.row_count(), t.cols), (3, 3));
        assert_eq!((t.cell(0, 0), t.cell(1, 1), t.cell(2, 1), t.cell(2, 2)), ("a", "b", "d\ne", "f"));
        assert!(!t.paste(1, 1, &grid), "the same again changes nothing");
        // Text with no cells is typed as it is.
        assert_eq!(grid_of("una frase"), None);
        assert_eq!(grid_of("dos\nlíneas"), None);
        assert_eq!(grid_of("| x | y |\n|---|---|\n| 1 | 2 |").unwrap(), [["x", "y"], ["1", "2"]]);
    }
}
