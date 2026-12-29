//! The data of a `database` block (`block.text`), schema v6 of the old app
//! (`FolioDatabaseData` in `folio_database_data.dart`): same keys, same defaults, same
//! migrations. Every object keeps the keys it does not know in `extra`, and unknown enum
//! values (a property type from a newer version) are written back as they came.

use folio_i18n::tr;
use serde_json::{Map, Value};

/// Version written to `v` and `schemaVersion`.
pub const CURRENT_VERSION: i64 = 6;

macro_rules! names {
    ($ty:ident { $($v:ident = $s:literal),* $(,)? }) => {
        impl $ty {
            pub const ALL: &'static [$ty] = &[$($ty::$v),*];
            pub fn stored(self) -> &'static str {
                match self { $($ty::$v => $s),* }
            }
            pub fn from_stored(s: &str) -> Option<$ty> {
                match s { $($s => Some($ty::$v),)* _ => None }
            }
        }
    };
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PropType {
    #[default]
    Text,
    Number,
    Select,
    MultiSelect,
    Date,
    Checkbox,
    Url,
    Email,
    Phone,
    Files,
    Relation,
    Rollup,
    Formula,
    AiGenerated,
    // New in this app, from here on.
    /// People, by their name.
    Person,
    /// A place on the map (`geo:`; `geo.rs`).
    Place,
    /// These write themselves: when and by whom each row was made and changed, and its number.
    CreatedTime,
    EditedTime,
    CreatedBy,
    EditedBy,
    Id,
}

names!(PropType {
    Text = "text",
    Number = "number",
    Select = "select",
    MultiSelect = "multiSelect",
    Date = "date",
    Checkbox = "checkbox",
    Url = "url",
    Email = "email",
    Phone = "phone",
    Files = "files",
    Relation = "relation",
    Rollup = "rollup",
    Formula = "formula",
    AiGenerated = "aiGenerated",
    Person = "person",
    Place = "place",
    CreatedTime = "createdTime",
    EditedTime = "editedTime",
    CreatedBy = "createdBy",
    EditedBy = "editedBy",
    Id = "uniqueId",
});

impl PropType {
    /// Spanish name shown in menus.
    pub fn label(self) -> &'static str {
        match self {
            PropType::Text => folio_i18n::tr_static!("editor-db-type-text"),
            PropType::Number => folio_i18n::tr_static!("editor-db-type-number"),
            PropType::Select => folio_i18n::tr_static!("editor-db-type-select"),
            PropType::MultiSelect => folio_i18n::tr_static!("editor-db-type-multiselect"),
            PropType::Date => folio_i18n::tr_static!("editor-db-type-date"),
            PropType::Checkbox => folio_i18n::tr_static!("editor-db-type-checkbox"),
            PropType::Url => folio_i18n::tr_static!("editor-db-type-url"),
            PropType::Email => folio_i18n::tr_static!("editor-db-type-email"),
            PropType::Phone => folio_i18n::tr_static!("editor-db-type-phone"),
            PropType::Files => folio_i18n::tr_static!("editor-db-type-files"),
            PropType::Relation => folio_i18n::tr_static!("editor-db-type-relation"),
            PropType::Rollup => folio_i18n::tr_static!("editor-db-type-rollup"),
            PropType::Formula => folio_i18n::tr_static!("editor-db-type-formula"),
            PropType::AiGenerated => folio_i18n::tr_static!("editor-db-type-ai"),
            PropType::Person => folio_i18n::tr_static!("editor-db-type-person"),
            PropType::Place => folio_i18n::tr_static!("editor-db-type-place"),
            PropType::CreatedTime => folio_i18n::tr_static!("editor-db-type-created-time"),
            PropType::EditedTime => folio_i18n::tr_static!("editor-db-type-edited-time"),
            PropType::CreatedBy => folio_i18n::tr_static!("editor-db-type-created-by"),
            PropType::EditedBy => folio_i18n::tr_static!("editor-db-type-edited-by"),
            PropType::Id => folio_i18n::tr_static!("editor-db-type-id"),
        }
    }

    /// Values computed from other properties: they are not typed into.
    pub fn is_computed(self) -> bool {
        matches!(self, PropType::Formula | PropType::Rollup)
    }

    /// Values that write themselves.
    pub fn is_auto(self) -> bool {
        matches!(self, PropType::CreatedTime | PropType::EditedTime | PropType::CreatedBy | PropType::EditedBy | PropType::Id)
    }

    /// Nobody types them.
    pub fn is_fixed(self) -> bool {
        self.is_computed() || self.is_auto()
    }

    /// Values that are lists of strings.
    pub fn is_list(self) -> bool {
        matches!(self, PropType::MultiSelect | PropType::Files | PropType::Relation | PropType::Person)
    }

    /// Values that are days, with or without their time.
    pub fn is_date(self) -> bool {
        matches!(self, PropType::Date | PropType::CreatedTime | PropType::EditedTime)
    }

    pub fn is_people(self) -> bool {
        matches!(self, PropType::Person | PropType::CreatedBy | PropType::EditedBy)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewType {
    Table,
    List,
    Board,
    Calendar,
    Gallery,
    Timeline,
    Chart,
    /// Several views in one (new in this app; `panel.rs`).
    Panel,
    /// Its properties to be filled in: each time it is sent, a row (new; `form.rs`).
    Form,
    /// Its places (new; `geo.rs`).
    Map,
}

names!(ViewType { Table = "table", List = "list", Board = "board", Calendar = "calendar", Gallery = "gallery", Timeline = "timeline", Chart = "chart", Panel = "dashboard", Form = "form", Map = "map" });

impl ViewType {
    pub fn label(self) -> &'static str {
        match self {
            ViewType::Table => folio_i18n::tr_static!("editor-db-view-table"),
            ViewType::List => folio_i18n::tr_static!("editor-db-view-list"),
            ViewType::Board => folio_i18n::tr_static!("editor-db-view-board"),
            ViewType::Calendar => folio_i18n::tr_static!("editor-db-view-calendar"),
            ViewType::Gallery => folio_i18n::tr_static!("editor-db-view-gallery"),
            ViewType::Timeline => folio_i18n::tr_static!("editor-db-view-timeline"),
            ViewType::Chart => folio_i18n::tr_static!("editor-db-view-chart"),
            ViewType::Panel => folio_i18n::tr_static!("editor-db-view-panel"),
            ViewType::Form => folio_i18n::tr_static!("editor-db-view-form"),
            ViewType::Map => folio_i18n::tr_static!("editor-db-view-map"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Zoom {
    Day,
    Week,
    Month,
}

names!(Zoom { Day = "day", Week = "week", Month = "month" });

impl Zoom {
    pub fn label(self) -> &'static str {
        match self {
            Zoom::Day => folio_i18n::tr_static!("editor-db-zoom-day"),
            Zoom::Week => folio_i18n::tr_static!("editor-db-zoom-week"),
            Zoom::Month => folio_i18n::tr_static!("editor-db-zoom-month"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilterOp {
    Equals,
    NotEquals,
    Contains,
    NotContains,
    GreaterThan,
    LessThan,
    IsEmpty,
    IsNotEmpty,
    InList,
    // New in this app.
    NotInList,
    StartsWith,
    EndsWith,
    AtLeast,
    AtMost,
    /// A stretch of time that moves with the day (`filter::STRETCHES`).
    Within,
}

names!(FilterOp {
    Equals = "equals",
    NotEquals = "notEquals",
    Contains = "contains",
    NotContains = "notContains",
    GreaterThan = "greaterThan",
    LessThan = "lessThan",
    IsEmpty = "isEmpty",
    IsNotEmpty = "isNotEmpty",
    InList = "inList",
    NotInList = "notInList",
    StartsWith = "startsWith",
    EndsWith = "endsWith",
    AtLeast = "atLeast",
    AtMost = "atMost",
    Within = "within",
});

impl FilterOp {
    pub fn label(self) -> &'static str {
        match self {
            FilterOp::Equals => folio_i18n::tr_static!("editor-db-op-equals"),
            FilterOp::NotEquals => folio_i18n::tr_static!("editor-db-op-notequals"),
            FilterOp::Contains => folio_i18n::tr_static!("editor-db-op-contains"),
            FilterOp::NotContains => folio_i18n::tr_static!("editor-db-op-notcontains"),
            FilterOp::GreaterThan => folio_i18n::tr_static!("editor-db-op-gt"),
            FilterOp::LessThan => folio_i18n::tr_static!("editor-db-op-lt"),
            FilterOp::IsEmpty => folio_i18n::tr_static!("editor-db-op-empty"),
            FilterOp::IsNotEmpty => folio_i18n::tr_static!("editor-db-op-notempty"),
            FilterOp::InList => folio_i18n::tr_static!("editor-db-op-inlist"),
            FilterOp::NotInList => folio_i18n::tr_static!("editor-db-op-notinlist"),
            FilterOp::StartsWith => folio_i18n::tr_static!("editor-db-op-starts"),
            FilterOp::EndsWith => folio_i18n::tr_static!("editor-db-op-ends"),
            FilterOp::AtLeast => folio_i18n::tr_static!("editor-db-op-atleast"),
            FilterOp::AtMost => folio_i18n::tr_static!("editor-db-op-atmost"),
            FilterOp::Within => folio_i18n::tr_static!("editor-db-op-within"),
        }
    }

    /// The one a new filter on a property of type `ty` starts with.
    pub fn first_of(ty: PropType) -> FilterOp {
        match ty {
            PropType::Select | PropType::Checkbox => FilterOp::Equals,
            PropType::Date | PropType::CreatedTime | PropType::EditedTime => FilterOp::Within,
            PropType::Number | PropType::Id => FilterOp::IsNotEmpty,
            _ => FilterOp::Contains,
        }
    }

    /// Whether it is offered for a type.
    pub fn fits(self, ty: PropType) -> bool {
        match self {
            FilterOp::InList | FilterOp::NotInList => matches!(ty, PropType::Select | PropType::MultiSelect),
            FilterOp::GreaterThan | FilterOp::LessThan => matches!(ty, PropType::Number | PropType::Formula | PropType::Rollup | PropType::Text | PropType::Id) || ty.is_date(),
            FilterOp::AtLeast | FilterOp::AtMost => matches!(ty, PropType::Number | PropType::Formula | PropType::Rollup | PropType::Id) || ty.is_date(),
            FilterOp::Within => ty.is_date() || ty.is_computed(),
            FilterOp::StartsWith | FilterOp::EndsWith => matches!(ty, PropType::Text | PropType::AiGenerated | PropType::Url | PropType::Email | PropType::Phone | PropType::Formula),
            FilterOp::Contains | FilterOp::NotContains => ty != PropType::Checkbox && !ty.is_date(),
            _ => true,
        }
    }

    /// Operators that compare against a value.
    pub fn takes_value(self) -> bool {
        !matches!(self, FilterOp::IsEmpty | FilterOp::IsNotEmpty)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Logic {
    And,
    Or,
}

names!(Logic { And = "and", Or = "or" });

impl Logic {
    pub fn label(self) -> &'static str {
        match self {
            Logic::And => "Y",
            Logic::Or => "O",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Condition {
    pub property_id: String,
    pub op: FilterOp,
    pub value: Option<Value>,
    pub extra: Map<String, Value>,
}

impl Condition {
    pub fn new(property_id: &str, op: FilterOp, value: Option<Value>) -> Self {
        Self { property_id: property_id.to_string(), op, value, extra: Map::new() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub logical: Logic,
    pub conditions: Vec<Condition>,
    pub groups: Vec<Group>,
    pub extra: Map<String, Value>,
}

impl Condition {
    /// Another operator: a list for "is one of", one value for the rest.
    pub fn set_op(&mut self, op: FilterOp) {
        use super::value;
        let list = |o: FilterOp| matches!(o, FilterOp::InList | FilterOp::NotInList);
        if list(op) && !matches!(self.value, Some(Value::Array(_))) {
            self.value = self.value.take().filter(|v| !value::is_empty_value(v)).map(|v| Value::Array(vec![Value::String(value::display(&v))])).or(Some(Value::Array(Vec::new())));
        } else if !list(op) && matches!(self.value, Some(Value::Array(_))) {
            self.value = self.value.take().and_then(|v| value::list_of(&v).into_iter().next()).map(Value::String);
        }
        if (op == FilterOp::Within) != (self.op == FilterOp::Within) {
            self.value = (op == FilterOp::Within).then(|| super::filter::STRETCHES[0].into());
        }
        self.op = op;
    }
}

impl Group {
    pub fn new(logical: Logic) -> Self {
        Self { logical, conditions: Vec::new(), groups: Vec::new(), extra: Map::new() }
    }

    pub fn is_empty(&self) -> bool {
        self.conditions.is_empty() && self.groups.iter().all(Group::is_empty)
    }

    /// Number of conditions, nested ones included.
    pub fn count(&self) -> usize {
        self.conditions.len() + self.groups.iter().map(Group::count).sum::<usize>()
    }

    /// The group at `path` (indices into `groups`, from this one).
    pub fn at_mut(&mut self, path: &[usize]) -> Option<&mut Group> {
        let mut g = self;
        for &i in path {
            g = g.groups.get_mut(i)?;
        }
        Some(g)
    }

    pub fn at(&self, path: &[usize]) -> Option<&Group> {
        let mut g = self;
        for &i in path {
            g = g.groups.get(i)?;
        }
        Some(g)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SortSpec {
    pub property_id: String,
    pub desc: bool,
    pub extra: Map<String, Value>,
}

impl SortSpec {
    pub fn new(property_id: &str, desc: bool) -> Self {
        Self { property_id: property_id.to_string(), desc, extra: Map::new() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    pub id: String,
    pub name: String,
    pub ty: PropType,
    /// The stored type when it is not one we know (written back unchanged).
    pub raw_type: Option<String>,
    pub options: Vec<String>,
    /// What its numbers are of: «€», «%» (new in this app: `unit`).
    pub unit: Option<String>,
    pub formula: Option<String>,
    pub relation_target: Option<String>,
    pub back_relation: Option<String>,
    pub rollup_relation: Option<String>,
    pub rollup_target: Option<String>,
    pub rollup_op: Option<String>,
    pub ai_prompt: Option<String>,
    pub ai_inputs: Vec<String>,
    pub extra: Map<String, Value>,
}

impl Property {
    pub fn new(id: &str, name: &str, ty: PropType) -> Self {
        Self {
            id: id.to_string(),
            name: name.to_string(),
            ty,
            raw_type: None,
            options: Vec::new(),
            unit: None,
            formula: None,
            relation_target: None,
            back_relation: None,
            rollup_relation: None,
            rollup_target: None,
            rollup_op: None,
            ai_prompt: None,
            ai_inputs: Vec::new(),
            extra: Map::new(),
        }
    }

    pub fn with_options(mut self, options: &[&str]) -> Self {
        self.options = options.iter().map(|s| s.to_string()).collect();
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: String,
    pub values: Map<String, Value>,
    pub extra: Map<String, Value>,
}

impl Row {
    pub fn new(id: &str) -> Self {
        Self { id: id.to_string(), values: Map::new(), extra: Map::new() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub id: String,
    pub name: String,
    pub ty: ViewType,
    pub raw_type: Option<String>,
    pub group_by: Option<String>,
    pub calendar_date: Option<String>,
    pub gallery_image: Option<String>,
    pub gallery_title: Option<String>,
    pub gallery_columns: i64,
    pub timeline_start: Option<String>,
    pub timeline_end: Option<String>,
    pub timeline_group_by: Option<String>,
    pub timeline_zoom: Zoom,
    /// Table, list and gallery: the property its rows are put together by, and the step of a date (new in this app:
    /// `rowsBy`, `rowsStep`, `hideEmptyGroups`, `foldedGroups`; `layout.rs`).
    pub rows_by: Option<String>,
    pub rows_step: super::chart::Step,
    pub hide_empty: bool,
    pub folded: Vec<String>,
    /// What is worked out under each column (new: `totals`).
    pub totals: Vec<(String, super::chart::Agg)>,
    /// Cells as tall as what they say (new: `wrapCells`).
    pub wrap: bool,
    /// Cards: their size and whether the picture is seen whole (new: `cardSize`, `imageFit`).
    pub card_size: Option<super::layout::Card>,
    pub whole_picture: bool,
    /// How its chart is (new in this app: `chart`).
    pub chart: super::chart::Chart,
    /// The views it shows, if it is a panel (new: `tiles`).
    pub panel: Vec<super::panel::Tile>,
    /// What it asks, if it is a form (new: `form`).
    pub form: super::form::Form,
    /// The places a map shows (new: `mapPropertyId`).
    pub map_by: Option<String>,
    pub filter: Option<Group>,
    pub visible: Vec<String>,
    pub sorts: Vec<SortSpec>,
    /// Column widths of the table view, by property id (new in this app: `columnWidths`).
    pub column_widths: Vec<(String, f32)>,
    /// "Bloqueada": the view cannot be edited (new in this app: `locked`).
    pub locked: bool,
    pub extra: Map<String, Value>,
}

impl View {
    pub fn new(id: &str, name: &str, ty: ViewType) -> Self {
        Self {
            id: id.to_string(),
            name: name.to_string(),
            ty,
            raw_type: None,
            group_by: None,
            calendar_date: None,
            gallery_image: None,
            gallery_title: None,
            gallery_columns: 3,
            timeline_start: None,
            timeline_end: None,
            timeline_group_by: None,
            timeline_zoom: Zoom::Week,
            rows_by: None,
            rows_step: super::chart::Step::Month,
            hide_empty: false,
            folded: Vec::new(),
            totals: Vec::new(),
            wrap: false,
            card_size: None,
            whole_picture: false,
            chart: Default::default(),
            panel: Vec::new(),
            form: Default::default(),
            map_by: None,
            filter: None,
            visible: Vec::new(),
            sorts: Vec::new(),
            column_widths: Vec::new(),
            locked: false,
            extra: Map::new(),
        }
    }

    pub fn width_of(&self, prop: &str) -> Option<f32> {
        self.column_widths.iter().find(|(p, _)| p == prop).map(|(_, w)| *w)
    }

    pub fn set_width(&mut self, prop: &str, w: f32) {
        let w = w.clamp(MIN_COL_W, MAX_COL_W).round();
        match self.column_widths.iter_mut().find(|(p, _)| p == prop) {
            Some(e) => e.1 = w,
            None => self.column_widths.push((prop.to_string(), w)),
        }
    }
}

pub const MIN_COL_W: f32 = 80.;
pub const MAX_COL_W: f32 = 640.;
pub const DEFAULT_COL_W: f32 = 180.;

#[derive(Clone, Debug, PartialEq)]
pub struct Database {
    pub schema_version: i64,
    pub properties: Vec<Property>,
    pub rows: Vec<Row>,
    pub views: Vec<View>,
    pub active_view_id: Option<String>,
    pub extra: Map<String, Value>,
    /// The views of the other places it is shown in (`place.rs`).
    pub(super) elsewhere: super::place::Elsewhere,
    /// The databases its relations point at, and the people.
    pub around: super::around::Around,
    pub(super) ids: super::around::Ids,
}

// ---------------------------------------------------------------------------------- reading

fn s_opt(m: &Map<String, Value>, k: &str) -> Option<String> {
    m.get(k).and_then(Value::as_str).map(str::to_string)
}

/// `e.toString()` of a list element, the way the old app turned options into strings.
pub(crate) fn elem_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => super::value::dart_string(other),
    }
}

fn strings(m: &Map<String, Value>, k: &str) -> Vec<String> {
    m.get(k).and_then(Value::as_array).map(|a| a.iter().map(elem_string).collect()).unwrap_or_default()
}

fn rest(m: &Map<String, Value>, known: &[&str]) -> Map<String, Value> {
    m.iter().filter(|(k, _)| !known.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect()
}

impl Condition {
    fn from_json(m: &Map<String, Value>) -> Self {
        let op = m.get("op").and_then(Value::as_str).and_then(FilterOp::from_stored).unwrap_or(FilterOp::Contains);
        Self {
            property_id: s_opt(m, "propertyId").unwrap_or_default(),
            op,
            value: m.get("value").filter(|v| !v.is_null()).cloned(),
            extra: rest(m, &["kind", "propertyId", "op", "value"]),
        }
    }

    fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("kind".into(), "condition".into());
        m.insert("propertyId".into(), self.property_id.clone().into());
        m.insert("op".into(), self.op.stored().into());
        if let Some(v) = &self.value {
            m.insert("value".into(), v.clone());
        }
        m.extend(self.extra.clone());
        Value::Object(m)
    }
}

impl Group {
    fn from_json(m: &Map<String, Value>) -> Self {
        let objs = |k: &str| m.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_object).collect::<Vec<_>>()).unwrap_or_default();
        Self {
            logical: m.get("logical").and_then(Value::as_str).and_then(Logic::from_stored).unwrap_or(Logic::And),
            conditions: objs("conditions").into_iter().map(Condition::from_json).collect(),
            groups: objs("groups").into_iter().map(Group::from_json).collect(),
            extra: rest(m, &["kind", "logical", "conditions", "groups"]),
        }
    }

    fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("kind".into(), "group".into());
        m.insert("logical".into(), self.logical.stored().into());
        if !self.conditions.is_empty() {
            m.insert("conditions".into(), Value::Array(self.conditions.iter().map(Condition::to_json).collect()));
        }
        if !self.groups.is_empty() {
            m.insert("groups".into(), Value::Array(self.groups.iter().map(Group::to_json).collect()));
        }
        m.extend(self.extra.clone());
        Value::Object(m)
    }
}

impl SortSpec {
    fn from_json(m: &Map<String, Value>) -> Self {
        Self { property_id: s_opt(m, "propertyId").unwrap_or_default(), desc: m.get("desc") == Some(&Value::Bool(true)), extra: rest(m, &["propertyId", "desc"]) }
    }

    fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("propertyId".into(), self.property_id.clone().into());
        m.insert("desc".into(), self.desc.into());
        m.extend(self.extra.clone());
        Value::Object(m)
    }
}

const PROP_KEYS: &[&str] = &[
    "id",
    "name",
    "type",
    "options",
    "unit",
    "formulaExpression",
    "relationTargetDatabaseId",
    "rollupRelationPropertyId",
    "rollupTargetPropertyId",
    "rollupOperation",
    "backRelationPropertyId",
    "aiPrompt",
    "aiInputPropertyIds",
];

impl Property {
    fn from_json(m: &Map<String, Value>) -> Option<Self> {
        let id = m.get("id")?.as_str()?.to_string();
        let raw = m.get("type").and_then(Value::as_str).unwrap_or("text");
        let ty = PropType::from_stored(raw);
        Some(Self {
            id,
            name: s_opt(m, "name").unwrap_or_else(|| tr!("editor-db-default-property")),
            ty: ty.unwrap_or(PropType::Text),
            raw_type: if ty.is_none() { Some(raw.to_string()) } else { None },
            options: strings(m, "options"),
            unit: s_opt(m, "unit").filter(|u| !u.trim().is_empty()),
            formula: s_opt(m, "formulaExpression"),
            relation_target: s_opt(m, "relationTargetDatabaseId"),
            back_relation: s_opt(m, "backRelationPropertyId"),
            rollup_relation: s_opt(m, "rollupRelationPropertyId"),
            rollup_target: s_opt(m, "rollupTargetPropertyId"),
            rollup_op: s_opt(m, "rollupOperation"),
            ai_prompt: s_opt(m, "aiPrompt"),
            ai_inputs: strings(m, "aiInputPropertyIds"),
            extra: rest(m, PROP_KEYS),
        })
    }

    fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), self.id.clone().into());
        m.insert("name".into(), self.name.clone().into());
        let ty = self.raw_type.clone().unwrap_or_else(|| self.ty.stored().to_string());
        m.insert("type".into(), ty.into());
        if !self.options.is_empty() {
            m.insert("options".into(), self.options.clone().into());
        }
        let mut opt = |k: &str, v: &Option<String>| {
            if let Some(v) = v {
                m.insert(k.into(), v.clone().into());
            }
        };
        opt("unit", &self.unit);
        opt("formulaExpression", &self.formula);
        opt("relationTargetDatabaseId", &self.relation_target);
        opt("rollupRelationPropertyId", &self.rollup_relation);
        opt("rollupTargetPropertyId", &self.rollup_target);
        opt("rollupOperation", &self.rollup_op);
        opt("backRelationPropertyId", &self.back_relation);
        opt("aiPrompt", &self.ai_prompt);
        if !self.ai_inputs.is_empty() {
            m.insert("aiInputPropertyIds".into(), self.ai_inputs.clone().into());
        }
        m.extend(self.extra.clone());
        Value::Object(m)
    }
}

impl Row {
    fn from_json(m: &Map<String, Value>) -> Option<Self> {
        Some(Self {
            id: m.get("id")?.as_str()?.to_string(),
            values: m.get("values").and_then(Value::as_object).cloned().unwrap_or_default(),
            extra: rest(m, &["id", "values"]),
        })
    }

    fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), self.id.clone().into());
        m.insert("values".into(), Value::Object(self.values.clone()));
        m.extend(self.extra.clone());
        Value::Object(m)
    }
}

const VIEW_KEYS: &[&str] = &[
    "id",
    "name",
    "type",
    "groupByPropertyId",
    "calendarDatePropertyId",
    "galleryImagePropertyId",
    "galleryTitlePropertyId",
    "galleryColumns",
    "timelineStartDatePropertyId",
    "timelineEndDatePropertyId",
    "timelineGroupByPropertyId",
    "timelineZoom",
    "chart",
    "tiles",
    "form",
    "mapPropertyId",
    "filter",
    "filters",
    "visiblePropertyIds",
    "sorts",
    "columnWidths",
    "locked",
    "rowsBy",
    "rowsStep",
    "hideEmptyGroups",
    "foldedGroups",
    "totals",
    "wrapCells",
    "cardSize",
    "imageFit",
];

impl View {
    fn from_json(m: &Map<String, Value>) -> Option<Self> {
        let id = m.get("id")?.as_str()?.to_string();
        let raw = m.get("type").and_then(Value::as_str).unwrap_or("table");
        let ty = ViewType::from_stored(raw);
        let filter = match m.get("filter") {
            Some(Value::Object(f)) => Some(Group::from_json(f)),
            _ => {
                // Old flat list of "contains" filters.
                let legacy: Vec<&Map<String, Value>> = m.get("filters").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_object).collect()).unwrap_or_default();
                if legacy.is_empty() {
                    None
                } else {
                    let mut g = Group::new(Logic::And);
                    g.conditions = legacy.iter().map(|f| Condition::new(f.get("propertyId").and_then(Value::as_str).unwrap_or(""), FilterOp::Contains, f.get("contains").filter(|v| !v.is_null()).cloned())).collect();
                    Some(g)
                }
            }
        };
        let widths = m
            .get("columnWidths")
            .and_then(Value::as_object)
            .map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_f64()? as f32))).collect())
            .unwrap_or_default();
        Some(Self {
            id,
            name: s_opt(m, "name").unwrap_or_else(|| tr!("editor-db-default-view")),
            ty: ty.unwrap_or(ViewType::Table),
            raw_type: if ty.is_none() { Some(raw.to_string()) } else { None },
            group_by: s_opt(m, "groupByPropertyId"),
            calendar_date: s_opt(m, "calendarDatePropertyId"),
            gallery_image: s_opt(m, "galleryImagePropertyId"),
            gallery_title: s_opt(m, "galleryTitlePropertyId"),
            gallery_columns: m.get("galleryColumns").and_then(Value::as_f64).map(|f| f as i64).unwrap_or(3),
            timeline_start: s_opt(m, "timelineStartDatePropertyId"),
            timeline_end: s_opt(m, "timelineEndDatePropertyId"),
            timeline_group_by: s_opt(m, "timelineGroupByPropertyId"),
            timeline_zoom: m.get("timelineZoom").and_then(Value::as_str).and_then(Zoom::from_stored).unwrap_or(Zoom::Week),
            rows_by: s_opt(m, "rowsBy"),
            rows_step: s_opt(m, "rowsStep").and_then(|s| super::chart::Step::from_stored(&s)).unwrap_or(super::chart::Step::Month),
            hide_empty: m.get("hideEmptyGroups") == Some(&Value::Bool(true)),
            folded: strings(m, "foldedGroups"),
            totals: m.get("totals").and_then(Value::as_object).into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), super::chart::Agg::from_stored(v.as_str()?)?))).collect(),
            wrap: m.get("wrapCells") == Some(&Value::Bool(true)),
            card_size: s_opt(m, "cardSize").and_then(|s| super::layout::Card::from_stored(&s)),
            whole_picture: m.get("imageFit").and_then(Value::as_str) == Some("contain"),
            chart: m.get("chart").and_then(Value::as_object).map(super::chart::Chart::from_json).unwrap_or_default(),
            panel: super::panel::Tile::all_from(m.get("tiles")),
            form: super::form::Form::from_json(m.get("form")),
            map_by: s_opt(m, "mapPropertyId"),
            filter,
            visible: strings(m, "visiblePropertyIds"),
            sorts: m.get("sorts").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_object).map(SortSpec::from_json).collect()).unwrap_or_default(),
            column_widths: widths,
            locked: m.get("locked") == Some(&Value::Bool(true)),
            extra: rest(m, VIEW_KEYS),
        })
    }

    fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), self.id.clone().into());
        m.insert("name".into(), self.name.clone().into());
        m.insert("type".into(), self.raw_type.clone().unwrap_or_else(|| self.ty.stored().to_string()).into());
        let opt = |m: &mut Map<String, Value>, k: &str, v: &Option<String>| {
            if let Some(v) = v {
                m.insert(k.into(), v.clone().into());
            }
        };
        opt(&mut m, "groupByPropertyId", &self.group_by);
        opt(&mut m, "calendarDatePropertyId", &self.calendar_date);
        opt(&mut m, "galleryImagePropertyId", &self.gallery_image);
        opt(&mut m, "galleryTitlePropertyId", &self.gallery_title);
        if self.gallery_columns != 3 {
            m.insert("galleryColumns".into(), self.gallery_columns.into());
        }
        opt(&mut m, "timelineStartDatePropertyId", &self.timeline_start);
        opt(&mut m, "timelineEndDatePropertyId", &self.timeline_end);
        opt(&mut m, "timelineGroupByPropertyId", &self.timeline_group_by);
        if self.timeline_zoom != Zoom::Week {
            m.insert("timelineZoom".into(), self.timeline_zoom.stored().into());
        }
        opt(&mut m, "mapPropertyId", &self.map_by);
        opt(&mut m, "rowsBy", &self.rows_by);
        if self.rows_step != super::chart::Step::Month {
            m.insert("rowsStep".into(), self.rows_step.stored().into());
        }
        if !self.folded.is_empty() {
            m.insert("foldedGroups".into(), self.folded.clone().into());
        }
        if !self.totals.is_empty() {
            m.insert("totals".into(), Value::Object(self.totals.iter().map(|(p, a)| (p.clone(), a.stored().into())).collect()));
        }
        for (k, on) in [("hideEmptyGroups", self.hide_empty), ("wrapCells", self.wrap)] {
            if on {
                m.insert(k.into(), true.into());
            }
        }
        if let Some(c) = self.card_size {
            m.insert("cardSize".into(), c.stored().into());
        }
        if self.whole_picture {
            m.insert("imageFit".into(), "contain".into());
        }
        if self.ty == ViewType::Chart || self.chart != Default::default() {
            m.insert("chart".into(), self.chart.to_json());
        }
        if !self.panel.is_empty() {
            m.insert("tiles".into(), Value::Array(self.panel.iter().map(super::panel::Tile::to_json).collect()));
        }
        if let Some(f) = self.form.to_json() {
            m.insert("form".into(), f);
        }
        if let Some(f) = &self.filter {
            m.insert("filter".into(), f.to_json());
        }
        if !self.visible.is_empty() {
            m.insert("visiblePropertyIds".into(), self.visible.clone().into());
        }
        if !self.sorts.is_empty() {
            m.insert("sorts".into(), Value::Array(self.sorts.iter().map(SortSpec::to_json).collect()));
        }
        if !self.column_widths.is_empty() {
            let o: Map<String, Value> = self.column_widths.iter().map(|(k, w)| (k.clone(), Value::from(*w as f64))).collect();
            m.insert("columnWidths".into(), Value::Object(o));
        }
        if self.locked {
            m.insert("locked".into(), true.into());
        }
        m.extend(self.extra.clone());
        Value::Object(m)
    }
}

impl Default for Database {
    fn default() -> Self {
        Self::empty()
    }
}

/// A title as it is written in a link.
pub fn clean_label(title: &str) -> String {
    title.replace(['[', ']', '\n'], " ").trim().to_string()
}

impl Database {
    /// A new database: Nombre, Estado (Pendiente / En curso / Hecho) and Fecha, and the views
    /// Tabla, Lista, Tablero and Calendario (the old app's `FolioDatabaseData.empty`).
    pub fn empty() -> Self {
        let mut board = View::new("v_board", &tr!("editor-db-view-board"), ViewType::Board);
        board.group_by = Some("p_status".into());
        let mut cal = View::new("v_calendar", &tr!("editor-db-view-calendar"), ViewType::Calendar);
        cal.calendar_date = Some("p_date".into());
        Self {
            schema_version: CURRENT_VERSION,
            properties: vec![
                Property::new("p_title", &tr!("editor-db-default-name"), PropType::Text),
                Property::new("p_status", &tr!("editor-db-default-status"), PropType::Select).with_options(&[&tr!("editor-db-default-todo"), &tr!("editor-db-default-doing"), &tr!("editor-db-default-done")]),
                Property::new("p_date", &tr!("editor-db-type-date"), PropType::Date),
            ],
            rows: Vec::new(),
            views: vec![View::new("v_table", &tr!("editor-db-view-table"), ViewType::Table), View::new("v_list", &tr!("editor-db-view-list"), ViewType::List), board, cal],
            active_view_id: Some("v_table".into()),
            extra: Map::new(),
            elsewhere: Default::default(),
            around: Default::default(),
            ids: Default::default(),
        }
    }

    /// A simple table turned into a database (`fromLegacyTable`): one text property per
    /// column ("Columna 1", ...), one row per non-empty table row.
    pub fn from_table(cells: &[Vec<String>], row_id_prefix: &str) -> Self {
        let mut db = Self::empty();
        let cols = cells.iter().map(Vec::len).max().unwrap_or(1).max(1);
        db.properties = (0..cols).map(|i| Property::new(&if i == 0 { "p_title".to_string() } else { format!("p_c{i}") }, &tr!("editor-db-default-column", n = i as i64 + 1), PropType::Text)).collect();
        db.rows.clear();
        for (r, cells) in cells.iter().enumerate() {
            let mut row = Row::new(&format!("{row_id_prefix}_{r}"));
            for (c, p) in db.properties.iter().enumerate() {
                row.values.insert(p.id.clone(), Value::String(cells.get(c).map(|s| s.trim().to_string()).unwrap_or_default()));
            }
            if row.values.values().any(|v| v.as_str().is_some_and(|s| !s.trim().is_empty())) {
                db.rows.push(row);
            }
        }
        db
    }

    /// Read `block.text`. `None` when it is not a database (empty, not JSON, or without
    /// properties or views), exactly when the old app's `tryParse` gives up.
    pub fn parse(text: &str) -> Option<Self> {
        if text.trim().is_empty() {
            return None;
        }
        let v: Value = serde_json::from_str(text).ok()?;
        let m = v.as_object()?;
        let version = m.get("schemaVersion").and_then(Value::as_f64).or_else(|| m.get("v").and_then(Value::as_f64)).map(|f| f as i64).unwrap_or(1);
        let objs = |k: &str| m.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_object).collect::<Vec<_>>()).unwrap_or_default();
        let properties: Vec<Property> = objs("properties").into_iter().filter_map(Property::from_json).collect();
        let rows: Vec<Row> = objs("rows").into_iter().filter_map(Row::from_json).collect();
        let views: Vec<View> = objs("views").into_iter().filter_map(View::from_json).collect();
        if properties.is_empty() || views.is_empty() {
            return None;
        }
        let mut db = Self {
            schema_version: version,
            properties,
            rows,
            views,
            active_view_id: s_opt(m, "activeViewId"),
            extra: rest(m, &["v", "schemaVersion", "properties", "rows", "views", "activeViewId"]),
            elsewhere: Default::default(),
            around: Default::default(),
            ids: Default::default(),
        };
        db.migrate();
        Some(db)
    }

    /// `block.text` for this database.
    pub fn encode(&self) -> String {
        let (views, active, extra) = self.all_places();
        let mut m = Map::new();
        m.insert("v".into(), CURRENT_VERSION.into());
        m.insert("schemaVersion".into(), self.schema_version.into());
        m.insert("properties".into(), Value::Array(self.properties.iter().map(Property::to_json).collect()));
        m.insert("rows".into(), Value::Array(self.rows.iter().map(Row::to_json).collect()));
        m.insert("views".into(), Value::Array(views.iter().map(View::to_json).collect()));
        if let Some(a) = active {
            m.insert("activeViewId".into(), a.into());
        }
        m.extend(extra);
        Value::Object(m).to_string()
    }

    /// The old app's `_migrateUpToCurrent`, step by step.
    fn migrate(&mut self) {
        if self.schema_version < 2 {
            self.schema_version = 2;
        }
        if self.schema_version < 3 {
            let props = self.properties.clone();
            for row in &mut self.rows {
                for p in &props {
                    if let Some(v) = row.values.get(&p.id) {
                        let s = super::value::sanitize(p, Some(v));
                        row.values.insert(p.id.clone(), s);
                    }
                }
            }
            self.schema_version = 3;
        }
        if self.schema_version < 4 {
            if !self.views.iter().any(|v| v.ty == ViewType::List) {
                let at = 1.min(self.views.len());
                self.views.insert(at, View::new("v_list", &tr!("editor-db-view-list"), ViewType::List));
            }
            self.schema_version = 4;
        }
        if self.schema_version < 5 {
            let all: Vec<String> = self.properties.iter().map(|p| p.id.clone()).collect();
            for v in &mut self.views {
                v.visible.retain(|id| all.contains(id));
                if v.visible.is_empty() {
                    v.visible = all.clone();
                }
            }
            self.schema_version = 5;
        }
        if self.schema_version < 6 {
            let dates: Vec<String> = self.properties.iter().filter(|p| p.ty == PropType::Date).map(|p| p.id.clone()).collect();
            for v in self.views.iter_mut().filter(|v| v.ty == ViewType::Timeline) {
                if v.timeline_start.is_none() {
                    v.timeline_start = dates.first().cloned();
                }
                if v.timeline_end.is_none() {
                    v.timeline_end = dates.get(1).cloned();
                }
            }
            self.schema_version = 6;
        }
    }

    // ------------------------------------------------------------------------------ lookups

    pub fn property(&self, id: &str) -> Option<&Property> {
        self.properties.iter().find(|p| p.id == id)
    }

    pub fn property_mut(&mut self, id: &str) -> Option<&mut Property> {
        self.properties.iter_mut().find(|p| p.id == id)
    }

    pub fn row(&self, id: &str) -> Option<&Row> {
        self.rows.iter().find(|r| r.id == id)
    }

    pub fn row_index(&self, id: &str) -> Option<usize> {
        self.rows.iter().position(|r| r.id == id)
    }

    pub fn view(&self, id: &str) -> Option<&View> {
        self.views.iter().find(|v| v.id == id)
    }

    pub fn view_mut(&mut self, id: &str) -> Option<&mut View> {
        self.views.iter_mut().find(|v| v.id == id)
    }

    /// The view shown: `activeViewId`, or the first one.
    pub fn active_view(&self) -> &View {
        self.active_view_id.as_deref().and_then(|id| self.view(id)).unwrap_or(&self.views[0])
    }

    /// The title property: the first one (the old app's choice everywhere).
    pub fn title_property(&self) -> &Property {
        &self.properties[0]
    }

    /// Properties shown by `view`, in property order (all of them when its list is empty).
    pub fn visible_properties(&self, view: &View) -> Vec<&Property> {
        if view.visible.is_empty() {
            return self.properties.iter().collect();
        }
        let v: Vec<&Property> = self.properties.iter().filter(|p| view.visible.contains(&p.id)).collect();
        if v.is_empty() { self.properties.iter().collect() } else { v }
    }

    /// The text of a row's title (first property), trimmed, without inline marks: a title that
    /// links to its page (`[Título](folio://open/<id>)`, from a Notion import) reads "Título".
    pub fn row_title(&self, row: &Row) -> String {
        let p = self.title_property();
        let raw = super::value::display(&super::value::sanitize(p, row.values.get(&p.id)));
        crate::parse_inline(&raw).into_iter().map(|s| s.text).collect::<String>().trim().to_string()
    }

    /// The page a row's title links to (`folio://open/<id>`), when it does.
    pub fn row_page(&self, row: &Row) -> Option<String> {
        let p = self.title_property();
        let raw = super::value::display(&super::value::sanitize(p, row.values.get(&p.id)));
        crate::parse_inline(&raw).into_iter().find_map(|s| s.link.as_deref().and_then(page_of_uri))
    }

    /// Call a row `title`. The page its title leads to stays, or becomes `page`.
    pub fn name_row(&mut self, id: &str, title: &str, page: Option<&str>) -> bool {
        let Some(row) = self.row(id) else { return false };
        let page = page.map(str::to_string).or_else(|| self.row_page(row));
        let prop = self.title_property().id.clone();
        let label = clean_label(title);
        let text = match page {
            Some(p) if !label.is_empty() => format!("[{label}](folio://open/{p})"),
            Some(p) => format!("folio://open/{p}"),
            None => label,
        };
        self.set_value(id, &prop, Value::String(text))
    }

    /// Every cell's text, for search and copying as text (`plainTextFromJson`).
    pub fn plain_text(&self) -> String {
        let mut out: Vec<String> = Vec::new();
        for row in &self.rows {
            // (a relation says ids)
            for p in self.properties.iter().filter(|p| p.ty != PropType::Relation) {
                match row.values.get(&p.id) {
                    None | Some(Value::Null) => {}
                    Some(Value::Array(a)) => out.extend(a.iter().map(|x| elem_string(x).trim().to_string()).filter(|s| !s.is_empty())),
                    Some(v) => {
                        let s = elem_string(v).trim().to_string();
                        let s = if p.ty == PropType::Place { super::geo::Place::parse(&s).map(|p| p.label()).unwrap_or(s) } else { s };
                        if !s.is_empty() {
                            out.push(s);
                        }
                    }
                }
            }
        }
        out.join(" ")
    }
}

/// The page id of a `folio://open/<id>` address (percent-decoded), else `None`.
pub fn page_of_uri(url: &str) -> Option<String> {
    let u = url.trim();
    let rest = u.get(..13).filter(|p| p.eq_ignore_ascii_case("folio://open/")).map(|_| &u[13..])?;
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(b) = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    let id = String::from_utf8(out).ok()?;
    (!id.trim().is_empty()).then_some(id)
}

/// `p_…`, `r_…`, `v_…` ids like the old app's.
pub fn new_id(prefix: &str) -> String {
    format!("{prefix}_{}", uuid::Uuid::new_v4())
}
