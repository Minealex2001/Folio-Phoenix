//! The page header's data, without GPUI: description, cover and typed properties as the page's `extra`
//! JSON holds them (shapes in `folio_store::pagemeta`, the same as the previous Folio plus Notion's
//! multi-select and per-property visibility), plus parsing what the user types, formatting values for
//! the properties section and «Última edición».
//!
//! Tags: the previous Folio (and notebooks made before properties had a multi-select) keep them in the
//! page field `tags`. They are shown as one more property, «Etiquetas» (multi-select, id `tags`); the
//! first time the properties are saved they move into `properties` and `tags` is removed
//! (`HeaderMeta::legacy_tags`). Nothing is lost: if both exist (a save half done), they are merged.

use folio_i18n::tr;
use serde_json::{Map, Value, json};

use crate::clock::{DAY_MS, short_date};

/// A property type (the previous Folio's, plus Notion's multi-select).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropType {
    Text,
    Number,
    Date,
    Select,
    Status,
    Url,
    Checkbox,
    /// Notion's multi-select: the value is an array of option names.
    MultiSelect,
}

impl PropType {
    /// The menu order (Notion's: multi-select right after select); every key is one of
    /// `folio_store::PROPERTY_TYPES`.
    pub const ALL: [PropType; 8] = [
        PropType::Text,
        PropType::Number,
        PropType::Date,
        PropType::Select,
        PropType::MultiSelect,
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
            PropType::MultiSelect => "multi_select",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.key() == s)
    }

    /// Spanish name (menus and the default name of a new property).
    pub fn label(self) -> &'static str {
        match self {
            PropType::Text => folio_i18n::tr_static!("editor-header-type-text"),
            PropType::Number => folio_i18n::tr_static!("editor-header-type-number"),
            PropType::Date => folio_i18n::tr_static!("editor-header-type-date"),
            PropType::Select => folio_i18n::tr_static!("editor-header-type-select"),
            PropType::Status => folio_i18n::tr_static!("editor-header-type-status"),
            PropType::Url => "URL",
            PropType::Checkbox => folio_i18n::tr_static!("editor-header-type-checkbox"),
            PropType::MultiSelect => folio_i18n::tr_static!("editor-header-type-multiselect"),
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
            PropType::MultiSelect => I::ListChecks,
        }
    }

    /// Edited by typing in a field (the others use a menu, a calendar or a click).
    pub fn typed(self) -> bool {
        matches!(self, PropType::Text | PropType::Number | PropType::Url)
    }

    pub fn has_options(self) -> bool {
        matches!(self, PropType::Select | PropType::Status | PropType::MultiSelect)
    }
}

/// Notion's three choices for showing a property (stored as `visibility`; absent = `Always`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Visibility {
    #[default]
    Always,
    HideEmpty,
    Hidden,
}

impl Visibility {
    pub const ALL: [Visibility; 3] = [Visibility::Always, Visibility::HideEmpty, Visibility::Hidden];

    pub fn key(self) -> &'static str {
        match self {
            Visibility::Always => "always",
            Visibility::HideEmpty => "hideEmpty",
            Visibility::Hidden => "hidden",
        }
    }

    pub fn from_key(s: &str) -> Self {
        Self::ALL.into_iter().find(|v| v.key() == s).unwrap_or_default()
    }

    pub fn label(self) -> &'static str {
        match self {
            Visibility::Always => folio_i18n::tr_static!("editor-header-vis-always"),
            Visibility::HideEmpty => folio_i18n::tr_static!("editor-header-vis-hideempty"),
            Visibility::Hidden => folio_i18n::tr_static!("editor-header-vis-hidden"),
        }
    }

    pub fn icon(self) -> folio_ui::IconName {
        use folio_ui::IconName as I;
        match self {
            Visibility::Always => I::Eye,
            Visibility::HideEmpty => I::Filter,
            Visibility::Hidden => I::EyeOff,
        }
    }
}

/// Id and name of the property legacy `tags` become.
pub const TAGS_ID: &str = "tags";
/// The name legacy `tags` get, in the current language.
pub fn tags_name() -> String {
    tr!("editor-header-tags")
}

/// Whether `name` is the «Etiquetas» / «Tags» property name (data written in either language).
fn is_tags_name(name: &str) -> bool {
    name == folio_i18n::tr_in(folio_i18n::Lang::Es, "editor-header-tags", None) || name == folio_i18n::tr_in(folio_i18n::Lang::En, "editor-header-tags", None)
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
    pub visibility: Visibility,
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
        if self.visibility != Visibility::Always {
            o.insert("visibility".into(), Value::String(self.visibility.key().into()));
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
            options = folio_store::default_status();
        }
        let mut value = o.get("value").cloned().unwrap_or(Value::Null);
        if ty == PropType::MultiSelect {
            // a single string (another app's shape) is one option; an empty list is no value
            let items = multi_values(&value);
            for v in &items {
                if !options.contains(v) {
                    options.push(v.clone());
                }
            }
            value = if items.is_empty() { Value::Null } else { json!(items) };
        }
        Some(Prop {
            id,
            name: o
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            ty,
            value,
            options,
            visibility: o
                .get("visibility")
                .and_then(Value::as_str)
                .map(Visibility::from_key)
                .unwrap_or_default(),
        })
    }

    /// The options a multi-select has chosen (other types: the one value as text, if any).
    pub fn values(&self) -> Vec<String> {
        multi_values(&self.value)
    }

    /// No value: what «Ocultar si está vacía» hides and what shows as «Vacío». An unticked box
    /// counts as empty (as in Notion).
    pub fn is_empty(&self) -> bool {
        match self.ty {
            PropType::Checkbox => !self.checked(),
            PropType::MultiSelect => self.values().is_empty(),
            _ => self.display(0, 0).is_none(),
        }
    }

    /// Shown in the section without expanding the hidden ones.
    pub fn shown(&self) -> bool {
        match self.visibility {
            Visibility::Always => true,
            Visibility::HideEmpty => !self.is_empty(),
            Visibility::Hidden => false,
        }
    }

    /// Add or remove `opt` from a multi-select (a new option is added to the list of options).
    pub fn toggle_value(&mut self, opt: &str) {
        let opt = opt.trim();
        if opt.is_empty() {
            return;
        }
        let mut items = self.values();
        if let Some(i) = items.iter().position(|v| v == opt) {
            items.remove(i);
        } else {
            items.push(opt.to_string());
            if !self.options.iter().any(|o| o == opt) {
                self.options.push(opt.to_string());
            }
        }
        self.value = if items.is_empty() { Value::Null } else { json!(items) };
    }

    /// What the properties line shows for the value; `None` when it is unset (shown as «Vacío»).
    pub fn display(&self, offset_ms: i64, this_year: i64) -> Option<String> {
        match (self.ty, &self.value) {
            (_, Value::Null) => None,
            (PropType::Checkbox, v) => Some(if truthy(v) { tr!("editor-header-yes") } else { tr!("editor-header-no") }),
            (PropType::MultiSelect, v) => {
                let items = multi_values(v);
                (!items.is_empty()).then(|| items.join(", "))
            }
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
            // a multi-select keeps its first option as a single value
            PropType::MultiSelect if ty.has_options() => self.values().into_iter().next(),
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
            PropType::MultiSelect => match self.ty {
                PropType::Select | PropType::Status | PropType::Text | PropType::Url => {
                    text.map(|t| json!([t])).unwrap_or(Value::Null)
                }
                _ => Value::Null,
            },
        };
        if ty.has_options() {
            if ty == PropType::Status && p.options.is_empty() {
                p.options = folio_store::default_status();
            }
            for v in multi_values(&p.value) {
                if !p.options.contains(&v) {
                    p.options.push(v);
                }
            }
        }
        if ty == PropType::Checkbox && !p.checked() {
            p.value = Value::Null;
        }
        p
    }
}

/// The items of a multi-select value: an array of strings (others' shapes: a single string is one
/// item), trimmed, without blanks or duplicates.
pub fn multi_values(v: &Value) -> Vec<String> {
    let mut out = Vec::<String>::new();
    let mut push = |s: &str| {
        let s = s.trim();
        if !s.is_empty() && !out.iter().any(|o| o == s) {
            out.push(s.to_string());
        }
    };
    match v {
        Value::Array(a) => {
            for x in a {
                match x {
                    Value::String(s) => push(s),
                    Value::Number(n) => push(&n.to_string()),
                    _ => {}
                }
            }
        }
        Value::String(s) => push(s),
        _ => {}
    }
    out
}

/// Palette slot (0..`n`) of an option's colour: a stable hash of its name, so an option keeps its
/// colour on every page and after a restart (Notion gives each option a colour; Folio derives it).
pub fn option_slot(name: &str, n: usize) -> usize {
    // FNV-1a: stable across runs and platforms (std's hasher is not).
    let mut h: u32 = 0x811c_9dc5;
    for b in name.trim().as_bytes() {
        h ^= u32::from(*b);
        h = h.wrapping_mul(0x0100_0193);
    }
    (h % n.max(1) as u32) as usize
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
    folio_i18n::pick(s.replace('.', ","), s)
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
        return Err(folio_i18n::tr_static!("editor-header-err-url-spaces"));
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
    {
        return Ok(Some(t.to_string()));
    }
    if t.contains("://") {
        return Err(folio_i18n::tr_static!("editor-header-err-url-scheme"));
    }
    if !t.contains('.') {
        return Err(folio_i18n::tr_static!("editor-header-err-url-shape"));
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
            parse_number(s).map(|n| json!(n)).ok_or(folio_i18n::tr_static!("editor-header-err-number"))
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
        folio_store::default_status()
    } else {
        Vec::new()
    };
    Prop {
        id,
        name: new_name(ty, props),
        ty,
        value: Value::Null,
        options,
        visibility: Visibility::Always,
    }
}

/// A tag as typed: trimmed, without a leading `#`, inner runs of spaces collapsed. `None` when empty.
pub fn normalize_tag(s: &str) -> Option<String> {
    let t = s.trim().trim_start_matches('#').trim();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    (!t.is_empty()).then_some(t)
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
    /// The properties, including legacy `tags` as «Etiquetas» (see the module doc).
    pub props: Vec<Prop>,
    pub full_width: bool,
    /// `propsCollapsed`: the section is folded into one line.
    pub props_collapsed: bool,
    /// The page still has a `tags` field: it is removed when the properties are next saved.
    pub legacy_tags: bool,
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
        let mut props: Vec<Prop> = extra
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
        let legacy_tags = extra.contains_key("tags");
        if !tags.is_empty() {
            merge_legacy_tags(&mut props, tags);
        }
        Self {
            description,
            cover,
            props,
            full_width: extra
                .get("fullWidth")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            props_collapsed: extra
                .get("propsCollapsed")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            legacy_tags,
        }
    }

    /// Indices of the properties shown without expanding, and of the hidden ones.
    pub fn split(&self) -> (Vec<usize>, Vec<usize>) {
        (0..self.props.len()).partition(|&i| self.props[i].shown())
    }

    /// What the properties section shows, given whether the hidden ones are expanded this session.
    pub fn section(&self, expanded: bool) -> Section {
        let (shown, hidden) = self.split();
        if shown.is_empty() && !expanded {
            return Section::None;
        }
        if self.props_collapsed {
            return Section::Folded(self.props.len());
        }
        Section::Open { shown, hidden, expanded }
    }

    pub fn props_json(&self) -> Option<Value> {
        (!self.props.is_empty())
            .then(|| Value::Array(self.props.iter().map(Prop::to_json).collect()))
    }

}

/// What the properties section of the header shows (`HeaderMeta::section`).
#[derive(Clone, Debug, PartialEq)]
pub enum Section {
    /// Nothing at all (no property shown; the hidden ones are reached from the header's hover row).
    None,
    /// `propsCollapsed`: one muted line «N propiedades».
    Folded(usize),
    /// One row per shown property, then (`expanded`) the hidden ones, then «N propiedades más» /
    /// «Ocultar N propiedades» when there are hidden ones, and «Añadir propiedad».
    Open { shown: Vec<usize>, hidden: Vec<usize>, expanded: bool },
}

/// Put legacy tags into the «Etiquetas» multi-select: the property of id `tags` (or a multi-select
/// named «Etiquetas») if there is one (a save half done), else a new one at the end.
fn merge_legacy_tags(props: &mut Vec<Prop>, tags: Vec<String>) {
    let at = props
        .iter()
        .position(|p| p.id == TAGS_ID && p.ty == PropType::MultiSelect)
        .or_else(|| props.iter().position(|p| is_tags_name(&p.name) && p.ty == PropType::MultiSelect));
    let ix = match at {
        Some(i) => i,
        None => {
            let id = if props.iter().any(|p| p.id == TAGS_ID) { format!("{TAGS_ID}-1") } else { TAGS_ID.to_string() };
            let tags = tags_name();
            let name = if props.iter().any(|p| p.name == tags) {
                (2..).map(|n| format!("{tags} {n}")).find(|n| !props.iter().any(|p| &p.name == n)).unwrap_or_default()
            } else {
                tags
            };
            props.push(Prop { id, name, ty: PropType::MultiSelect, value: Value::Null, options: Vec::new(), visibility: Visibility::Always });
            props.len() - 1
        }
    };
    let p = &mut props[ix];
    let mut items = p.values();
    for t in tags {
        if !items.contains(&t) {
            items.push(t.clone());
        }
        if !p.options.contains(&t) {
            p.options.push(t);
        }
    }
    p.value = if items.is_empty() { Value::Null } else { json!(items) };
}

/// The date and time of the page's last edit for «Última edición: …» (the page menu's footer, as
/// in Notion): «hoy, 09:42», «ayer, 18:03», «12 de marzo, 09:15» (with the year when it is another
/// one). `offset_ms` is the local offset from UTC.
pub fn edited_label(then_ms: i64, now_ms: i64, offset_ms: i64) -> String {
    let local = then_ms + offset_ms;
    let day = local.div_euclid(DAY_MS);
    let today = (now_ms + offset_ms).div_euclid(DAY_MS);
    let mins = local.rem_euclid(DAY_MS) / 60_000;
    let hm = format!("{:02}:{:02}", mins / 60, mins % 60);
    if day == today {
        tr!("editor-header-edited-today", time = hm.as_str())
    } else if day == today - 1 {
        tr!("editor-header-edited-yesterday", time = hm.as_str())
    } else {
        let (year, _, _) = folio_store::queries::civil_from_days(today);
        format!("{}, {hm}", short_date(day, year))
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
        assert_eq!(m.props.len(), 5);
        assert_eq!(m.props[0].options, folio_store::DEFAULT_STATUS);
        assert_eq!(m.props[1].id, "7");
        assert_eq!(m.props[2].id, "prop2");
        assert_eq!(m.props[2].ty, PropType::Text);
        assert_eq!(m.props[4].values(), ["rust", "diseño"]);
        assert_eq!(m.props[4].name, tags_name());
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
            visibility: Visibility::Always,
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
            visibility: Visibility::Always,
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
            visibility: Visibility::Always,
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
    }

    #[test]
    fn edited_label_reads_naturally() {
        let day = folio_store::queries::days_from_civil(2026, 12, 15);
        let now = day * DAY_MS + 10 * 3_600_000; // 10:00 UTC
        assert_eq!(edited_label(now - 5_000, now, 0), "hoy, 09:59");
        assert_eq!(
            edited_label(
                day * DAY_MS + 9 * 3_600_000 - 18 * 60_000 - 3_600_000,
                now,
                3_600_000
            ),
            "hoy, 08:42"
        );
        assert_eq!(edited_label(now - DAY_MS, now, 0), "ayer, 10:00");
        assert_eq!(edited_label(now - 5 * DAY_MS, now, 0), "10 de diciembre, 10:00");
        assert_eq!(
            edited_label(now - 400 * DAY_MS, now, 0),
            "10 de noviembre de 2025, 10:00"
        );
    }

    fn prop(id: &str, ty: PropType, value: Value, vis: Visibility) -> Prop {
        Prop { id: id.into(), name: id.into(), ty, value, options: vec![], visibility: vis }
    }

    #[test]
    fn visibility_filters_and_the_section_follows() {
        let mut m = HeaderMeta::default();
        assert_eq!(m.section(false), Section::None);
        m.props = vec![
            prop("a", PropType::Text, json!("x"), Visibility::Always),
            prop("b", PropType::Text, Value::Null, Visibility::Always),
            prop("c", PropType::Text, Value::Null, Visibility::HideEmpty),
            prop("d", PropType::Number, json!(3), Visibility::HideEmpty),
            prop("e", PropType::Text, json!("x"), Visibility::Hidden),
            prop("f", PropType::Checkbox, json!(false), Visibility::HideEmpty),
            prop("g", PropType::MultiSelect, json!([]), Visibility::HideEmpty),
        ];
        // an empty «Mostrar siempre» is still shown (as «Vacío»)
        assert_eq!(m.split(), (vec![0, 1, 3], vec![2, 4, 5, 6]));
        assert_eq!(
            m.section(false),
            Section::Open { shown: vec![0, 1, 3], hidden: vec![2, 4, 5, 6], expanded: false }
        );
        m.props_collapsed = true;
        assert_eq!(m.section(false), Section::Folded(7));
        // only hidden ones: nothing, unless expanded this session
        m.props_collapsed = false;
        m.props.retain(|p| !p.shown());
        assert_eq!(m.section(false), Section::None);
        assert!(matches!(m.section(true), Section::Open { ref shown, expanded: true, .. } if shown.is_empty()));
        // visibility round-trips; «always» is not written
        let back = Prop::from_json(&m.props[1].to_json(), 0).unwrap();
        assert_eq!(back.visibility, Visibility::Hidden);
        assert!(prop("x", PropType::Text, Value::Null, Visibility::Always).to_json().get("visibility").is_none());
        assert_eq!(Visibility::from_key("rara"), Visibility::Always);
    }

    #[test]
    fn legacy_tags_become_the_etiquetas_property() {
        let extra: Map<String, Value> = serde_json::from_value(json!({
            "tags": ["#rust", "diseño", " rust "],
            "properties": [{"id": "1", "name": "Etiquetas", "type": "text", "value": "otra"}]
        }))
        .unwrap();
        let m = HeaderMeta::from_extra(&extra);
        assert!(m.legacy_tags);
        let t = &m.props[1];
        // a text property already has the name: the tags get a free one, nothing is overwritten
        assert_eq!((t.id.as_str(), t.name.as_str(), t.ty), (TAGS_ID, "Etiquetas 2", PropType::MultiSelect));
        assert_eq!(t.values(), ["rust", "diseño"]);
        assert_eq!(t.options, ["rust", "diseño"]);
        // what is saved has them as a property; reading it back (with `tags` gone) gives the same
        let saved: Map<String, Value> = serde_json::from_value(json!({"properties": m.props_json().unwrap()})).unwrap();
        let again = HeaderMeta::from_extra(&saved);
        assert!(!again.legacy_tags);
        assert_eq!(again.props, m.props);
        // a save half done (both there): merged into the same property, no duplicates, nothing lost
        let mut both = saved.clone();
        both.insert("tags".into(), json!(["rust", "nueva"]));
        let merged = HeaderMeta::from_extra(&both);
        assert_eq!(merged.props.len(), 2);
        assert_eq!(merged.props[1].values(), ["rust", "diseño", "nueva"]);
        // no tags field: nothing added
        assert!(!HeaderMeta::from_extra(&Map::new()).legacy_tags);
        assert!(HeaderMeta::from_extra(&Map::new()).props.is_empty());
    }

    #[test]
    fn multi_select_toggles_and_converts() {
        let mut p = new_prop(PropType::MultiSelect, &[], "m".into());
        assert!(p.is_empty());
        p.toggle_value(" uno ");
        p.toggle_value("dos");
        assert_eq!(p.value, json!(["uno", "dos"]));
        assert_eq!(p.options, ["uno", "dos"]);
        assert_eq!(p.display(0, 0).as_deref(), Some("uno, dos"));
        p.toggle_value("uno");
        assert_eq!(p.value, json!(["dos"]));
        p.toggle_value("dos");
        assert_eq!(p.value, Value::Null);
        // options stay to be chosen again
        assert_eq!(p.options, ["uno", "dos"]);
        assert!(p.to_json().get("value").is_none());
        // other shapes read leniently
        let q = Prop::from_json(&json!({"id": "q", "name": "Q", "type": "multi_select", "value": "sola"}), 0).unwrap();
        assert_eq!(q.value, json!(["sola"]));
        assert_eq!(q.options, ["sola"]);
        // conversions
        let mut s = prop("s", PropType::Select, json!("a"), Visibility::Always);
        s.options = vec!["a".into(), "b".into()];
        let ms = s.with_type(PropType::MultiSelect);
        assert_eq!((ms.value.clone(), ms.options.clone()), (json!(["a"]), vec!["a".to_string(), "b".to_string()]));
        let mut two = ms.clone();
        two.toggle_value("b");
        assert_eq!(two.with_type(PropType::Select).value, json!("a"));
        assert_eq!(two.with_type(PropType::Text).value, json!("a, b"));
        assert_eq!(prop("n", PropType::Number, json!(3), Visibility::Always).with_type(PropType::MultiSelect).value, Value::Null);
    }

    #[test]
    fn every_type_is_one_the_store_accepts() {
        assert_eq!(PropType::ALL.len(), folio_store::PROPERTY_TYPES.len());
        for t in PropType::ALL {
            assert!(folio_store::PROPERTY_TYPES.contains(&t.key()), "{t:?}");
            assert_eq!(PropType::from_key(t.key()), Some(t));
        }
        for v in Visibility::ALL {
            assert!(folio_store::PROPERTY_VISIBILITY.contains(&v.key()));
        }
    }

    #[test]
    fn option_colours_are_stable_and_spread() {
        assert_eq!(option_slot("rust", 7), option_slot("rust", 7));
        assert_eq!(option_slot(" rust ", 7), option_slot("rust", 7));
        let slots: std::collections::HashSet<usize> =
            ["rust", "diseño", "producto", "urgente", "idea", "web", "móvil", "ventas"].iter().map(|o| option_slot(o, 7)).collect();
        assert!(slots.len() >= 4, "{slots:?}");
        assert!(slots.iter().all(|&s| s < 7));
        assert_eq!(option_slot("x", 0), 0);
    }
}
