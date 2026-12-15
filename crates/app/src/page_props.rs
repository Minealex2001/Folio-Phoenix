//! The page header's data, without GPUI: description, cover, typed properties and tags as the page's
//! `extra` JSON holds them (shapes in `folio_store::pagemeta`, the same as the previous Folio), plus
//! parsing what the user types, formatting values for the properties line and «Editada …».

use serde_json::{Map, Value, json};

use crate::clock::{DAY_MS, short_date};

/// A property type of the previous Folio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropType {
    Text,
    Number,
    Date,
    Select,
    Status,
    Url,
    Checkbox,
}

impl PropType {
    /// In the order of `folio_store::PROPERTY_TYPES` (the menu order).
    pub const ALL: [PropType; 7] = [
        PropType::Text,
        PropType::Number,
        PropType::Date,
        PropType::Select,
        PropType::Status,
        PropType::Url,
        PropType::Checkbox,
    ];

    pub fn key(self) -> &'static str {
        match self {
            PropType::Text => "text",
            PropType::Number => "number",
            PropType::Date => "date",
            PropType::Select => "select",
            PropType::Status => "status",
            PropType::Url => "url",
            PropType::Checkbox => "checkbox",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.key() == s)
    }

    /// Spanish name (menus and the default name of a new property).
    pub fn label(self) -> &'static str {
        match self {
            PropType::Text => "Texto",
            PropType::Number => "Número",
            PropType::Date => "Fecha",
            PropType::Select => "Selección",
            PropType::Status => "Estado",
            PropType::Url => "URL",
            PropType::Checkbox => "Casilla",
        }
    }

    pub fn icon(self) -> folio_ui::IconName {
        use folio_ui::IconName as I;
        match self {
            PropType::Text => I::AlignLeft,
            PropType::Number => I::Hash,
            PropType::Date => I::Calendar,
            PropType::Select => I::ChevronDown,
            PropType::Status => I::CircleCheck,
            PropType::Url => I::Link,
            PropType::Checkbox => I::SquareCheck,
        }
    }

    /// Edited by typing in a field (the others use a menu, a calendar or a click).
    pub fn typed(self) -> bool {
        matches!(self, PropType::Text | PropType::Number | PropType::Url)
    }

    pub fn has_options(self) -> bool {
        matches!(self, PropType::Select | PropType::Status)
    }
}

/// One property of the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Prop {
    pub id: String,
    pub name: String,
    pub ty: PropType,
    /// `Null` when unset.
    pub value: Value,
    pub options: Vec<String>,
}

impl Prop {
    pub fn to_json(&self) -> Value {
        let mut o = Map::new();
        o.insert("id".into(), Value::String(self.id.clone()));
        o.insert("name".into(), Value::String(self.name.clone()));
        o.insert("type".into(), Value::String(self.ty.key().into()));
        if !self.value.is_null() {
            o.insert("value".into(), self.value.clone());
        }
        if !self.options.is_empty() {
            o.insert("options".into(), json!(self.options));
        }
        Value::Object(o)
    }

    /// Lenient, like the previous Folio: an unknown type reads as text, a missing id is made up from
    /// the position, status without options gets the defaults.
    pub fn from_json(v: &Value, ix: usize) -> Option<Self> {
        let o = v.as_object()?;
        let ty = o
            .get("type")
            .and_then(Value::as_str)
            .and_then(PropType::from_key)
            .unwrap_or(PropType::Text);
        let id = match o.get("id") {
            Some(Value::String(s)) if !s.is_empty() => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => format!("prop{ix}"),
        };
        let mut options: Vec<String> = o
            .get("options")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| match x {
                        Value::String(s) => Some(s.clone()),
                        Value::Null => None,
                        other => Some(other.to_string()),
                    })
                    .collect()
            })
            .unwrap_or_default();
        if ty == PropType::Status && options.is_empty() {
            options = folio_store::DEFAULT_STATUS
                .iter()
                .map(|s| s.to_string())
                .collect();
        }
        Some(Prop {
            id,
            name: o
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            ty,
            value: o.get("value").cloned().unwrap_or(Value::Null),
            options,
        })
    }

    /// What the properties line shows for the value; `None` when it is unset (shown as «Vacío»).
    pub fn display(&self, offset_ms: i64, this_year: i64) -> Option<String> {
        match (self.ty, &self.value) {
            (_, Value::Null) => None,
            (PropType::Checkbox, v) => Some(if truthy(v) { "Sí" } else { "No" }.into()),
            (PropType::Number, v) => number_of(v).map(format_number),
            (PropType::Date, v) => {
                let ms = v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))?;
                Some(short_date((ms + offset_ms).div_euclid(DAY_MS), this_year))
            }
            (PropType::Url, Value::String(s)) => Some(url_label(s)).filter(|s| !s.is_empty()),
            (_, Value::String(s)) => Some(s.clone()).filter(|s| !s.trim().is_empty()),
            (_, v) => Some(v.to_string()),
        }
    }

    /// The text the value's field starts with (text, number, URL).
    pub fn edit_text(&self) -> String {
        match (self.ty, &self.value) {
            (_, Value::Null) => String::new(),
            (PropType::Number, v) => number_of(v).map(format_number).unwrap_or_default(),
            (_, Value::String(s)) => s.clone(),
            (_, v) => v.to_string(),
        }
    }

    pub fn checked(&self) -> bool {
        truthy(&self.value)
    }

    /// Local day (days since 1970-01-01) of a date value.
    pub fn day(&self, offset_ms: i64) -> Option<i64> {
        if self.ty != PropType::Date {
            return None;
        }
        let ms = self
            .value
            .as_i64()
            .or_else(|| self.value.as_f64().map(|f| f as i64))?;
        Some((ms + offset_ms).div_euclid(DAY_MS))
    }

    /// The same property with another type: the value is kept when it still means something
    /// (text ↔ URL ↔ select/status as an option, numbers to text…), dropped otherwise.
    pub fn with_type(&self, ty: PropType) -> Prop {
        let mut p = self.clone();
        if ty == self.ty {
            return p;
        }
        p.ty = ty;
        let text = self
            .display(0, 0)
            .filter(|_| !matches!(self.ty, PropType::Date | PropType::Checkbox));
        let text = match self.ty {
            PropType::Url => self.value.as_str().map(str::to_string),
            _ => text,
        };
        p.value = match ty {
            PropType::Text | PropType::Url => text.map(Value::String).unwrap_or(Value::Null),
            PropType::Number => text
                .and_then(|t| parse_number(&t))
                .map(|n| json!(n))
                .unwrap_or(Value::Null),
            PropType::Checkbox => {
                Value::Bool(matches!(self.ty, PropType::Checkbox) && self.checked())
            }
            PropType::Date => Value::Null,
            PropType::Select | PropType::Status => text.map(Value::String).unwrap_or(Value::Null),
        };
        if ty.has_options() {
            if ty == PropType::Status && p.options.is_empty() {
                p.options = folio_store::DEFAULT_STATUS
                    .iter()
                    .map(|s| s.to_string())
                    .collect();
            }
            if let Some(v) = p.value.as_str()
                && !p.options.iter().any(|o| o == v)
            {
                p.options.push(v.to_string());
            }
        }
        if ty == PropType::Checkbox && !p.checked() {
            p.value = Value::Null;
        }
        p
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::String(s) => matches!(s.as_str(), "true" | "1" | "yes" | "sí" | "si"),
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.),
        _ => false,
    }
}

fn number_of(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => parse_number(s),
        _ => None,
    }
}

/// A number typed the Spanish way («3,5», «-1.200,75») or the English one («3.5», «1,200.75»).
pub fn parse_number(s: &str) -> Option<f64> {
    let t: String = s.trim().chars().filter(|c| !c.is_whitespace()).collect();
    if t.is_empty() {
        return None;
    }
    let (dots, commas) = (t.matches('.').count(), t.matches(',').count());
    let norm = match (dots, commas) {
        (0, 0) => t,
        (_, 0) if dots > 1 => t.replace('.', ""),
        (0, 1) => t.replace(',', "."),
        (0, _) => t.replace(',', ""),
        (_, _) => {
            // the last separator is the decimal one
            let last_dot = t.rfind('.').unwrap_or(0);
            let last_comma = t.rfind(',').unwrap_or(0);
            if last_comma > last_dot {
                t.replace('.', "").replace(',', ".")
            } else {
                t.replace(',', "")
            }
        }
    };
    norm.parse::<f64>().ok().filter(|f| f.is_finite())
}

/// «3», «3,5», «-0,25»: whole numbers without decimals, a decimal comma otherwise.
pub fn format_number(n: f64) -> String {
    if n.fract() == 0. && n.abs() < 1e15 {
        return format!("{}", n as i64);
    }
    let s = format!("{n}");
    s.replace('.', ",")
}

/// A URL without its scheme and trailing slash, for the properties line.
pub fn url_label(s: &str) -> String {
    let t = s.trim();
    let t = t
        .strip_prefix("https://")
        .or_else(|| t.strip_prefix("http://"))
        .unwrap_or(t);
    let t = t.strip_prefix("www.").unwrap_or(t);
    t.trim_end_matches('/').to_string()
}

/// What a URL field becomes: `https://` is added to a bare host; spaces are refused.
pub fn normalize_url(s: &str) -> Result<Option<String>, &'static str> {
    let t = s.trim();
    if t.is_empty() {
        return Ok(None);
    }
    if t.chars().any(char::is_whitespace) {
        return Err("Una dirección no puede tener espacios");
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
    {
        return Ok(Some(t.to_string()));
    }
    if t.contains("://") {
        return Err("Solo direcciones http, https o mailto");
    }
    if !t.contains('.') {
        return Err("Escribe una dirección, como ejemplo.com");
    }
    Ok(Some(format!("https://{t}")))
}

/// The value a typed field (text, number or URL) gives: `Ok(Null)` clears it.
pub fn parse_input(ty: PropType, s: &str) -> Result<Value, &'static str> {
    match ty {
        PropType::Number => {
            if s.trim().is_empty() {
                return Ok(Value::Null);
            }
            parse_number(s).map(|n| json!(n)).ok_or("Escribe un número")
        }
        PropType::Url => normalize_url(s).map(|u| u.map(Value::String).unwrap_or(Value::Null)),
        _ => {
            let t = s.trim();
            Ok(if t.is_empty() {
                Value::Null
            } else {
                Value::String(t.to_string())
            })
        }
    }
}

/// A free name for a new property of type `ty`: «Fecha», «Fecha 2», …
pub fn new_name(ty: PropType, props: &[Prop]) -> String {
    let base = ty.label();
    if !props.iter().any(|p| p.name == base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|n| !props.iter().any(|p| &p.name == n))
        .unwrap_or_default()
}

/// A new property (value unset; status gets the default options).
pub fn new_prop(ty: PropType, props: &[Prop], id: String) -> Prop {
    let options = if ty == PropType::Status {
        folio_store::DEFAULT_STATUS
            .iter()
            .map(|s| s.to_string())
            .collect()
    } else {
        Vec::new()
    };
    Prop {
        id,
        name: new_name(ty, props),
        ty,
        value: Value::Null,
        options,
    }
}

/// A tag as typed: trimmed, without a leading `#`, inner runs of spaces collapsed. `None` when empty.
pub fn normalize_tag(s: &str) -> Option<String> {
    let t = s.trim().trim_start_matches('#').trim();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    (!t.is_empty()).then_some(t)
}

/// Add the tags in `typed` (several separated by commas) to `tags`, skipping duplicates (case
/// sensitive, like the previous Folio). Returns how many were added.
pub fn add_tags(tags: &mut Vec<String>, typed: &str) -> usize {
    let mut n = 0;
    for part in typed.split(',') {
        if let Some(t) = normalize_tag(part)
            && !tags.contains(&t)
        {
            tags.push(t);
            n += 1;
        }
    }
    n
}

/// A cover: a preset colour/gradient id or an image (attachment path or http(s) URL).
#[derive(Clone, Debug, PartialEq)]
pub enum Cover {
    Color(String),
    Image(String),
}

impl Cover {
    pub fn to_json(&self) -> Value {
        match self {
            Cover::Color(id) => json!({"kind": "color", "value": id}),
            Cover::Image(src) => json!({"kind": "image", "value": src}),
        }
    }
}

/// Everything the header shows besides title and icon.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeaderMeta {
    pub description: Option<String>,
    pub cover: Option<Cover>,
    pub props: Vec<Prop>,
    pub tags: Vec<String>,
    pub full_width: bool,
}

impl HeaderMeta {
    /// Read the page's `extra` (lenient: shapes it does not understand are ignored).
    pub fn from_extra(extra: &Map<String, Value>) -> Self {
        let description = extra
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let cover = extra.get("cover").and_then(Value::as_object).and_then(|o| {
            let v = o
                .get("value")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())?
                .to_string();
            match o.get("kind").and_then(Value::as_str) {
                Some("color") => Some(Cover::Color(v)),
                Some("image") => Some(Cover::Image(v)),
                _ => None,
            }
        });
        let props = extra
            .get("properties")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .enumerate()
                    .filter_map(|(i, p)| Prop::from_json(p, i))
                    .collect()
            })
            .unwrap_or_default();
        let mut tags = Vec::new();
        if let Some(a) = extra.get("tags").and_then(Value::as_array) {
            for t in a.iter().filter_map(Value::as_str) {
                if let Some(t) = normalize_tag(t)
                    && !tags.contains(&t)
                {
                    tags.push(t);
                }
            }
        }
        Self {
            description,
            cover,
            props,
            tags,
            full_width: extra
                .get("fullWidth")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        }
    }

    pub fn props_json(&self) -> Option<Value> {
        (!self.props.is_empty())
            .then(|| Value::Array(self.props.iter().map(Prop::to_json).collect()))
    }

    pub fn tags_json(&self) -> Option<Value> {
        (!self.tags.is_empty()).then(|| json!(self.tags))
    }
}

/// «ahora mismo», «hace 5 min», «hoy, 09:42», «ayer, 18:03», «12 de marzo» (with the year when it is
/// another one). `offset_ms` is the local offset from UTC.
pub fn edited_label(then_ms: i64, now_ms: i64, offset_ms: i64) -> String {
    let ago = now_ms - then_ms;
    if (0..60_000).contains(&ago) {
        return "ahora mismo".into();
    }
    if (60_000..3_600_000).contains(&ago) {
        return format!("hace {} min", ago / 60_000);
    }
    let local = then_ms + offset_ms;
    let day = local.div_euclid(DAY_MS);
    let today = (now_ms + offset_ms).div_euclid(DAY_MS);
    let mins = local.rem_euclid(DAY_MS) / 60_000;
    let hm = format!("{:02}:{:02}", mins / 60, mins % 60);
    if day == today {
        format!("hoy, {hm}")
    } else if day == today - 1 {
        format!("ayer, {hm}")
    } else {
        let (year, _, _) = folio_store::queries::civil_from_days(today);
        short_date(day, year)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_parse_both_ways_and_format_spanish() {
        assert_eq!(parse_number("3,5"), Some(3.5));
        assert_eq!(parse_number("3.5"), Some(3.5));
        assert_eq!(parse_number("1.200,75"), Some(1200.75));
        assert_eq!(parse_number("1,200.75"), Some(1200.75));
        assert_eq!(parse_number("1.000.000"), Some(1_000_000.));
        assert_eq!(parse_number(" -2 "), Some(-2.));
        assert_eq!(parse_number("doce"), None);
        assert_eq!(parse_number(""), None);
        assert_eq!(format_number(3.), "3");
        assert_eq!(format_number(3.5), "3,5");
        assert_eq!(format_number(-0.25), "-0,25");
        assert_eq!(parse_input(PropType::Number, "x"), Err("Escribe un número"));
        assert_eq!(parse_input(PropType::Number, " "), Ok(Value::Null));
        assert_eq!(parse_input(PropType::Number, "4,25"), Ok(json!(4.25)));
    }

    #[test]
    fn urls_get_a_scheme_and_a_short_label() {
        assert_eq!(
            normalize_url("ejemplo.com/a"),
            Ok(Some("https://ejemplo.com/a".into()))
        );
        assert_eq!(
            normalize_url("http://x.org"),
            Ok(Some("http://x.org".into()))
        );
        assert_eq!(normalize_url(""), Ok(None));
        assert!(normalize_url("no es").is_err());
        assert!(normalize_url("ftp://x.org").is_err());
        assert!(normalize_url("hola").is_err());
        assert_eq!(url_label("https://www.ejemplo.com/"), "ejemplo.com");
    }

    #[test]
    fn properties_round_trip_and_read_old_shapes() {
        let v = json!([
            {"id": "1", "name": "Estado", "type": "status", "value": "Hecho"},
            {"id": 7, "name": "Puntos", "type": "number", "value": 3},
            {"name": "Raro", "type": "bogus", "value": "x"},
            {"id": "4", "name": "Hecha", "type": "checkbox", "value": true},
            "basura"
        ]);
        let mut extra = Map::new();
        extra.insert("properties".into(), v);
        extra.insert("tags".into(), json!(["#rust", " rust ", "diseño", 3]));
        extra.insert("description".into(), json!("  Hola  "));
        extra.insert("cover".into(), json!({"kind": "color", "value": "musgo"}));
        let m = HeaderMeta::from_extra(&extra);
        assert_eq!(m.props.len(), 4);
        assert_eq!(m.props[0].options, folio_store::DEFAULT_STATUS);
        assert_eq!(m.props[1].id, "7");
        assert_eq!(m.props[2].id, "prop2");
        assert_eq!(m.props[2].ty, PropType::Text);
        assert_eq!(m.tags, ["rust", "diseño"]);
        assert_eq!(m.description.as_deref(), Some("Hola"));
        assert_eq!(m.cover, Some(Cover::Color("musgo".into())));
        assert_eq!(m.props[1].display(0, 2026).as_deref(), Some("3"));
        assert_eq!(m.props[3].display(0, 2026).as_deref(), Some("Sí"));
        // what we write back is what the store accepts
        let back = m.props_json().unwrap();
        assert_eq!(back[1]["id"], "7");
        assert!(back[2].get("options").is_none());
        let again =
            HeaderMeta::from_extra(&serde_json::from_value(json!({"properties": back})).unwrap());
        assert_eq!(again.props, m.props);
    }

    #[test]
    fn dates_show_the_local_day() {
        let day = folio_store::queries::days_from_civil(2026, 3, 12);
        let p = Prop {
            id: "d".into(),
            name: "Fecha".into(),
            ty: PropType::Date,
            value: json!(day * DAY_MS - 3_600_000),
            options: vec![],
        };
        // an hour before UTC midnight is already the 12th in UTC+1
        assert_eq!(p.display(3_600_000, 2026).as_deref(), Some("12 de marzo"));
        assert_eq!(
            p.display(3_600_000, 2025).as_deref(),
            Some("12 de marzo de 2026")
        );
        assert_eq!(p.day(3_600_000), Some(day));
    }

    #[test]
    fn changing_the_type_keeps_what_still_makes_sense() {
        let t = Prop {
            id: "1".into(),
            name: "N".into(),
            ty: PropType::Text,
            value: json!("12,5"),
            options: vec![],
        };
        assert_eq!(t.with_type(PropType::Number).value, json!(12.5));
        let s = t.with_type(PropType::Select);
        assert_eq!(s.value, json!("12,5"));
        assert_eq!(s.options, ["12,5"]);
        let st = t.with_type(PropType::Status);
        assert!(
            st.options.starts_with(
                &folio_store::DEFAULT_STATUS
                    .iter()
                    .map(|s| s.to_string())
                    .collect::<Vec<_>>()
            )
        );
        assert_eq!(t.with_type(PropType::Date).value, Value::Null);
        assert_eq!(t.with_type(PropType::Checkbox).value, Value::Null);
        let u = Prop {
            id: "2".into(),
            name: "U".into(),
            ty: PropType::Url,
            value: json!("https://a.es"),
            options: vec![],
        };
        assert_eq!(u.with_type(PropType::Text).value, json!("https://a.es"));
    }

    #[test]
    fn new_properties_get_free_names() {
        let a = new_prop(PropType::Date, &[], "a".into());
        assert_eq!(a.name, "Fecha");
        let b = new_prop(PropType::Date, std::slice::from_ref(&a), "b".into());
        assert_eq!(b.name, "Fecha 2");
        assert_eq!(
            new_prop(PropType::Status, &[], "c".into()).options,
            folio_store::DEFAULT_STATUS
        );
    }

    #[test]
    fn tags_are_trimmed_and_unique() {
        assert_eq!(
            normalize_tag("  #mi   etiqueta "),
            Some("mi etiqueta".into())
        );
        assert_eq!(normalize_tag(" # "), None);
        let mut t = vec!["rust".to_string()];
        assert_eq!(add_tags(&mut t, "rust, #diseño,, Rust"), 2);
        assert_eq!(t, ["rust", "diseño", "Rust"]);
    }

    #[test]
    fn edited_label_reads_naturally() {
        let day = folio_store::queries::days_from_civil(2026, 12, 15);
        let now = day * DAY_MS + 10 * 3_600_000; // 10:00 UTC
        assert_eq!(edited_label(now - 5_000, now, 0), "ahora mismo");
        assert_eq!(edited_label(now - 5 * 60_000, now, 0), "hace 5 min");
        assert_eq!(
            edited_label(
                day * DAY_MS + 9 * 3_600_000 - 18 * 60_000 - 3_600_000,
                now,
                3_600_000
            ),
            "hoy, 08:42"
        );
        assert_eq!(edited_label(now - DAY_MS, now, 0), "ayer, 10:00");
        assert_eq!(edited_label(now - 5 * DAY_MS, now, 0), "10 de diciembre");
        assert_eq!(
            edited_label(now - 400 * DAY_MS, now, 0),
            "10 de noviembre de 2025"
        );
    }
}
