//! Properties of the pages that are rows of a Notion database.
//!
//! Notion's "Markdown & CSV" export writes a row page as the title heading followed by one line per
//! property that has a value (empty ones are left out), in the order the page shows them, then a
//! blank line and the body:
//!
//! ```text
//! # Website redesign
//!
//! Status: Planning
//! Dates: May 10, 2024 → May 26, 2024
//! Checkbox: Yes
//! Tasks: Conduct website audit (../Tasks%20…/Conduct%20website%20audit%20….md), Write …
//!
//! ## About this project
//! ```
//!
//! Values are written as the CSV writes them: dates in the workspace's language ("May 10, 2024",
//! "10 de mayo de 2024", with a time and as a range "A → B"), checkboxes as Yes/No (Sí/No),
//! multiple values joined by ", ", relations as `Title (relative/path.md)`, files as paths.
//!
//! [`take_block`] cuts that block off the body (only right after the title, only lines that look
//! like properties); [`Schema`] gives each column a page-property type from the database's CSV (or,
//! without one, from the values of the sibling pages) and the same options to every row page.

use folio_i18n::tr;
use folio_core::database::{PropType, value::{days_from_civil, parse_num}};
use serde_json::{Map, Value};

use crate::Tally;

const DAY_MS: i64 = 86_400_000;

/// Names of Notion's person-like columns (people, "Created by"…): their values are names, kept as text.
const PEOPLE: &[&str] = &[
    "assign", "assignee", "assignees", "assigned to", "owner", "owners", "person", "people", "dri", "reviewer", "reviewers", "created by",
    "last edited by", "asignado", "asignada", "asignado a", "asignados", "responsable", "responsables", "persona", "personas", "propietario",
    "propietaria", "revisor", "revisora", "creado por", "creada por", "editado por", "última edición por", "editado por última vez por",
];

/// Names of Notion's status column (its default name in English and Spanish).
const STATUS: &[&str] = &["status", "estado"];

pub(crate) fn is_people(name: &str) -> bool {
    PEOPLE.contains(&name.trim().to_lowercase().as_str())
}

pub(crate) fn is_status(name: &str) -> bool {
    STATUS.contains(&name.trim().to_lowercase().as_str())
}

/// Yes/No in the languages Notion exports.
pub(crate) fn yes_no(s: &str) -> Option<bool> {
    match s.trim().to_lowercase().as_str() {
        "yes" | "sí" | "si" | "true" | "verdadero" => Some(true),
        "no" | "false" | "falso" => Some(false),
        _ => None,
    }
}

fn split_multi(s: &str) -> Vec<String> {
    s.split(", ").map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect()
}

/// A path as Notion writes it in a value (percent-encoded, no spaces).
pub(crate) fn looks_like_path(p: &str) -> bool {
    !p.is_empty() && !p.contains(char::is_whitespace) && (p.contains('/') || p.contains("%20")) && !p.starts_with("http://") && !p.starts_with("https://")
}

/// The path of a page or a database of the export (`.md` or, in the HTML one, `.html`).
pub(crate) fn page_path(p: &str) -> bool {
    p.ends_with(".md") || p.ends_with(".csv") || (p.ends_with(".html") && crate::notion_html::is_page(&crate::names::decode_percent(p.rsplit('/').next().unwrap_or(p))))
}

/// The types of the properties by their name in lowercase, where the export says them (the HTML one).
pub(crate) type Types = std::collections::HashMap<String, &'static str>;

/// The type of a page property for one of Notion's. `None`: whatever its values look like.
pub(crate) fn type_of(notion: &str) -> Option<&'static str> {
    Some(match notion {
        "text" | "rich_text" | "email" | "phone_number" => "text",
        "person" | "people" | "created_by" | "last_edited_by" => "people",
        "select" => "select",
        "status" => "status",
        "multi_select" => "multi_select",
        "number" => "number",
        "date" | "created_time" | "last_edited_time" => "date",
        "checkbox" => "checkbox",
        "url" => "url",
        _ => return None,
    })
}

/// Words, whatever they look like.
pub(crate) fn wordy(ty: &str) -> bool {
    matches!(ty, "text" | "people" | "select" | "status" | "multi_select")
}

/// `Title (path.md), Other (path.md)` → (`Title, Other`, true): the links Notion appends to the
/// titles of a relation. Values without them come back unchanged.
pub(crate) fn strip_links(v: &str) -> (String, bool) {
    let mut out = String::with_capacity(v.len());
    let mut rest = v;
    let mut found = false;
    while let Some(i) = rest.find(" (") {
        let after = &rest[i + 2..];
        match after.find(')') {
            Some(j) if !after[..j].contains(char::is_whitespace) && page_path(&after[..j]) => {
                out.push_str(&rest[..i]);
                rest = &after[j + 1..];
                found = true;
            }
            _ => {
                out.push_str(&rest[..i + 2]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    (out, found)
}

/// A "Files & media" value: every comma-separated item is a path to a file.
fn files_value(v: &str) -> Option<Vec<String>> {
    let items: Vec<&str> = v.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    if items.is_empty() || !items.iter().all(|p| looks_like_path(p) && crate::names::split_ext(p.rsplit('/').next().unwrap_or(p)).1.len() > 1) {
        return None;
    }
    Some(items.iter().map(|p| crate::names::decode_percent(p.rsplit('/').next().unwrap_or(p))).collect())
}

/// `12/03/2024`, `03/12/2024` or `2024/03/12` (Notion's other date formats) as `YYYY-MM-DD`.
/// `dmy`: read `a/b/yyyy` as day/month (else month/day) when both could be a month.
pub(crate) fn slash_date(s: &str, dmy: bool) -> Option<String> {
    let s = s.split('→').next()?.trim();
    let date = s.split_whitespace().next()?;
    let parts: Vec<&str> = date.split('/').collect();
    let [a, b, c] = parts.as_slice() else { return None };
    let num = |x: &str| x.parse::<i64>().ok().filter(|_| x.chars().all(|c| c.is_ascii_digit()));
    let (y, m, d) = if a.len() == 4 {
        (num(a)?, num(b)?, num(c)?)
    } else if c.len() == 4 {
        let (a, b) = (num(a)?, num(b)?);
        if a > 12 || (dmy && b <= 12) { (num(c)?, b, a) } else { (num(c)?, a, b) }
    } else {
        return None;
    };
    ((1..=12).contains(&m) && (1..=31).contains(&d) && (1000..=9999).contains(&y)).then(|| format!("{y:04}-{m:02}-{d:02}"))
}

/// A Notion date ("May 10, 2024", "10 de mayo de 2024 15:30", ISO, a slash format, a range) as
/// (`YYYY-MM-DD`, had a time, was a range).
fn date_of(s: &str, dmy: bool) -> Option<(String, bool, bool)> {
    let range = s.contains('→');
    let iso = folio_core::database::parse_human_date(s).or_else(|| slash_date(s, dmy))?;
    let start = s.split('→').next().unwrap_or("").trim();
    let timed = iso.contains('T') || (slash_date(s, dmy).is_some() && start.split_whitespace().count() > 1);
    Some((iso[..10].to_string(), timed, range))
}

pub(crate) fn ms_of(iso_day: &str) -> Option<i64> {
    let y: i64 = iso_day.get(0..4)?.parse().ok()?;
    let m: i64 = iso_day.get(5..7)?.parse().ok()?;
    let d: i64 = iso_day.get(8..10)?.parse().ok()?;
    // Noon UTC: the same calendar day wherever the notebook is opened (UTC-12 … UTC+11).
    Some(days_from_civil(y, m, d) * DAY_MS + DAY_MS / 2)
}

// ------------------------------------------------------------------ the block

/// A `Key: value` line as an ordinary page could not easily mean it: a short key that is not
/// Markdown (heading, list, quote, table, link, emphasis…).
fn free_line(line: &str) -> Option<(String, String)> {
    let (k, v) = line.split_once(": ")?;
    let v = v.trim();
    if k.is_empty() || k != k.trim() || k.chars().count() > 50 || v.is_empty() {
        return None;
    }
    let first = k.chars().next()?;
    if "#-*+>|[!<`_~=\\".contains(first) || k.contains("](") || k.contains('`') || k.contains("**") || k.contains(['?', '¿', '!', '¡']) {
        return None;
    }
    let digits: String = k.chars().take_while(char::is_ascii_digit).collect();
    if !digits.is_empty() && k[digits.len()..].starts_with(['.', ')']) {
        return None;
    }
    Some((k.to_string(), v.to_string()))
}

/// A line of a known column: `Name: value` (or `Name:` with nothing).
fn column_line(line: &str, header: &[String]) -> Option<(String, String)> {
    let mut names: Vec<&String> = header.iter().skip(1).filter(|h| !h.trim().is_empty()).collect();
    names.sort_by_key(|h| std::cmp::Reverse(h.len()));
    for h in names {
        let Some(head) = line.get(..h.len()) else { continue };
        if head.eq_ignore_ascii_case(h) && line[h.len()..].starts_with(':') {
            return Some((h.clone(), line[h.len() + 1..].trim().to_string()));
        }
    }
    None
}

/// Does a lone `Key: value` line carry something only a property would (a date, a checkbox, a
/// number, a web address, a relation)?
fn typed(key: &str, v: &str) -> bool {
    is_status(key)
        || yes_no(v).is_some()
        || parse_num(v).is_some()
        || date_of(v, true).is_some()
        || ((v.starts_with("http://") || v.starts_with("https://")) && !v.contains(' '))
        || strip_links(v).1
}

/// Split the property block off a Notion page body: the title heading, blank lines, then
/// contiguous `Name: value` lines up to a blank line or the end. Returns the properties (in
/// order) and the body without them (the heading kept). `header`: the database's CSV header
/// (first column = title), when the page is one of its rows; every line must then name one of its
/// columns (a line that does not continues the previous value). Without it, the block needs two
/// lines or a value only a property would have, so an ordinary first paragraph stays.
pub(crate) fn take_block(body: &str, header: Option<&[String]>) -> Option<(Vec<(String, String)>, String)> {
    let mut lines = body.split_inclusive('\n').peekable();
    let mut off = 0;
    // Leading blank lines, then the title.
    loop {
        let l = lines.next()?;
        off += l.len();
        let t = l.trim_end_matches(['\r', '\n']);
        if t.trim().is_empty() {
            continue;
        }
        if !t.starts_with("# ") {
            return None;
        }
        break;
    }
    let title_end = off;
    while let Some(l) = lines.peek() {
        if !l.trim().is_empty() {
            break;
        }
        off += l.len();
        lines.next();
    }
    let mut props: Vec<(String, String)> = Vec::new();
    for l in lines {
        let t = l.trim_end_matches(['\r', '\n']);
        if t.trim().is_empty() {
            break;
        }
        let kv = match header {
            Some(h) => column_line(t, h),
            None => free_line(t),
        };
        match (kv, header, props.last_mut()) {
            (Some(kv), _, _) => props.push(kv),
            (None, Some(_), Some(last)) => {
                last.1.push('\n');
                last.1.push_str(t.trim());
            }
            _ => return None,
        }
        off += l.len();
    }
    if props.is_empty() {
        return None;
    }
    if header.is_none() && props.len() < 2 && !typed(&props[0].0, &props[0].1) {
        return None;
    }
    let rest = body[off..].trim_start_matches(['\r', '\n']);
    let mut out = body[..title_end].trim_end().to_string();
    out.push_str("\n\n");
    out.push_str(rest);
    Some((props, out))
}

// ------------------------------------------------------------------ the schema

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Plain,
    Relation,
    People,
    Files,
}

#[derive(Debug)]
struct Col {
    name: String,
    ty: &'static str,
    options: Vec<String>,
    kind: Kind,
    dmy: bool,
}

/// The page properties of one database's rows.
#[derive(Debug)]
pub(crate) struct Schema {
    /// In the order the pages show them.
    cols: Vec<Col>,
    id_prefix: String,
}

impl Schema {
    /// `header` and `rows` as in the CSV (first column = the title, left out); `order`: the
    /// property names as the row pages list them (the page order wins over the CSV's, which can
    /// be alphabetical; columns no page lists follow in the CSV's order). `id_prefix` makes the
    /// property ids, the same for every row of the database.
    pub(crate) fn build(header: &[String], rows: &[Vec<String>], order: &[String], id_prefix: &str, types: &Types) -> Schema {
        let n = header.len();
        let column = |c: usize| -> Vec<String> { rows.iter().filter_map(|r| r.get(c)).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect() };
        // Clean what the type deduction cannot read: relation links, file paths, slash dates.
        let mut kinds = vec![Kind::Plain; n];
        let mut dmys = vec![true; n];
        let mut clean_rows: Vec<Vec<String>> = rows.iter().map(|r| r.iter().map(|s| s.trim().to_string()).collect()).collect();
        for c in 1..n {
            let vals = column(c);
            let name = header[c].trim();
            if vals.iter().any(|v| strip_links(v).1) {
                kinds[c] = Kind::Relation;
            } else if !vals.is_empty() && vals.iter().all(|v| files_value(v).is_some()) {
                kinds[c] = Kind::Files;
            } else if types.get(&name.to_lowercase()).map_or_else(|| is_people(name), |t| *t == "people") {
                kinds[c] = Kind::People;
            }
            dmys[c] = crate::notion_rows::day_first(vals.iter().map(String::as_str));
            for r in clean_rows.iter_mut() {
                if let Some(cell) = r.get_mut(c) {
                    if kinds[c] == Kind::Plain
                        && !types.get(&name.to_lowercase()).is_some_and(|t| wordy(t))
                        && let Some(iso) = slash_date(cell, dmys[c])
                    {
                        *cell = iso;
                    }
                }
            }
        }
        let db = folio_core::database::Database::from_records(header, &clean_rows);
        let mut cols: Vec<Col> = Vec::new();
        for c in 1..n.min(db.properties.len()) {
            let name = header[c].trim().to_string();
            if name.is_empty() {
                continue;
            }
            let p = &db.properties[c];
            let vals = column(c);
            // What the export says; of a date or a number, only when its values read as one.
            let told = types.get(&name.to_lowercase()).copied().filter(|t| kinds[c] == Kind::Plain && (wordy(t) || vals.is_empty()));
            let (ty, mut options): (&'static str, Vec<String>) = match (kinds[c], p.ty) {
                _ if let Some(t) = told => (t, Vec::new()),
                (Kind::Plain, PropType::Number) => ("number", Vec::new()),
                (Kind::Plain, PropType::Date) => ("date", Vec::new()),
                (Kind::Plain, PropType::Checkbox) => ("checkbox", Vec::new()),
                (Kind::Plain, PropType::Url) => ("url", Vec::new()),
                (Kind::Plain, PropType::MultiSelect) => ("multi_select", p.options.clone()),
                (Kind::Plain, PropType::Select) => (if is_status(&name) { "status" } else { "select" }, p.options.clone()),
                // A status column whose values are all different (or a single row) is still a status.
                (Kind::Plain, PropType::Text) if is_status(&name) && !vals.is_empty() && vals.iter().all(|v| v.chars().count() <= 40 && !v.contains(", ")) => {
                    ("status", Vec::new())
                }
                _ => ("text", Vec::new()),
            };
            if ty == "status" || told.is_some_and(|t| t == "select") {
                for v in &vals {
                    if !options.contains(v) {
                        options.push(v.clone());
                    }
                }
            }
            if told == Some("multi_select") {
                for v in vals.iter().flat_map(|v| split_multi(v)) {
                    if !options.contains(&v) {
                        options.push(v);
                    }
                }
            }
            cols.push(Col { name, ty, options, kind: kinds[c], dmy: dmys[c] });
        }
        // The pages' order first.
        let mut sorted: Vec<Col> = Vec::with_capacity(cols.len());
        for name in order {
            if let Some(i) = cols.iter().position(|c| c.name.eq_ignore_ascii_case(name)) {
                sorted.push(cols.remove(i));
            }
        }
        sorted.extend(cols);
        Schema { cols: sorted, id_prefix: id_prefix.to_string() }
    }

    /// Options also hold the values the pages have (a CSV of a filtered view can miss some).
    pub(crate) fn add_values(&mut self, props: &[(String, String)]) {
        for (k, v) in props {
            let Some(c) = self.cols.iter_mut().find(|c| c.name.eq_ignore_ascii_case(k)) else { continue };
            let vals = match c.ty {
                "select" | "status" => vec![v.trim().to_string()],
                "multi_select" => split_multi(v),
                _ => continue,
            };
            for v in vals.into_iter().filter(|v| !v.is_empty()) {
                if !c.options.contains(&v) {
                    c.options.push(v);
                }
            }
        }
    }

    /// The page's `properties` (every column, empty ones without a value). `page` names the page
    /// in the import report's notes.
    pub(crate) fn properties(&self, props: &[(String, String)], page: &str, notes: &mut Tally) -> Value {
        let mut out = Vec::with_capacity(self.cols.len());
        for (i, c) in self.cols.iter().enumerate() {
            let raw = props.iter().find(|(k, _)| k.eq_ignore_ascii_case(&c.name)).map(|(_, v)| v.trim()).filter(|v| !v.is_empty());
            let mut o = Map::new();
            o.insert("id".into(), Value::String(format!("{}{}", self.id_prefix, i + 1)));
            o.insert("name".into(), Value::String(c.name.clone()));
            o.insert("type".into(), Value::String(c.ty.into()));
            let value = raw.and_then(|v| self.value(c, v, page, notes));
            if let Some(v) = value {
                o.insert("value".into(), v);
            }
            if !c.options.is_empty() {
                o.insert("options".into(), Value::Array(c.options.iter().cloned().map(Value::String).collect()));
            }
            out.push(Value::Object(o));
        }
        Value::Array(out)
    }

    fn value(&self, c: &Col, v: &str, page: &str, notes: &mut Tally) -> Option<Value> {
        match c.kind {
            Kind::Relation => {
                notes.add(&tr!("store-import-note-notion-relations"), Some(&c.name));
                return Some(Value::String(strip_links(v).0));
            }
            Kind::Files => {
                notes.add(&tr!("store-import-note-notion-files"), Some(&c.name));
                return Some(Value::String(files_value(v).map(|f| f.join(", ")).unwrap_or_else(|| v.to_string())));
            }
            Kind::People => {
                notes.add(&tr!("store-import-note-notion-people"), Some(&c.name));
                return Some(Value::String(v.to_string()));
            }
            Kind::Plain => {}
        }
        Some(match c.ty {
            // Notion only writes numbers there: anything else is left empty.
            "number" => folio_core::database::value::num_value(parse_num(v)?),
            "checkbox" => Value::Bool(yes_no(v) == Some(true)),
            "date" => {
                let (day, timed, _) = date_of(v, c.dmy)?;
                if timed {
                    notes.add(&tr!("store-import-note-notion-date-time"), Some(page));
                }
                Value::from(ms_of(&day)?)
            }
            "multi_select" => Value::Array(split_multi(v).into_iter().map(Value::String).collect()),
            _ => Value::String(v.to_string()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn links_and_dates() {
        assert_eq!(strip_links("Website redesign (../Projects%2058b8/Website%20redesign%20bb93.md)"), ("Website redesign".into(), true));
        assert_eq!(strip_links("A (A%20x.md), B (B%20y.md)").0, "A, B");
        assert_eq!(strip_links("Pan (integral)"), ("Pan (integral)".into(), false));
        assert_eq!(slash_date("12/03/2024", true).as_deref(), Some("2024-03-12"));
        assert_eq!(slash_date("12/03/2024", false).as_deref(), Some("2024-12-03"));
        assert_eq!(slash_date("03/25/2024", true).as_deref(), Some("2024-03-25"));
        assert_eq!(slash_date("2024/03/12", true).as_deref(), Some("2024-03-12"));
        assert_eq!(date_of("May 10, 2024 → May 26, 2024", true), Some(("2024-05-10".into(), false, true)));
        assert_eq!(date_of("12 de marzo de 2024 15:30", true), Some(("2024-03-12".into(), true, false)));
        assert_eq!(date_of("September 17, 2024 1:52 PM", true), Some(("2024-09-17".into(), true, false)));
        assert_eq!(ms_of("1970-01-02"), Some(DAY_MS + DAY_MS / 2));
    }

    #[test]
    fn block_needs_the_title_and_property_lines() {
        let h = s(&["Name", "Status", "Due"]);
        let (p, body) = take_block("# T\n\nStatus: Done\nDue: May 2, 2023\n\nBody: text\n", Some(&h)).unwrap();
        assert_eq!(p, vec![("Status".into(), "Done".into()), ("Due".into(), "May 2, 2023".into())]);
        assert_eq!(body, "# T\n\nBody: text\n");
        // A line that is not a column ends nothing: it continues the previous value.
        let (p, _) = take_block("# T\n\nStatus: Done\nmore\n", Some(&h)).unwrap();
        assert_eq!(p[0].1, "Done\nmore");
        assert!(take_block("# T\n\nNota: algo\n", Some(&h)).is_none());
        // Without a CSV: one plain text line is a paragraph, two lines or a typed value are properties.
        assert!(take_block("# T\n\nNota: compra pan y leche\n\nMás.\n", None).is_none());
        assert!(take_block("# T\n\nNota: compra\ny más\n", None).is_none());
        assert!(take_block("# T\n\n- Lista: no\n- Otra: no\n", None).is_none());
        assert!(take_block("Sin título\n\nA: b\nC: d\n", None).is_none());
        assert_eq!(take_block("# T\n\nFecha: 12 de marzo de 2024\n", None).unwrap().0.len(), 1);
        assert_eq!(take_block("# T\r\n\r\nA: b\r\nC: d\r\n\r\nx", None).unwrap().1, "# T\n\nx");
    }

    #[test]
    fn schema_types_and_options() {
        let header = s(&["Task name", "Status", "Assignee", "Due", "Tags", "Project", "Done", "Delay", "Files & media", "Web"]);
        let rows = vec![
            s(&["A", "Not Started", "Nate", "May 2, 2023", "Improvement, Marketing", "Camp (P/Camp%20x.md)", "No", "3", "P/a.png", "https://a.es"]),
            s(&["B", "Done", "Nate", "April 13, 2024", "Marketing", "", "Yes", "", "", ""]),
            s(&["C", "Done", "Sohrab", "", "Branding", "Camp (P/Camp%20x.md)", "No", "2", "", ""]),
        ];
        let sc = Schema::build(&header, &rows, &s(&["Assignee", "Status"]), "n", &Types::new());
        let tys: Vec<(&str, &str)> = sc.cols.iter().map(|c| (c.name.as_str(), c.ty)).collect();
        assert_eq!(
            tys,
            [
                ("Assignee", "text"),
                ("Status", "status"),
                ("Due", "date"),
                ("Tags", "multi_select"),
                ("Project", "text"),
                ("Done", "checkbox"),
                ("Delay", "number"),
                ("Files & media", "text"),
                ("Web", "url"),
            ]
        );
        assert_eq!(sc.cols[1].options, ["Not Started", "Done"]);
        assert_eq!(sc.cols[3].options, ["Improvement", "Marketing", "Branding"]);
        let mut notes = Tally::default();
        let v = sc.properties(&[("Project".into(), "Camp (../P/Camp%20x.md)".into()), ("Delay".into(), "3".into())], "A", &mut notes);
        assert_eq!(v[4]["value"], "Camp");
        assert_eq!(v[6]["value"], 3);
        assert!(v[2].get("value").is_none());
        assert!(notes.lines().iter().any(|l| l.contains("Relaciones")));
    }
}
