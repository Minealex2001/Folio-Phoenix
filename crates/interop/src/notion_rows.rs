//! The rows of a Notion database: what its CSV says that a column type cannot (the end of a date, a currency),
//! which page each row is, and what a relation or a files cell points at.
//!
//! [`Edits`] is worked out once for a database and applied both to its CSV and to the property lines of its row
//! pages, so the table and the pages keep saying the same.

use std::collections::HashMap;

use folio_core::database::parse_human_date;
use folio_core::database::value::{When, num_value, parse_num};
use folio_i18n::tr;

use crate::Tally;
use crate::notion_props::{looks_like_path, slash_date, strip_links};

const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

/// `YYYY-MM-DD` and the time written after a date.
fn at(day: &str, time: &str) -> Option<String> {
    if time.trim().is_empty() {
        return Some(day.to_string());
    }
    let month: usize = day.get(5..7)?.parse().ok()?;
    parse_human_date(&format!("{} {}, {} {}", MONTHS.get(month.checked_sub(1)?)?, day.get(8..10)?, day.get(0..4)?, time.trim()))
}

/// One date in any of Notion's formats (a time zone after it, «(GMT+2)», is left out) as `YYYY-MM-DD[THH:MM]`.
fn one_date(s: &str, dmy: bool) -> Option<String> {
    let s = s.trim();
    let s = if s.ends_with(')') { s[..s.rfind(" (")?].trim() } else { s };
    parse_human_date(s).or_else(|| {
        let (date, time) = s.split_once(char::is_whitespace).unwrap_or((s, ""));
        at(&slash_date(date, dmy)?, time)
    })
}

/// A date or a range: its start and its end. The end of a range within a day may be only a time.
fn dates(s: &str, dmy: bool) -> Option<(String, Option<String>)> {
    let Some((a, b)) = s.split_once('→') else { return Some((one_date(s, dmy)?, None)) };
    let start = one_date(a, dmy)?;
    let end = one_date(b, dmy).or_else(|| at(&start[..10], b.split(" (").next()?))?;
    Some((start, Some(end)))
}

/// Whether `a/b/yyyy` dates are day/month: they are unless a second number is over 12 and no first one is.
pub(crate) fn day_first<'a>(vals: impl Iterator<Item = &'a str>) -> bool {
    let (mut first, mut second) = (false, false);
    for v in vals {
        let Some(d) = v.split('→').next().and_then(|d| d.split_whitespace().next()) else { continue };
        let p: Vec<&str> = d.split('/').collect();
        if let [a, b, y] = p.as_slice()
            && y.len() == 4
            && let (Ok(a), Ok(b)) = (a.parse::<i64>(), b.parse::<i64>())
        {
            first |= a > 12;
            second |= b > 12;
        }
    }
    !second || first
}

/// Digits with thousands separators as a plain number: `1,200.50`, and `1.200,50`.
fn grouped(s: &str) -> Option<f64> {
    let (sign, digits) = match s.strip_prefix('-') {
        Some(r) => (-1., r.trim()),
        None => (1., s),
    };
    if !digits.starts_with(|c: char| c.is_ascii_digit()) || !digits.chars().all(|c| c.is_ascii_digit() || c == ',' || c == '.') {
        return None;
    }
    let read = |thousands: char, point: char| -> Option<f64> {
        let (whole, dec) = digits.split_once(point).unwrap_or((digits, ""));
        let mut groups = whole.split(thousands);
        let head = groups.next()?;
        let mut rest = groups.peekable();
        if (rest.peek().is_some() && head.len() > 3) || !rest.all(|g| g.len() == 3) || dec.contains([',', '.']) {
            return None;
        }
        let n: String = whole.chars().filter(char::is_ascii_digit).collect();
        parse_num(&if dec.is_empty() { n } else { format!("{n}.{dec}") })
    };
    // «1.200,50»: only with exactly two decimals after a comma, which no English number has.
    let n = read(',', '.').or_else(|| (digits.rsplit(',').next()?.len() == 2).then(|| read('.', ',')).flatten())?;
    Some(sign * n)
}

/// A number with its unit: `$1,200.50`, `€3`, `1,200`, `50%`, `CHF 12`.
fn amount(s: &str) -> Option<(f64, String)> {
    let s = s.trim();
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", s),
    };
    let is_digit = |c: char| c.is_ascii_digit();
    let (a, b) = (s.find(is_digit)?, s.rfind(is_digit)? + 1);
    let (before, after) = (s[..a].trim(), s[b..].trim());
    let (neg, before) = if before.ends_with('-') { ("-", before[..before.len() - 1].trim()) } else { (neg, before) };
    let unit = match (before, after) {
        ("", u) | (u, "") => u,
        _ => return None,
    };
    let money = |u: &str| u.chars().any(|c| "$€£¥₹₽₩₺₪₱₫฿₴₦₡".contains(c)) && u.chars().count() <= 4;
    let code = ["CHF", "kr", "DKK", "NOK", "SEK", "zł", "Kč", "Ft", "RM", "Rp", "lei", "NT", "R"].contains(&unit);
    if !(unit.is_empty() || unit == "%" || money(unit) || code) {
        return None;
    }
    Some((grouped(&format!("{neg}{}", &s[a..b]))?, unit.to_string()))
}

/// From when to when, as Folio writes it.
fn together(a: String, b: Option<String>) -> String {
    match b {
        Some(b) => When::parse(&format!("{a}/{b}")).map(When::iso).unwrap_or(a),
        None => a,
    }
}

enum What {
    /// Dates in one format; with ranges, the name of the property their ends go to (none: they stay together).
    Date { dmy: bool, end: Option<String> },
    /// Numbers without their unit, which goes to the property's name, if it has no other place.
    Number { name: String, unit: String },
}

struct Edit {
    name: String,
    what: What,
}

/// What changes in the columns of one database.
#[derive(Default)]
pub(crate) struct Edits(Vec<Edit>);

impl Edits {
    /// From the CSV (the first column, the title, is left alone). `alone`: they are not of a table but of loose pages,
    /// whose dates have no end and whose numbers no unit.
    pub(crate) fn of(alone: bool, header: &[String], rows: &[Vec<String>], types: &crate::notion_props::Types, notes: &mut Tally) -> Edits {
        let mut out = Vec::new();
        for (c, name) in header.iter().enumerate().skip(1) {
            let name = name.trim();
            let vals: Vec<&str> = rows.iter().filter_map(|r| r.get(c)).map(|v| v.trim()).filter(|v| !v.is_empty()).collect();
            if types.get(&name.to_lowercase()).is_some_and(|t| crate::notion_props::wordy(t)) {
                continue;
            }
            if name.is_empty() || vals.is_empty() || vals.iter().all(|v| parse_num(v).is_some()) {
                continue;
            }
            let dmy = day_first(vals.iter().copied());
            if let Some(d) = vals.iter().map(|v| dates(v, dmy)).collect::<Option<Vec<_>>>() {
                let end = (alone && d.iter().any(|d| d.1.is_some())).then(|| {
                    notes.add(&tr!("store-import-note-notion-date-range"), Some(name));
                    tr!("store-import-notion-date-end", name = name)
                });
                out.push(Edit { name: name.into(), what: What::Date { dmy, end } });
            } else if let Some(n) = vals.iter().map(|v| amount(v)).collect::<Option<Vec<_>>>() {
                // (a zero may come without the unit)
                let unit = n.iter().map(|x| x.1.as_str()).find(|u| !u.is_empty()).unwrap_or("");
                if n.iter().any(|(x, u)| u != unit && *x != 0.) {
                    continue;
                }
                let named = if !alone || unit.is_empty() || name.contains(unit) { name.to_string() } else { format!("{name} ({unit})") };
                if named != name {
                    notes.add(&tr!("store-import-note-notion-units"), Some(name));
                }
                out.push(Edit { name: name.into(), what: What::Number { name: named, unit: unit.into() } });
            }
        }
        Edits(out)
    }

    /// The property lines of a row page.
    pub(crate) fn props(&self, props: &mut Vec<(String, String)>) {
        for e in &self.0 {
            let Some(i) = props.iter().position(|(k, _)| k.eq_ignore_ascii_case(&e.name)) else { continue };
            match &e.what {
                What::Date { dmy, end } => {
                    let Some((a, b)) = dates(&props[i].1, *dmy) else { continue };
                    match (end, b) {
                        (Some(end), Some(b)) => {
                            props[i].1 = a;
                            props.insert(i + 1, (end.clone(), b));
                        }
                        (_, b) => props[i].1 = together(a, b),
                    }
                }
                What::Number { name, .. } => {
                    props[i].0 = name.clone();
                    if let Some((n, _)) = amount(&props[i].1) {
                        props[i].1 = num_value(n).to_string();
                    }
                }
            }
        }
    }

    /// The CSV itself: header and rows.
    pub(crate) fn table(&self, header: &mut Vec<String>, rows: &mut [Vec<String>]) {
        for e in &self.0 {
            let Some(c) = header.iter().skip(1).position(|h| h.trim() == e.name).map(|c| c + 1) else { continue };
            match &e.what {
                What::Date { dmy, end } => {
                    for r in rows.iter_mut() {
                        r.resize(r.len().max(header.len()), String::new());
                        let d = dates(&r[c], *dmy);
                        let (a, b) = d.map_or((r[c].clone(), None), |(a, b)| (a, b));
                        if end.is_some() {
                            r[c] = a;
                            r.insert(c + 1, b.unwrap_or_default());
                        } else {
                            r[c] = together(a, b);
                        }
                    }
                    if let Some(end) = end {
                        header.insert(c + 1, end.clone());
                    }
                }
                What::Number { name, .. } => {
                    header[c] = name.clone();
                    for r in rows.iter_mut() {
                        if let Some(v) = r.get_mut(c)
                            && let Some((n, _)) = amount(v)
                        {
                            *v = num_value(n).to_string();
                        }
                    }
                }
            }
        }
    }

    /// What the numbers of each column are of.
    pub(crate) fn units(&self) -> Vec<(String, String)> {
        self.0.iter().filter_map(|e| if let What::Number { unit, .. } = &e.what { Some((e.name.clone(), unit.clone())) } else { None }).filter(|u| !u.1.is_empty()).collect()
    }
}

/// A row page as the matching sees it: where it is, its title and its property lines.
pub(crate) struct RowPage<'a> {
    pub ix: usize,
    pub title: &'a str,
    pub props: Option<&'a Vec<(String, String)>>,
}

/// The page of each row of a CSV: the one with its title and, among several of the same title, the one whose
/// properties say what the row says. A page is of one row only.
pub(crate) fn pages_of_rows(header: &[String], rows: &[Vec<String>], pages: &[RowPage]) -> Vec<Option<usize>> {
    let mut by_title: HashMap<String, Vec<&RowPage>> = HashMap::new();
    for p in pages {
        by_title.entry(p.title.trim().to_lowercase()).or_default().push(p);
    }
    let score = |row: &[String], p: &RowPage| -> i64 {
        let Some(props) = p.props else { return 0 };
        header
            .iter()
            .enumerate()
            .skip(1)
            .map(|(c, h)| {
                let cell = row.get(c).map(|v| strip_links(v.trim()).0).unwrap_or_default();
                let page = props.iter().find(|(k, _)| k.eq_ignore_ascii_case(h.trim())).map(|(_, v)| strip_links(v.trim()).0).unwrap_or_default();
                if cell == page { i64::from(!cell.is_empty()) } else { -1 }
            })
            .sum()
    };
    rows.iter()
        .map(|row| {
            let title = row.first().map(|t| t.trim().to_lowercase()).unwrap_or_default();
            // Notion calls a page without a title «Untitled».
            let title = if title.is_empty() { ["untitled", "sin título"].into_iter().find(|t| by_title.contains_key(*t))?.to_string() } else { title };
            let left = by_title.get_mut(&title)?;
            let best = (0..left.len()).max_by_key(|&i| (if left.len() > 1 { score(row, left[i]) } else { 0 }, std::cmp::Reverse(i)))?;
            Some(left.remove(best).ix)
        })
        .collect()
}

/// The items of a relation cell, `Title (path.md), Other (path.md)`: each title with its path.
pub(crate) fn relation_items(v: &str) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    let mut rest = v;
    let mut from = 0;
    while let Some(i) = rest[from..].find(" (").map(|i| i + from) {
        let after = &rest[i + 2..];
        match after.find(')') {
            Some(j) if !after[..j].contains(char::is_whitespace) && crate::notion_props::page_path(&after[..j]) => {
                out.push((rest[..i].trim_start_matches(',').trim().to_string(), Some(after[..j].to_string())));
                rest = &after[j + 1..];
                from = 0;
            }
            _ => from = i + 2,
        }
    }
    let rest = rest.trim_start_matches(',').trim();
    if !rest.is_empty() {
        out.push((rest.to_string(), None));
    }
    out
}

/// The items of a files cell (paths in the export, or web addresses); `None` when it is something else.
pub(crate) fn file_items(v: &str) -> Option<Vec<&str>> {
    let items: Vec<&str> = v.split(", ").map(str::trim).filter(|s| !s.is_empty()).collect();
    let web = |p: &str| (p.starts_with("https://") || p.starts_with("http://")) && !p.contains(char::is_whitespace);
    let file = |p: &str| looks_like_path(p) && !crate::notion_props::page_path(p) && crate::names::split_ext(p.rsplit('/').next().unwrap_or(p)).1.len() > 1;
    (items.iter().any(|p| file(p)) && items.iter().all(|p| file(p) || web(p))).then_some(items)
}

/// The Notion page a web address is of (`https://www.notion.so/space/Title-<id>?v=…`): its id.
pub(crate) fn page_in_url(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let (host, path) = rest.split_once('/')?;
    let host = host.to_ascii_lowercase();
    if !["notion.so", "notion.com", "notion.site"].iter().any(|h| host == *h || host.ends_with(&format!(".{h}"))) {
        return None;
    }
    let path = path.split('#').next()?;
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let id = |s: &str| -> Option<String> {
        let hex: String = s.chars().filter(|c| *c != '-').collect();
        let id = hex.get(hex.len().checked_sub(32)?..)?.to_ascii_lowercase();
        crate::notion_spaces::is_bare_id(&id).then_some(id)
    };
    // `p=`: a row opened over its database.
    query.split('&').find_map(|q| q.strip_prefix("p=")).and_then(id).or_else(|| id(path.trim_end_matches('/').rsplit('/').next()?))
}

/// A video or a song that Notion showed inside the page and exports as a bare link.
pub(crate) fn plays_inside(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split('/').next().unwrap_or("").trim_start_matches("www.");
    ["youtube.com", "youtu.be", "vimeo.com", "open.spotify.com"].contains(&host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn dates_and_ranges() {
        let d = |v: &str| dates(v, true).map(|(a, b)| (a, b.unwrap_or_default()));
        let ok = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        assert_eq!(d("May 10, 2024 3:00 PM → May 26, 2024 4:30 PM"), ok("2024-05-10T15:00", "2024-05-26T16:30"));
        assert_eq!(d("May 10, 2024 3:00 PM (GMT+2) → 4:00 PM (GMT+2)"), ok("2024-05-10T15:00", "2024-05-10T16:00"));
        assert_eq!(d("1 de abril de 2024 → 3 de abril de 2024"), ok("2024-04-01", "2024-04-03"));
        assert_eq!(d("25/03/2024 9:05"), ok("2024-03-25T09:05", ""));
        assert_eq!(d("2024/03/12 → 2024/03/14"), ok("2024-03-12", "2024-03-14"));
        assert_eq!(d("una fecha"), None);
        assert_eq!(d("May 10, 2024 → pronto"), None);
        assert!(day_first(["02/04/2024", "25/03/2024"].into_iter()) && !day_first(["02/04/2024", "03/25/2024"].into_iter()));
    }

    #[test]
    fn amounts() {
        let a = |v: &str| amount(v).map(|(n, u)| format!("{n} {u}"));
        for (v, want) in [("$1,200.50", "1200.5 $"), ("-$3", "-3 $"), ("$-3", "-3 $"), ("€1,000,000", "1000000 €"), ("1.200,50 €", "1200.5 €"), ("50%", "50 %"), ("1,200", "1200 "), ("CHF 12", "12 CHF"), ("R$ 5", "5 R$")] {
            assert_eq!(a(v).as_deref(), Some(want), "{v}");
        }
        for v in ["12 kg", "1,2,3", "2024-05-01", "+34 600 11", "$", "1.2.3", "12,34,567", "3 / 4", "v2"] {
            assert_eq!(a(v), None, "{v}");
        }
    }

    #[test]
    fn the_table_and_the_pages_change_alike() {
        let mut header = s(&["Name", "When", "Cost", "Note"]);
        let mut rows = vec![s(&["A", "May 1, 2024 → May 3, 2024", "$1,200", "x"]), s(&["B", "May 2, 2024", "$0.5"]), s(&["C"])];
        let alike = Edits::of(false, &header, &rows, &Default::default(), &mut Tally::default());
        let (mut h, mut r) = (header.clone(), rows.clone());
        alike.table(&mut h, &mut r);
        assert_eq!((h, r[0].clone(), alike.units()), (header.clone(), s(&["A", "2024-05-01/2024-05-03", "1200", "x"]), vec![("Cost".to_string(), "$".to_string())]));
        let e = Edits::of(true, &header, &rows, &Default::default(), &mut Tally::default());
        e.table(&mut header, &mut rows);
        assert_eq!(header, ["Name", "When", "When (fin)", "Cost ($)", "Note"]);
        assert_eq!(rows[0], ["A", "2024-05-01", "2024-05-03", "1200", "x"]);
        assert_eq!(rows[1], ["B", "2024-05-02", "", "0.5", ""]);
        let mut p = vec![("Cost".to_string(), "$1,200".to_string()), ("When".to_string(), "May 1, 2024 → May 3, 2024".to_string())];
        e.props(&mut p);
        let p: Vec<(&str, &str)> = p.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        assert_eq!(p, [("Cost ($)", "1200"), ("When", "2024-05-01"), ("When (fin)", "2024-05-03")]);
        // Two currencies in a column, or anything that is not a number: as it was.
        assert!(Edits::of(true, &s(&["N", "C"]), &[s(&["a", "$3"]), s(&["b", "€3"])], &Default::default(), &mut Tally::default()).0.is_empty());
    }

    #[test]
    fn rows_find_their_page_among_equal_titles() {
        let header = s(&["Name", "Status"]);
        let rows = vec![s(&["Uno", "Done"]), s(&["Uno", "Next"]), s(&["Dos", ""]), s(&["", "x"])];
        let (done, next) = (vec![("Status".to_string(), "Done".to_string())], vec![("Status".to_string(), "Next".to_string())]);
        let pages = [
            RowPage { ix: 7, title: "Uno", props: Some(&next) },
            RowPage { ix: 8, title: "uno", props: Some(&done) },
            RowPage { ix: 9, title: "Untitled", props: None },
        ];
        assert_eq!(pages_of_rows(&header, &rows, &pages), [Some(8), Some(7), None, Some(9)]);
    }

    #[test]
    fn cells_and_addresses() {
        assert_eq!(relation_items("A (b) (A%20x.md), C (../C%20y.md)"), [("A (b)".to_string(), Some("A%20x.md".to_string())), ("C".to_string(), Some("../C%20y.md".to_string()))]);
        assert_eq!(relation_items("Pan (integral)"), [("Pan (integral)".to_string(), None)]);
        assert_eq!(file_items("DB/a%20b.png, DB/c.pdf, https://x.es/d"), Some(vec!["DB/a%20b.png", "DB/c.pdf", "https://x.es/d"]));
        assert!(file_items("https://x.es/d.png").is_none() && file_items("sí/no").is_none() && file_items("DB/x.md").is_none());
        let id = "0123456789abcdef0123456789abcdef";
        for u in [
            format!("https://www.notion.so/Mi-p%C3%A1gina-{id}"),
            format!("https://app.notion.com/p/space/Titulo-{id}?pvs=4#{id}"),
            format!("https://x.notion.site/{id}"),
            "https://www.notion.so/01234567-89ab-cdef-0123-456789abcdef".to_string(),
            format!("https://www.notion.so/ffffffffffffffffffffffffffffffff?v=1&p={id}"),
        ] {
            assert_eq!(page_in_url(&u).as_deref(), Some(id), "{u}");
        }
        assert!(page_in_url(&format!("https://notion.so.evil.es/{id}")).is_none() && page_in_url("https://www.notion.so/product").is_none());
        assert!(plays_inside("https://www.youtube.com/watch?v=x") && !plays_inside("https://example.com/youtube.com"));
    }
}
