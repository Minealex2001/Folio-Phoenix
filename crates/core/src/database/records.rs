//! A database from plain records (a CSV, as Notion exports its databases): the first column is
//! the title, and every other column gets the type its values look like (number, checkbox,
//! date, URL, email, selection, multiple selection, or text).

use folio_i18n::tr;
use serde_json::Value;

use super::model::{Database, PropType, Property, Row};
use super::value::{days_from_civil, parse_date, parse_num, DateTime};

const MONTHS_EN: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
const MONTHS_ES: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];

fn month_of(s: &str) -> Option<i64> {
    let s = s.trim().trim_end_matches('.').to_lowercase();
    if s.len() < 3 {
        return None;
    }
    MONTHS_EN.iter().chain(MONTHS_ES.iter()).position(|m| m.starts_with(&s)).map(|i| (i % 12) as i64 + 1)
}

/// "HH:MM" with an optional "AM"/"PM" → minutes of the day.
fn time_of(s: &str) -> Option<i64> {
    let s = s.trim().to_lowercase();
    let (s, pm) = if let Some(x) = s.strip_suffix("pm") { (x.trim().to_string(), Some(true)) } else if let Some(x) = s.strip_suffix("am") { (x.trim().to_string(), Some(false)) } else { (s, None) };
    let (h, m) = s.split_once(':')?;
    let (mut h, m): (i64, i64) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    if let Some(pm) = pm {
        h = h % 12 + if pm { 12 } else { 0 };
    }
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}

/// A date as Notion writes it ("December 1, 2026", "1 de diciembre de 2026", either with a
/// time; a range "A → B" is one too), or ISO, as `YYYY-MM-DD[THH:MM]`.
pub fn parse_human_date(s: &str) -> Option<String> {
    if let Some((a, b)) = s.split_once('→') {
        let a = parse_human_date(a)?;
        // («10:00 → 11:30», of the same day)
        let same = || time_of(b).map(|m| format!("{}T{:02}:{:02}", &a[..10], m / 60, m % 60));
        return Some(match parse_human_date(b).or_else(same) {
            Some(b) => super::value::When::parse(&format!("{a}/{b}")).map(super::value::When::iso).unwrap_or(a),
            None => a,
        });
    }
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(w) = super::value::When::parse(s).filter(|w| w.end.is_some()) {
        return Some(w.iso());
    }
    if let Some(d) = parse_date(s) {
        return Some(if d.ms_of_day() == 0 && s.len() <= 10 { d.iso_date() } else { d.iso()[..16].to_string() });
    }
    let words: Vec<&str> = s.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty() && *w != "de" && *w != "del").collect();
    let (y, m, d, rest): (i64, i64, i64, &[&str]) = if words.len() >= 3 && month_of(words[0]).is_some() {
        (words[2].parse().ok()?, month_of(words[0])?, words[1].parse().ok()?, &words[3..])
    } else if words.len() >= 3 && month_of(words[1]).is_some() {
        (words[2].parse().ok()?, month_of(words[1])?, words[0].parse().ok()?, &words[3..])
    } else {
        return None;
    };
    if !(1..=31).contains(&d) || !(1000..=9999).contains(&y) {
        return None;
    }
    let day = days_from_civil(y, m, d);
    let date = DateTime::from_day(day).iso_date();
    if rest.is_empty() {
        return Some(date);
    }
    let mins = time_of(&rest.join(" "))?;
    Some(format!("{date}T{:02}:{:02}", mins / 60, mins % 60))
}

fn is_yes(s: &str) -> Option<bool> {
    match s.trim().to_lowercase().as_str() {
        "yes" | "sí" | "si" | "true" | "verdadero" | "x" | "✓" => Some(true),
        "no" | "false" | "falso" => Some(false),
        _ => None,
    }
}

fn split_multi(s: &str) -> Vec<String> {
    s.split(", ").map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect()
}

/// The type a column's values look like (`values` without empty cells).
fn infer(values: &[&str]) -> PropType {
    if values.is_empty() {
        return PropType::Text;
    }
    let all = |f: &dyn Fn(&str) -> bool| values.iter().all(|v| f(v));
    if all(&|v| is_yes(v).is_some()) && values.iter().any(|v| is_yes(v) == Some(true) || v.eq_ignore_ascii_case("no")) && !all(&|v| v.trim().eq_ignore_ascii_case("x")) {
        return PropType::Checkbox;
    }
    if all(&|v| parse_num(v).is_some()) {
        return PropType::Number;
    }
    if all(&|v| parse_human_date(v).is_some()) {
        return PropType::Date;
    }
    if all(&|v| (v.starts_with("http://") || v.starts_with("https://")) && !v.contains(' ')) {
        return PropType::Url;
    }
    if all(&|v| !v.contains(' ') && v.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.'))) {
        return PropType::Email;
    }
    // Short repeated values: a selection; comma lists of them: a multiple selection.
    let short = all(&|v| v.chars().count() <= 40);
    if !short || values.len() < 2 {
        return PropType::Text;
    }
    let mut tokens: Vec<String> = Vec::new();
    let mut multi = false;
    for v in values {
        let t = split_multi(v);
        multi |= t.len() > 1;
        tokens.extend(t);
    }
    let mut distinct = tokens.clone();
    distinct.sort();
    distinct.dedup();
    if distinct.len() <= 12 && distinct.len() < tokens.len() {
        return if multi { PropType::MultiSelect } else { PropType::Select };
    }
    PropType::Text
}

impl Database {
    /// Its rows in words, one to a line, with what is worked out and the titles of what they are related to.
    pub fn in_words(&self, ctx: super::value::Ctx) -> String {
        let row = |r: &Row| {
            let cells = self.properties.iter().filter_map(|p| Some((p, crate::parse_inline(&super::query::cell_text(self, r, p, ctx)).into_iter().map(|s| s.text).collect::<String>())).filter(|(_, t)| !t.trim().is_empty()));
            cells.map(|(p, t)| if p.id == self.title_property().id { t } else { format!("{}: {t}", p.name) }).collect::<Vec<_>>().join(" · ")
        };
        self.rows.iter().map(row).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
    }
}

impl Database {
    /// A database with `header` as property names and `rows` as rows (missing cells empty).
    /// The views are the usual ones (table, list, and a board / calendar when a selection or a
    /// date column exists).
    pub fn from_records(header: &[String], rows: &[Vec<String>]) -> Self {
        let mut db = Self::empty();
        let cols = header.len().max(rows.iter().map(Vec::len).max().unwrap_or(0)).max(1);
        let mut props: Vec<Property> = Vec::new();
        for c in 0..cols {
            let raw = header.get(c).map(|h| h.trim()).filter(|h| !h.is_empty()).map(str::to_string).unwrap_or_else(|| tr!("editor-db-default-column", n = c as i64 + 1));
            let mut name = raw.clone();
            let mut n = 2;
            while props.iter().any(|p| p.name.eq_ignore_ascii_case(&name)) {
                name = format!("{raw} {n}");
                n += 1;
            }
            let values: Vec<&str> = rows.iter().filter_map(|r| r.get(c)).map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
            let ty = if c == 0 { PropType::Text } else { infer(&values) };
            let mut p = Property::new(&if c == 0 { "p_title".to_string() } else { format!("p_c{c}") }, &name, ty);
            if matches!(ty, PropType::Select | PropType::MultiSelect) {
                for v in &values {
                    for t in if ty == PropType::MultiSelect { split_multi(v) } else { vec![v.to_string()] } {
                        if !p.options.contains(&t) {
                            p.options.push(t);
                        }
                    }
                }
            }
            props.push(p);
        }
        db.properties = props;
        db.rows = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.iter().any(|c| !c.trim().is_empty()))
            .map(|(i, r)| {
                let mut row = Row::new(&format!("r_{}", i + 1));
                for (c, p) in db.properties.iter().enumerate() {
                    let s = r.get(c).map(|s| s.trim()).unwrap_or("");
                    let v = match p.ty {
                        _ if s.is_empty() && p.ty.is_list() => Value::Array(Vec::new()),
                        PropType::Checkbox => Value::Bool(is_yes(s) == Some(true)),
                        PropType::Number if !s.is_empty() => parse_num(s).map(super::value::num_value).unwrap_or(Value::Null),
                        PropType::Date => Value::String(parse_human_date(s).unwrap_or_default()),
                        PropType::MultiSelect => Value::Array(split_multi(s).into_iter().map(Value::String).collect()),
                        _ => Value::String(s.to_string()),
                    };
                    row.values.insert(p.id.clone(), v);
                }
                row
            })
            .collect();
        // Views: keep the defaults that have what they need.
        let select = db.properties.iter().find(|p| p.ty == PropType::Select).map(|p| p.id.clone());
        let date = db.properties.iter().find(|p| p.ty == PropType::Date).map(|p| p.id.clone());
        db.views.retain_mut(|v| match v.ty {
            super::model::ViewType::Board => {
                v.group_by = select.clone();
                select.is_some()
            }
            super::model::ViewType::Calendar => {
                v.calendar_date = date.clone();
                date.is_some()
            }
            _ => true,
        });
        db.active_view_id = db.views.first().map(|v| v.id.clone());
        db
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_in_words() {
        let mut db = Database::from_records(&s(&["Nombre", "Coste"]), &[s(&["Luz", "12"]), s(&["Agua", ""])]);
        let n = db.properties[1].id.clone();
        db.property_mut(&n).unwrap().unit = Some("€".into());
        assert_eq!(db.in_words(Default::default()), "Luz · Coste: 12\u{a0}€\nAgua");
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn human_dates() {
        assert_eq!(parse_human_date("December 1, 2026").as_deref(), Some("2026-12-01"));
        assert_eq!(parse_human_date("1 de diciembre de 2026").as_deref(), Some("2026-12-01"));
        assert_eq!(parse_human_date("December 1, 2026 3:05 PM").as_deref(), Some("2026-12-01T15:05"));
        assert_eq!(parse_human_date("2026-03-04").as_deref(), Some("2026-03-04"));
        assert_eq!(parse_human_date("March 2, 2026 → March 5, 2026").as_deref(), Some("2026-03-02/2026-03-05"));
        assert_eq!(parse_human_date("hola"), None);
        assert_eq!(parse_human_date("12"), None);
    }

    #[test]
    fn types_are_inferred() {
        let header = s(&["Nombre", "Estado", "Fecha", "Hecho", "Precio", "Web", "Etiquetas", "Notas"]);
        let rows = vec![
            s(&["Pan", "Hecho", "December 1, 2026", "Yes", "2.5", "https://a.es", "casa, compra", "algo largo"]),
            s(&["Ana", "Pendiente", "", "No", "3", "", "compra", "otra cosa"]),
            s(&["Luis", "Hecho", "December 3, 2026", "No", "", "https://b.es", "casa", ""]),
        ];
        let db = Database::from_records(&header, &rows);
        let tys: Vec<PropType> = db.properties.iter().map(|p| p.ty).collect();
        assert_eq!(tys, [PropType::Text, PropType::Select, PropType::Date, PropType::Checkbox, PropType::Number, PropType::Url, PropType::MultiSelect, PropType::Text]);
        assert_eq!(db.properties[1].options, ["Hecho", "Pendiente"]);
        assert_eq!(db.rows.len(), 3);
        assert_eq!(db.rows[0].values["p_c2"], Value::String("2026-12-01".into()));
        assert_eq!(db.rows[0].values["p_c3"], Value::Bool(true));
        assert_eq!(db.rows[0].values["p_c6"], serde_json::json!(["casa", "compra"]));
        assert!(db.views.iter().any(|v| v.ty == super::super::model::ViewType::Board && v.group_by.as_deref() == Some("p_c1")));
        // It survives its own encoding.
        let again = Database::parse(&db.encode()).unwrap();
        assert_eq!(again.rows.len(), 3);
    }

    #[test]
    fn odd_headers_and_rows() {
        let db = Database::from_records(&s(&["", "A", "a"]), &[s(&["x"]), s(&["", "", ""]), s(&["y", "1", "2", "extra"])]);
        let names: Vec<&str> = db.properties.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Columna 1", "A", "a 2", "Columna 4"]);
        assert_eq!(db.rows.len(), 2);
        assert!(!db.views.iter().any(|v| v.ty == super::super::model::ViewType::Board));
    }
}
