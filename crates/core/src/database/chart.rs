//! The chart view of a database: how it is set up, the figures it shows ([`read`]) and where every bar, slice and
//! word goes ([`scene`]). Nothing here paints: the app, the phone, the exported pages and the PDF paint the same scene.

use std::cmp::Ordering;

use folio_i18n::tr;
use serde_json::{Map, Value};

use super::model::{Database, PropType, Property, View, ViewType};
use super::query::resolve;
use super::value::{self, Ctx, civil_from_days, days_from_civil, display, is_empty_value, list_of, parse_date, parse_num};

macro_rules! kinds {
    ($(#[$doc:meta])* $ty:ident { $($v:ident = $s:literal),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $ty { $($v),* }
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

kinds!(ChartKind { Column = "column", Bar = "bar", Line = "line", Donut = "donut", Number = "number" });
kinds!(
    /// How the days of a date are put together.
    Step { Day = "day", Week = "week", Month = "month", Quarter = "quarter", Year = "year" }
);
kinds!(
    /// What is worked out of the rows of a group.
    Agg {
        Count = "count", Sum = "sum", Avg = "avg", Median = "median", Min = "min", Max = "max", Range = "range", Unique = "unique",
        Filled = "filled", Empty = "empty", PercentFilled = "percentFilled", PercentEmpty = "percentEmpty",
        Checked = "checked", Unchecked = "unchecked", PercentChecked = "percentChecked", PercentUnchecked = "percentUnchecked",
    }
);
kinds!(
    /// `Own`: that of the options, or that of the calendar.
    Order { Own = "own", High = "high", Low = "low", Az = "az", Za = "za" }
);
kinds!(
    /// How the parts of a column are told apart.
    Split { Stacked = "stacked", Percent = "percent", Beside = "beside" }
);
kinds!(Tall { Small = "small", Medium = "medium", Large = "large", Huge = "huge" });
kinds!(
    /// `Accent`: that of the app.
    Theme {
        Accent = "accent", Green = "green", Red = "red", Blue = "blue", Yellow = "yellow", Orange = "orange", Purple = "purple",
        Pink = "pink", Teal = "teal", Gray = "gray", Colorful = "colorful",
    }
);

impl ChartKind {
    pub fn label(self) -> &'static str {
        match self {
            ChartKind::Column => folio_i18n::tr_static!("editor-db-chart-column"),
            ChartKind::Bar => folio_i18n::tr_static!("editor-db-chart-bar"),
            ChartKind::Line => folio_i18n::tr_static!("editor-db-chart-line"),
            ChartKind::Donut => folio_i18n::tr_static!("editor-db-chart-donut"),
            ChartKind::Number => folio_i18n::tr_static!("editor-db-chart-number"),
        }
    }

    /// It has two axes.
    pub fn axes(self) -> bool {
        matches!(self, ChartKind::Column | ChartKind::Bar | ChartKind::Line)
    }
}

impl Step {
    pub fn label(self) -> &'static str {
        match self {
            Step::Day => folio_i18n::tr_static!("editor-db-chart-by-day"),
            Step::Week => folio_i18n::tr_static!("editor-db-chart-by-week"),
            Step::Month => folio_i18n::tr_static!("editor-db-chart-by-month"),
            Step::Quarter => folio_i18n::tr_static!("editor-db-chart-by-quarter"),
            Step::Year => folio_i18n::tr_static!("editor-db-chart-by-year"),
        }
    }

    /// The first day of the one `day` is in.
    fn start(self, day: i64) -> i64 {
        let (y, m, _) = civil_from_days(day);
        match self {
            Step::Day => day,
            // (1970-01-01 was a Thursday)
            Step::Week => day - (day + 3).rem_euclid(7),
            Step::Month => days_from_civil(y, m as i64, 1),
            Step::Quarter => days_from_civil(y, (m as i64 - 1) / 3 * 3 + 1, 1),
            Step::Year => days_from_civil(y, 1, 1),
        }
    }

    fn next(self, start: i64) -> i64 {
        let (y, m, _) = civil_from_days(start);
        match self {
            Step::Day => start + 1,
            Step::Week => start + 7,
            Step::Month => days_from_civil(y, m as i64 + 1, 1),
            Step::Quarter => days_from_civil(y, m as i64 + 3, 1),
            Step::Year => days_from_civil(y + 1, 1, 1),
        }
    }

    /// `with_year`: there are others of another year beside it.
    fn name(self, start: i64, with_year: bool) -> String {
        let (y, m, d) = civil_from_days(start);
        let month = folio_i18n::tr(MONTHS[m as usize - 1]);
        let short = match self {
            Step::Year => return y.to_string(),
            Step::Quarter => tr!("editor-db-chart-quarter", n = (m as i64 - 1) / 3 + 1),
            Step::Month => month,
            Step::Day | Step::Week => format!("{d} {month}"),
        };
        if with_year { format!("{short} {y}") } else { short }
    }
}

const MONTHS: [&str; 12] = [
    "common-month-short-1", "common-month-short-2", "common-month-short-3", "common-month-short-4", "common-month-short-5", "common-month-short-6",
    "common-month-short-7", "common-month-short-8", "common-month-short-9", "common-month-short-10", "common-month-short-11", "common-month-short-12",
];

impl Agg {
    pub fn label(self) -> &'static str {
        match self {
            Agg::Count => folio_i18n::tr_static!("editor-db-chart-agg-count"),
            Agg::Sum => folio_i18n::tr_static!("editor-db-chart-agg-sum"),
            Agg::Avg => folio_i18n::tr_static!("editor-db-chart-agg-avg"),
            Agg::Median => folio_i18n::tr_static!("editor-db-chart-agg-median"),
            Agg::Min => folio_i18n::tr_static!("editor-db-chart-agg-min"),
            Agg::Max => folio_i18n::tr_static!("editor-db-chart-agg-max"),
            Agg::Range => folio_i18n::tr_static!("editor-db-chart-agg-range"),
            Agg::Unique => folio_i18n::tr_static!("editor-db-chart-agg-unique"),
            Agg::Filled => folio_i18n::tr_static!("editor-db-chart-agg-filled"),
            Agg::Empty => folio_i18n::tr_static!("editor-db-chart-agg-empty"),
            Agg::PercentFilled => folio_i18n::tr_static!("editor-db-chart-agg-percent-filled"),
            Agg::PercentEmpty => folio_i18n::tr_static!("editor-db-chart-agg-percent-empty"),
            Agg::Checked => folio_i18n::tr_static!("editor-db-chart-agg-checked"),
            Agg::Unchecked => folio_i18n::tr_static!("editor-db-chart-agg-unchecked"),
            Agg::PercentChecked => folio_i18n::tr_static!("editor-db-chart-agg-percent-checked"),
            Agg::PercentUnchecked => folio_i18n::tr_static!("editor-db-chart-agg-percent-unchecked"),
        }
    }

    /// Whether it says something of a property of type `ty`.
    pub fn fits(self, ty: PropType) -> bool {
        let number = matches!(ty, PropType::Number | PropType::Formula | PropType::Rollup);
        match self {
            Agg::Count => false,
            Agg::Sum | Agg::Avg | Agg::Median | Agg::Min | Agg::Max | Agg::Range => number,
            Agg::Checked | Agg::Unchecked | Agg::PercentChecked | Agg::PercentUnchecked => ty == PropType::Checkbox,
            Agg::Unique => ty != PropType::Checkbox,
            Agg::Filled | Agg::Empty | Agg::PercentFilled | Agg::PercentEmpty => ty != PropType::Checkbox,
        }
    }

    fn percent(self) -> bool {
        matches!(self, Agg::PercentFilled | Agg::PercentEmpty | Agg::PercentChecked | Agg::PercentUnchecked)
    }

    /// It reads in the unit of its property (a sum of euros is in euros; how many there are, is not).
    fn in_unit(self) -> bool {
        matches!(self, Agg::Sum | Agg::Avg | Agg::Median | Agg::Min | Agg::Max | Agg::Range)
    }

    /// The whole is the sum of its parts: slices only make sense with these.
    pub fn adds_up(self) -> bool {
        matches!(self, Agg::Count | Agg::Sum | Agg::Filled | Agg::Empty | Agg::Checked | Agg::Unchecked)
    }

    fn of(self, vals: &[Value]) -> Option<f64> {
        let n = vals.len() as f64;
        let filled = vals.iter().filter(|v| !is_empty_value(v)).count() as f64;
        let checked = vals.iter().filter(|v| **v == Value::Bool(true)).count() as f64;
        let part = |x: f64| if n > 0. { Some(x * 100. / n) } else { None };
        let nums = || {
            let mut a: Vec<f64> = vals.iter().filter_map(|v| match v {
                Value::Number(n) => n.as_f64(),
                Value::String(s) => parse_num(s),
                _ => None,
            }).filter(|f| f.is_finite()).collect();
            a.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
            a
        };
        match self {
            Agg::Count => Some(n),
            Agg::Filled => Some(filled),
            Agg::Empty => Some(n - filled),
            Agg::PercentFilled => part(filled),
            Agg::PercentEmpty => part(n - filled),
            Agg::Checked => Some(checked),
            Agg::Unchecked => Some(n - checked),
            Agg::PercentChecked => part(checked),
            Agg::PercentUnchecked => part(n - checked),
            Agg::Unique => {
                let mut seen: Vec<String> = vals.iter().filter(|v| !is_empty_value(v)).flat_map(|v| if v.is_array() { list_of(v) } else { vec![display(v)] }).collect();
                seen.sort();
                seen.dedup();
                Some(seen.len() as f64)
            }
            Agg::Sum => Some(nums().iter().sum()),
            Agg::Avg => Some(nums()).filter(|a| !a.is_empty()).map(|a| a.iter().sum::<f64>() / a.len() as f64),
            Agg::Median => Some(nums()).filter(|a| !a.is_empty()).map(|a| if a.len() % 2 == 1 { a[a.len() / 2] } else { (a[a.len() / 2 - 1] + a[a.len() / 2]) / 2. }),
            Agg::Min => nums().first().copied(),
            Agg::Max => nums().last().copied(),
            Agg::Range => Some(nums()).filter(|a| !a.is_empty()).map(|a| a[a.len() - 1] - a[0]),
        }
    }
}

impl Order {
    pub fn label(self) -> &'static str {
        match self {
            Order::Own => folio_i18n::tr_static!("editor-db-chart-order-own"),
            Order::High => folio_i18n::tr_static!("editor-db-chart-order-high"),
            Order::Low => folio_i18n::tr_static!("editor-db-chart-order-low"),
            Order::Az => folio_i18n::tr_static!("editor-db-chart-order-az"),
            Order::Za => folio_i18n::tr_static!("editor-db-chart-order-za"),
        }
    }
}

impl Split {
    pub fn label(self) -> &'static str {
        match self {
            Split::Stacked => folio_i18n::tr_static!("editor-db-chart-stacked"),
            Split::Percent => folio_i18n::tr_static!("editor-db-chart-percent"),
            Split::Beside => folio_i18n::tr_static!("editor-db-chart-beside"),
        }
    }
}

impl Tall {
    pub fn label(self) -> &'static str {
        match self {
            Tall::Small => folio_i18n::tr_static!("editor-db-chart-small"),
            Tall::Medium => folio_i18n::tr_static!("editor-db-chart-medium"),
            Tall::Large => folio_i18n::tr_static!("editor-db-chart-large"),
            Tall::Huge => folio_i18n::tr_static!("editor-db-chart-huge"),
        }
    }

    fn px(self) -> f32 {
        match self {
            Tall::Small => 150.,
            Tall::Medium => 210.,
            Tall::Large => 290.,
            Tall::Huge => 380.,
        }
    }
}

impl Theme {
    pub fn label(self) -> &'static str {
        match self {
            Theme::Accent => folio_i18n::tr_static!("editor-db-chart-color-accent"),
            Theme::Green => folio_i18n::tr_static!("editor-db-chart-color-green"),
            Theme::Red => folio_i18n::tr_static!("editor-db-chart-color-red"),
            Theme::Blue => folio_i18n::tr_static!("editor-db-chart-color-blue"),
            Theme::Yellow => folio_i18n::tr_static!("editor-db-chart-color-yellow"),
            Theme::Orange => folio_i18n::tr_static!("editor-db-chart-color-orange"),
            Theme::Purple => folio_i18n::tr_static!("editor-db-chart-color-purple"),
            Theme::Pink => folio_i18n::tr_static!("editor-db-chart-color-pink"),
            Theme::Teal => folio_i18n::tr_static!("editor-db-chart-color-teal"),
            Theme::Gray => folio_i18n::tr_static!("editor-db-chart-color-gray"),
            Theme::Colorful => folio_i18n::tr_static!("editor-db-chart-color-colorful"),
        }
    }
}

/// A line across the chart: a target, a limit.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub value: f64,
    pub label: String,
}

/// How a chart view is set up (`chart` in the stored view).
#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub kind: ChartKind,
    /// The property its slices, columns or points are of.
    pub x: Option<String>,
    pub step: Step,
    /// What is worked out, and of which property (none for how many rows there are).
    pub agg: Agg,
    pub y: Option<String>,
    pub order: Order,
    /// Each column in parts, one for each value of this property.
    pub by: Option<String>,
    pub split: Split,
    pub theme: Theme,
    pub tall: Tall,
    pub legend: bool,
    /// The figures over the columns, or the percentages in the slices.
    pub labels: bool,
    /// The options no row has, too.
    pub all: bool,
    pub running: bool,
    pub smooth: bool,
    pub axis_names: bool,
    pub marks: Vec<Mark>,
    pub caption: String,
    pub extra: Map<String, Value>,
}

impl Default for Chart {
    fn default() -> Self {
        Self {
            kind: ChartKind::Column,
            x: None,
            step: Step::Month,
            agg: Agg::Count,
            y: None,
            order: Order::Own,
            by: None,
            split: Split::Stacked,
            theme: Theme::Accent,
            tall: Tall::Medium,
            legend: true,
            labels: true,
            all: false,
            running: false,
            smooth: false,
            axis_names: false,
            marks: Vec::new(),
            caption: String::new(),
            extra: Map::new(),
        }
    }
}

const KEYS: &[&str] = &["kind", "x", "step", "agg", "y", "order", "by", "split", "theme", "tall", "legend", "labels", "all", "running", "smooth", "axisNames", "marks", "caption"];

impl Chart {
    pub(super) fn from_json(m: &Map<String, Value>) -> Self {
        let d = Chart::default();
        let s = |k: &str| m.get(k).and_then(Value::as_str);
        let b = |k: &str, d: bool| m.get(k).and_then(Value::as_bool).unwrap_or(d);
        // (a value of a newer version goes back as it came: `extra` wins when it is written)
        let mut extra: Map<String, Value> = m.iter().filter(|(k, _)| !KEYS.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
        macro_rules! one {
            ($ty:ident, $k:literal, $d:expr) => {
                match s($k) {
                    None => $d,
                    Some(v) => $ty::from_stored(v).unwrap_or_else(|| {
                        extra.insert($k.into(), v.into());
                        $d
                    }),
                }
            };
        }
        Self {
            kind: one!(ChartKind, "kind", d.kind),
            x: s("x").map(str::to_string),
            step: one!(Step, "step", d.step),
            agg: one!(Agg, "agg", d.agg),
            y: s("y").map(str::to_string),
            order: one!(Order, "order", d.order),
            by: s("by").map(str::to_string),
            split: one!(Split, "split", d.split),
            theme: one!(Theme, "theme", d.theme),
            tall: one!(Tall, "tall", d.tall),
            legend: b("legend", d.legend),
            labels: b("labels", d.labels),
            all: b("all", d.all),
            running: b("running", d.running),
            smooth: b("smooth", d.smooth),
            axis_names: b("axisNames", d.axis_names),
            marks: m.get("marks").and_then(Value::as_array).into_iter().flatten().filter_map(|k| Some(Mark { value: k["value"].as_f64()?, label: k["label"].as_str().unwrap_or("").into() })).collect(),
            caption: s("caption").unwrap_or("").into(),
            extra,
        }
    }

    pub(super) fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("kind".into(), self.kind.stored().into());
        for (k, v) in [("x", &self.x), ("y", &self.y), ("by", &self.by)] {
            if let Some(v) = v {
                m.insert(k.into(), v.clone().into());
            }
        }
        for (k, v) in [("step", self.step.stored()), ("agg", self.agg.stored()), ("order", self.order.stored()), ("split", self.split.stored()), ("theme", self.theme.stored()), ("tall", self.tall.stored())] {
            m.insert(k.into(), v.into());
        }
        for (k, v) in [("legend", self.legend), ("labels", self.labels), ("all", self.all), ("running", self.running), ("smooth", self.smooth), ("axisNames", self.axis_names)] {
            m.insert(k.into(), v.into());
        }
        if !self.marks.is_empty() {
            m.insert("marks".into(), Value::Array(self.marks.iter().map(|k| serde_json::json!({"value": k.value, "label": k.label})).collect()));
        }
        if !self.caption.is_empty() {
            m.insert("caption".into(), self.caption.clone().into());
        }
        m.extend(self.extra.clone());
        Value::Object(m)
    }

    /// Set up from the properties there are: what comes by options or days, and the sum of the first number.
    pub(super) fn fill(&mut self, db: &Database) {
        let has = |p: &Option<String>| p.as_deref().is_some_and(|p| db.property(p).is_some());
        let first = |t: PropType| db.properties.iter().find(|p| p.ty == t);
        if !has(&self.x) {
            let by = first(PropType::Select).or_else(|| first(PropType::MultiSelect));
            let day = first(PropType::Date);
            let to = by.or(day).or_else(|| first(PropType::Checkbox)).unwrap_or(db.title_property());
            self.x = Some(to.id.clone());
            (self.kind, self.order) = if by.is_some() { (ChartKind::Donut, Order::High) } else { (ChartKind::Column, Order::Own) };
            if let Some(n) = first(PropType::Number) {
                (self.agg, self.y) = (Agg::Sum, Some(n.id.clone()));
            }
        }
    }

    /// The property that is measured, if what is worked out needs one and has it.
    fn measured<'a>(&self, db: &'a Database) -> Option<&'a Property> {
        self.y.as_deref().and_then(|y| db.property(y)).filter(|_| self.agg != Agg::Count)
    }

    /// `Suma de Importe`.
    pub fn says(&self, db: &Database) -> String {
        match self.measured(db) {
            Some(p) => tr!("editor-db-chart-of", what = self.agg.label(), of = p.name.as_str()),
            None => Agg::Count.label().to_string(),
        }
    }
}

// ---------------------------------------------------------------------------------- the options

kinds!(
    /// What can be set up, in the order it is shown. The reference lines and the caption are written, not chosen.
    What {
        Kind = "kind", X = "x", Agg = "agg", Y = "y", Order = "order", By = "by", Split = "split", Theme = "theme", Tall = "tall",
        Legend = "legend", Labels = "labels", All = "all", Running = "running", Smooth = "smooth", Names = "names",
    }
);

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub id: String,
    pub label: String,
    /// It is a property, of this type.
    pub ty: Option<PropType>,
}

/// One of the options a chart has as it is now: a choice of several or, without any, a switch.
#[derive(Clone, Debug, PartialEq)]
pub struct Opt {
    pub what: What,
    pub label: String,
    pub choices: Vec<Choice>,
    /// The id of the one chosen («» if none), or «1» of a switch that is on.
    pub now: String,
}

impl Opt {
    /// What is chosen, in words.
    pub fn says(&self) -> String {
        self.choices.iter().find(|c| c.id == self.now).map_or_else(|| "—".into(), |c| c.label.clone())
    }

    pub fn on(&self) -> bool {
        self.now == "1"
    }
}

impl Chart {
    pub fn options(&self, db: &Database) -> Vec<Opt> {
        let one = |id: &str, label: &str| Choice { id: id.into(), label: label.into(), ty: None };
        let prop = |p: &Property| Choice { id: p.id.clone(), label: p.name.clone(), ty: Some(p.ty) };
        let (axes, number) = (self.kind.axes(), self.kind == ChartKind::Number);
        let of = |id: &Option<String>| id.as_deref().and_then(|x| db.property(x));
        let x = of(&self.x);
        let mut out = Vec::new();
        for &what in What::ALL {
            let (label, choices, now): (String, Vec<Choice>, String) = match what {
                What::Kind => (tr!("editor-db-ui-chart-kind"), ChartKind::ALL.iter().map(|k| one(k.stored(), k.label())).collect(), self.kind.stored().into()),
                What::X if !number => {
                    let all = db.properties.iter().flat_map(|p| match p.ty {
                        PropType::Date => Step::ALL.iter().map(|s| Choice { id: format!("{}@{}", p.id, s.stored()), label: format!("{} · {}", p.name, s.label().to_lowercase()), ty: Some(p.ty) }).collect(),
                        _ => vec![prop(p)],
                    });
                    let now = x.map(|p| if p.ty == PropType::Date { format!("{}@{}", p.id, self.step.stored()) } else { p.id.clone() });
                    (if axes { tr!("editor-db-ui-chart-axis") } else { tr!("editor-db-ui-chart-slices") }, all.collect(), now.unwrap_or_default())
                }
                What::Agg => {
                    let some = Agg::ALL.iter().filter(|a| **a == Agg::Count || db.properties.iter().any(|p| a.fits(p.ty)));
                    (tr!("editor-db-ui-chart-value"), some.map(|a| one(a.stored(), a.label())).collect(), self.agg.stored().into())
                }
                What::Y if self.agg != Agg::Count => (tr!("editor-db-ui-chart-what"), db.properties.iter().filter(|p| self.agg.fits(p.ty)).map(prop).collect(), of(&self.y).map(|p| p.id.clone()).unwrap_or_default()),
                What::Order if !number => (tr!("editor-db-ui-chart-order"), Order::ALL.iter().map(|o| one(o.stored(), o.label())).collect(), self.order.stored().into()),
                What::By if axes => {
                    let none = one("", &tr!("editor-db-ui-chart-nothing"));
                    let some = db.properties.iter().filter(|p| !matches!(p.ty, PropType::Files | PropType::Number)).map(prop);
                    (tr!("editor-db-ui-chart-split"), std::iter::once(none).chain(some).collect(), of(&self.by).map(|p| p.id.clone()).unwrap_or_default())
                }
                What::Split if axes && self.kind != ChartKind::Line && of(&self.by).is_some() => (tr!("editor-db-ui-chart-parts"), Split::ALL.iter().map(|s| one(s.stored(), s.label())).collect(), self.split.stored().into()),
                What::Theme if !number => (tr!("editor-db-ui-chart-color"), Theme::ALL.iter().map(|t| one(t.stored(), t.label())).collect(), self.theme.stored().into()),
                What::Tall if !number => (tr!("editor-db-ui-chart-size"), Tall::ALL.iter().map(|t| one(t.stored(), t.label())).collect(), self.tall.stored().into()),
                What::Legend if self.kind == ChartKind::Donut || axes && of(&self.by).is_some() => (tr!("editor-db-ui-chart-legend"), Vec::new(), flag(self.legend)),
                What::Labels if !number => (tr!("editor-db-ui-chart-labels"), Vec::new(), flag(self.labels)),
                What::All if axes && x.is_some_and(|p| matches!(p.ty, PropType::Select | PropType::MultiSelect)) => (tr!("editor-db-ui-chart-all"), Vec::new(), flag(self.all)),
                What::Running if axes => (tr!("editor-db-ui-chart-running"), Vec::new(), flag(self.running)),
                What::Smooth if self.kind == ChartKind::Line => (tr!("editor-db-ui-chart-smooth"), Vec::new(), flag(self.smooth)),
                What::Names if axes => (tr!("editor-db-ui-chart-names"), Vec::new(), flag(self.axis_names)),
                _ => continue,
            };
            out.push(Opt { what, label, choices, now });
        }
        out
    }
}

fn flag(on: bool) -> String {
    if on { "1" } else { "" }.into()
}

impl Database {
    /// Choose `to` (the id of a [`Choice`]; «1» or «» of a switch) for an option of the chart of a view.
    pub fn set_chart_option(&mut self, view: &str, what: What, to: &str) -> bool {
        let Some(was) = self.view(view).map(|v| v.chart.clone()) else { return false };
        let mut c = was.clone();
        let has = |id: &str| self.property(id).is_some();
        let on = to == "1";
        match what {
            What::Kind => c.kind = ChartKind::from_stored(to).unwrap_or(c.kind),
            What::X => {
                let (id, step) = to.rsplit_once('@').and_then(|(id, s)| Some((id, Step::from_stored(s)?))).map_or((to, None), |(id, s)| (id, Some(s)));
                if has(id) {
                    c.x = Some(id.into());
                    // (days go by the calendar, not by their size)
                    if let Some(s) = step {
                        (c.step, c.order) = (s, Order::Own);
                    }
                }
            }
            What::Agg => {
                if let Some(a) = Agg::from_stored(to) {
                    c.agg = a;
                    let fits = |p: &&Property| a.fits(p.ty);
                    if a != Agg::Count && !c.y.as_deref().and_then(|y| self.property(y)).is_some_and(|p| a.fits(p.ty)) {
                        c.y = self.properties.iter().find(fits).map(|p| p.id.clone());
                    }
                }
            }
            What::Y => c.y = Some(to.to_string()).filter(|t| has(t)).or(c.y),
            What::Order => c.order = Order::from_stored(to).unwrap_or(c.order),
            What::By => {
                c.by = Some(to.to_string()).filter(|t| has(t));
                // (shades of one colour do not tell the parts apart as well)
                if c.by.is_some() && c.theme == Theme::Accent {
                    c.theme = Theme::Colorful;
                }
            }
            What::Split => c.split = Split::from_stored(to).unwrap_or(c.split),
            What::Theme => c.theme = Theme::from_stored(to).unwrap_or(c.theme),
            What::Tall => c.tall = Tall::from_stored(to).unwrap_or(c.tall),
            What::Legend => c.legend = on,
            What::Labels => c.labels = on,
            What::All => c.all = on,
            What::Running => c.running = on,
            What::Smooth => c.smooth = on,
            What::Names => c.axis_names = on,
        }
        let changed = c != was;
        if let Some(v) = self.view_mut(view).filter(|_| changed) {
            v.chart = c;
        }
        changed
    }

    /// What «Gráfico» puts in a page: a table of amounts by option, with its chart in front.
    pub fn with_chart() -> Self {
        let mut db = Self::empty();
        let mut tag = Property::new("p_tag", &tr!("editor-db-chart-new-tag"), PropType::Select);
        tag.options = (1..=3).map(|n| tr!("editor-db-chart-new-option", n = n)).collect();
        db.properties = vec![Property::new("p_title", &tr!("editor-db-default-name"), PropType::Text), tag, Property::new("p_amount", &tr!("editor-db-chart-new-amount"), PropType::Number)];
        db.views = vec![View::new("v_chart", ViewType::Chart.label(), ViewType::Chart), View::new("v_table", ViewType::Table.label(), ViewType::Table)];
        db.active_view_id = Some("v_chart".into());
        let mut c = Chart::default();
        c.fill(&db);
        db.views[0].chart = c;
        db
    }
}

// ---------------------------------------------------------------------------------- the figures

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// The value its rows have ("" for those without any); that of the rest together, [`REST`].
    pub key: String,
    pub name: String,
    pub value: f64,
    /// One for each of [`Figures::series`].
    pub parts: Vec<f64>,
    /// Its rows (indices in the database).
    pub rows: Vec<usize>,
    /// Its place in the property, whatever is shown: a filter does not change the colour of the others.
    pub tone: usize,
}

pub const REST: &str = "\u{1}rest";

#[derive(Clone, Debug, PartialEq)]
pub struct Serie {
    pub name: String,
    pub tone: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Figures {
    pub groups: Vec<Group>,
    /// Empty when the columns are in one piece.
    pub series: Vec<Serie>,
    /// Of all the rows together.
    pub total: f64,
    /// Its unit («€», «%»), if it has one.
    pub unit: Option<String>,
    pub says: String,
    /// The name of what is along the axis.
    pub along: String,
}

/// More slices than this and the last ones go together.
const MAX_SLICES: usize = 8;
const MAX_GROUPS: usize = 60;

pub(super) struct Bin {
    pub key: String,
    pub name: String,
    pub rows: Vec<usize>,
    tone: usize,
}

/// `agg` of the values of `p`, as it reads.
pub(super) fn figure(agg: Agg, p: &Property, vals: &[Value]) -> String {
    let unit = if agg.percent() { Some("%") } else { p.unit.as_deref().filter(|_| agg.in_unit()) };
    let some = agg.in_unit() && vals.iter().any(|v| v.as_f64().is_some_and(|f| f.fract().abs() > 1e-9));
    agg.of(vals).map(|v| value::pretty_with(v, unit, some)).unwrap_or_default()
}

pub(super) fn bins(db: &Database, p: &Property, step: Step, all: bool, rows: &[usize], ctx: Ctx) -> Vec<Bin> {
    if p.ty == PropType::Date {
        let mut days: Vec<(i64, Vec<usize>)> = Vec::new();
        let mut none = Vec::new();
        for &i in rows {
            let day = resolve(db, &db.rows[i], p, ctx).ok().and_then(|v| parse_date(&display(&v))).map(|d| step.start(d.day()));
            match day {
                None => none.push(i),
                Some(d) => match days.iter_mut().find(|x| x.0 == d) {
                    Some(x) => x.1.push(i),
                    None => days.push((d, vec![i])),
                },
            }
        }
        days.sort_by_key(|d| d.0);
        // The empty ones in between are there too: a month without anything is a zero, not a month less.
        if let (Some(a), Some(b)) = (days.first().map(|d| d.0), days.last().map(|d| d.0)) {
            let (mut full, mut d) = (Vec::new(), a);
            while d <= b && full.len() <= MAX_GROUPS {
                full.push((d, days.iter().find(|x| x.0 == d).map(|x| x.1.clone()).unwrap_or_default()));
                d = step.next(d);
            }
            if full.len() <= MAX_GROUPS {
                days = full;
            }
        }
        let year = |d: i64| civil_from_days(d).0;
        let years = days.first().zip(days.last()).is_some_and(|(a, b)| year(a.0) != year(b.0));
        let mut out: Vec<Bin> = days.into_iter().enumerate().map(|(n, (d, rows))| Bin { key: value::DateTime::from_day(d).iso_date(), name: step.name(d, years), rows, tone: n }).collect();
        if !none.is_empty() {
            out.push(Bin { key: String::new(), name: tr!("editor-db-chart-without"), rows: none, tone: out.len() });
        }
        return out;
    }
    let mut out: Vec<Bin> = Vec::new();
    if matches!(p.ty, PropType::Select | PropType::MultiSelect) {
        out.extend(p.options.iter().enumerate().map(|(n, o)| Bin { key: o.clone(), name: o.clone(), rows: Vec::new(), tone: n }));
    }
    for &i in rows {
        let v = resolve(db, &db.rows[i], p, ctx).unwrap_or(Value::Null);
        let mut keys = match &v {
            v if is_empty_value(v) => vec![String::new()],
            Value::Array(_) => list_of(&v),
            v => vec![display(v).trim().to_string()],
        };
        keys.dedup();
        for key in keys {
            match out.iter_mut().find(|b| b.key == key) {
                Some(b) => b.rows.push(i),
                None => {
                    let read = |s: &str| crate::parse_inline(s).into_iter().map(|s| s.text).collect::<String>();
                    let name = match p.ty {
                        _ if key.is_empty() => tr!("editor-db-chart-without"),
                        PropType::Relation => db.row(&key).map(|r| read(&db.row_title(r))).filter(|t| !t.is_empty()).unwrap_or_else(|| tr!("common-untitled")),
                        _ => read(&key),
                    };
                    let tone = out.len();
                    out.push(Bin { key, name, rows: vec![i], tone });
                }
            }
        }
    }
    out.retain(|b| all || !b.rows.is_empty());
    out
}

/// The figures of `view` for `rows` (those it shows).
pub fn read(db: &Database, view: &View, rows: &[usize], ctx: Ctx) -> Figures {
    let c = &view.chart;
    let measured = c.measured(db);
    let agg = if measured.is_some() { c.agg } else { Agg::Count };
    let of = |rows: &[usize]| -> f64 {
        let vals: Vec<Value> = rows.iter().map(|&i| measured.map(|p| resolve(db, &db.rows[i], p, ctx).unwrap_or(Value::Null)).unwrap_or(Value::Null)).collect();
        agg.of(&vals).unwrap_or(0.)
    };
    let along = c.x.as_deref().and_then(|x| db.property(x));
    let mut out = Figures {
        groups: Vec::new(),
        series: Vec::new(),
        total: of(rows),
        unit: if agg.percent() { Some("%".into()) } else { measured.filter(|_| agg.in_unit()).and_then(|p| p.unit.clone()) },
        says: c.says(db),
        along: along.map(|p| p.name.clone()).unwrap_or_default(),
    };
    let Some(along) = along.filter(|_| c.kind != ChartKind::Number) else { return out };
    let mut groups: Vec<Group> = bins(db, along, c.step, c.all, rows, ctx).into_iter().map(|b| Group { value: of(&b.rows), key: b.key, name: b.name, parts: Vec::new(), rows: b.rows, tone: b.tone }).collect();
    let by = |a: f64, b: f64| b.partial_cmp(&a).unwrap_or(Ordering::Equal);
    match c.order {
        Order::Own => {}
        Order::High => groups.sort_by(|a, b| by(a.value, b.value)),
        Order::Low => groups.sort_by(|a, b| by(b.value, a.value)),
        // (days go by the calendar: «abril» is not before «enero»)
        Order::Az | Order::Za => {
            if along.ty != PropType::Date {
                groups.sort_by_cached_key(|g| (g.key.is_empty(), g.name.to_lowercase()));
            }
            if c.order == Order::Za {
                groups.reverse();
            }
        }
    }
    if c.kind == ChartKind::Donut {
        groups.retain(|g| g.value > 0.);
    }
    let most = if c.kind == ChartKind::Donut { MAX_SLICES } else { MAX_GROUPS };
    if groups.len() > most {
        // (the smallest ones of a ring; elsewhere, the last ones)
        if c.kind == ChartKind::Donut && c.order != Order::High {
            let mut by_size: Vec<usize> = (0..groups.len()).collect();
            by_size.sort_by(|&a, &b| by(groups[a].value, groups[b].value));
            let small: Vec<usize> = by_size.split_off(most - 1);
            let (mut keep, mut rest) = (Vec::new(), Vec::new());
            for (n, g) in groups.into_iter().enumerate() {
                if small.contains(&n) { rest.push(g) } else { keep.push(g) }
            }
            keep.extend(rest);
            groups = keep;
        }
        let tail = groups.split_off(most - 1);
        let mut rows: Vec<usize> = tail.iter().flat_map(|g| g.rows.clone()).collect();
        rows.sort_unstable();
        rows.dedup();
        let value = if agg.adds_up() { tail.iter().map(|g| g.value).sum() } else { of(&rows) };
        groups.push(Group { key: REST.into(), name: tr!("editor-db-chart-rest"), value, parts: Vec::new(), rows, tone: usize::MAX });
    }
    if let Some(p) = c.by.as_deref().and_then(|p| db.property(p)).filter(|_| c.kind.axes()) {
        let mut all = bins(db, p, c.step, false, rows, ctx);
        if all.len() > MAX_SLICES {
            let mut order: Vec<usize> = (0..all.len()).collect();
            order.sort_by_key(|&i| std::cmp::Reverse(all[i].rows.len()));
            let small = order.split_off(MAX_SLICES - 1);
            let mut rest = Bin { key: REST.into(), name: tr!("editor-db-chart-rest"), rows: Vec::new(), tone: usize::MAX };
            let mut n = 0;
            all.retain_mut(|b| {
                n += 1;
                let gone = small.contains(&(n - 1));
                if gone {
                    rest.rows.append(&mut b.rows);
                }
                !gone
            });
            all.push(rest);
        }
        for g in &mut groups {
            g.parts = all.iter().map(|s| of(&g.rows.iter().copied().filter(|i| s.rows.contains(i)).collect::<Vec<_>>())).collect();
        }
        out.series = all.into_iter().map(|b| Serie { name: b.name, tone: b.tone }).collect();
    }
    if c.running && c.kind.axes() {
        for n in 1..groups.len() {
            let before = groups[n - 1].clone();
            groups[n].value += before.value;
            groups[n].parts.iter_mut().zip(before.parts).for_each(|(a, b)| *a += b);
        }
    }
    out.groups = groups;
    out
}

impl Figures {
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    pub fn say(&self, v: f64) -> String {
        // (one with cents, all of them: they are read one under the other)
        let some = self.groups.iter().any(|g| g.value.fract().abs() > 1e-9 || g.parts.iter().any(|p| p.fract().abs() > 1e-9));
        value::pretty_with(v, self.unit.as_deref(), some)
    }

    /// What is read over a group: its name, its value and, of a ring, how much of it.
    pub fn tip(&self, c: &Chart, at: At) -> String {
        let Some(g) = self.groups.get(at.group) else { return String::new() };
        if let Some((s, v)) = at.serie.and_then(|s| Some((self.series.get(s)?, g.parts.get(s)?))) {
            return format!("{} · {} · {}", g.name, s.name, self.say(*v));
        }
        let whole: f64 = self.groups.iter().map(|g| g.value).sum();
        if c.kind == ChartKind::Donut && whole > 0. {
            return format!("{} · {} · {}", g.name, self.say(g.value), value::pretty_num((g.value * 100. / whole).round(), Some("%")));
        }
        format!("{} · {}", g.name, self.say(g.value))
    }
}

// ------------------------------------------------------------------------------------ colours

pub type Rgb = [u8; 3];

/// Eight that are told apart next to each other, also by who does not see all the colours (checked with the validator of
/// the mock-up: `crates/ui/mockup/diseno/`). The order is part of it.
const LIGHT: [Rgb; 8] = [[0x5e, 0x7a, 0x2e], [0x3f, 0x7f, 0xb0], [0xd0, 0x8a, 0x24], [0x8a, 0x5f, 0xb5], [0x0f, 0x9a, 0x86], [0xc0, 0x50, 0x3a], [0x5a, 0x68, 0xc4], [0xc2, 0x58, 0x8e]];
const DARK: [Rgb; 8] = [[0x7f, 0x9f, 0x45], [0x4d, 0x90, 0xc4], [0xcf, 0x8a, 0x2a], [0x9f, 0x78, 0xcf], [0x1f, 0xa8, 0x92], [0xd2, 0x64, 0x4c], [0x74, 0x80, 0xdc], [0xd0, 0x69, 0x9c]];

/// What the colours are mixed with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    pub accent: Rgb,
    pub dark: bool,
}

impl Paint {
    /// For what is printed or read outside of Folio.
    pub const PAPER: Paint = Paint { accent: LIGHT[0], dark: false };
}

fn mix(a: Rgb, b: Rgb, k: f32) -> Rgb {
    std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * k).round() as u8)
}

/// The colour of a theme by itself (a column, its dot in the menu).
pub fn base(theme: Theme, p: Paint) -> Rgb {
    let set = if p.dark { DARK } else { LIGHT };
    match theme {
        Theme::Accent | Theme::Colorful => p.accent,
        Theme::Green => set[0],
        Theme::Blue => set[1],
        Theme::Yellow => set[2],
        Theme::Purple => set[3],
        Theme::Teal => set[4],
        Theme::Red => if p.dark { [0xc9, 0x5a, 0x43] } else { [0xb0, 0x49, 0x2f] },
        Theme::Orange => if p.dark { [0xd9, 0x7a, 0x3c] } else { [0xc4, 0x66, 0x22] },
        Theme::Pink => set[7],
        Theme::Gray => if p.dark { [0x9a, 0x9b, 0x92] } else { [0x74, 0x75, 0x6c] },
    }
}

/// The colour of one of `n`: another hue each, or the same from the strongest to the faintest.
fn tone(theme: Theme, p: Paint, i: usize, n: usize, tone: usize) -> Rgb {
    let gray = base(Theme::Gray, p);
    if tone == usize::MAX {
        return mix(gray, if p.dark { [0, 0, 0] } else { [255; 3] }, 0.35);
    }
    if theme == Theme::Colorful {
        let set = if p.dark { DARK } else { LIGHT };
        // (the ones after the eighth, fainter: they are never the same as another)
        return if tone < 8 { set[tone] } else { mix(set[tone % 8], if p.dark { [0x18, 0x19, 0x17] } else { [255; 3] }, 0.4) };
    }
    let k = if n < 2 { 0.35 } else { i as f32 / (n - 1).max(3) as f32 };
    let b = base(theme, p);
    // From stronger than itself (-0.35) to almost the paper (0.68).
    let at = -0.35 + 1.03 * k.min(1.);
    match (at < 0., p.dark) {
        (true, false) => mix(b, [0; 3], -at),
        (true, true) => mix(b, [255; 3], -at),
        (false, false) => mix(b, [255; 3], at),
        (false, true) => mix(b, [0x18, 0x19, 0x17], at),
    }
}

// ----------------------------------------------------------------------------------- the scene

/// What a shape is of: a group and, in it, a part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct At {
    pub group: usize,
    pub serie: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    /// A figure to look at.
    Strong,
    /// Names, axes.
    Soft,
    /// The hairlines of the axis.
    Grid,
    Is(Rgb),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Middle,
    Right,
}

/// In pixels, from the top left corner. Angles are parts of a turn, from the top and clockwise.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Slice { x: f32, y: f32, outer: f32, inner: f32, from: f32, to: f32, rgb: Rgb, at: At },
    /// `round`: the radius of its corners, top left, top right, bottom right, bottom left. It grows from `base`: a
    /// height (`up`) or a distance from the left.
    Block { x: f32, y: f32, w: f32, h: f32, round: [f32; 4], base: f32, up: bool, rgb: Rgb, at: Option<At> },
    Line { points: Vec<(f32, f32)>, width: f32, ink: Ink, dashed: bool, base: Option<f32> },
    Area { points: Vec<(f32, f32)>, base: f32, rgb: Rgb },
    Dot { x: f32, y: f32, r: f32, rgb: Rgb, at: At, base: f32 },
    /// `y`: the middle of the line. `serif`: a figure in the letter of the titles.
    Text { x: f32, y: f32, text: String, size: f32, serif: bool, ink: Ink, side: Side, at: Option<At> },
}

#[derive(Clone, Debug, PartialEq)]
struct Zone {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    at: At,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub width: f32,
    pub height: f32,
    pub shapes: Vec<Shape>,
    zones: Vec<Zone>,
}

const SMALL: f32 = 12.;
const NAME: f32 = 13.;
const ROW: f32 = 24.;

/// About how wide it is (Inter: a painter that needs more precision measures it itself).
fn wide(s: &str, size: f32) -> f32 {
    s.chars().map(|c| match c {
        'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | '\'' | '|' | '!' => 0.29,
        ' ' | '\u{a0}' | 'f' | 't' | 'r' | '(' | ')' | '-' | '·' => 0.38,
        'm' | 'w' | 'M' | 'W' | '%' | '@' | '€' => 0.86,
        c if c.is_ascii_uppercase() => 0.7,
        c if (c as u32) > 0x2e80 => 1.05,
        _ => 0.6,
    }).sum::<f32>() * size
}

fn fit(s: &str, size: f32, w: f32) -> String {
    if wide(s, size) <= w {
        return s.to_string();
    }
    let mut out = String::new();
    for c in s.chars() {
        out.push(c);
        if wide(&out, size) + size * 0.86 > w {
            out.pop();
            break;
        }
    }
    let out = out.trim_end();
    if out.is_empty() { String::new() } else { format!("{out}…") }
}

/// Round figures from the lowest to the highest, both inside: `0, 500, 1000`.
fn ticks(lo: f64, hi: f64, most: usize) -> Vec<f64> {
    let span = (hi - lo).max(f64::MIN_POSITIVE);
    let rough = span / most.max(1) as f64;
    let mag = 10f64.powf(rough.log10().floor());
    let step = [1., 2., 2.5, 5., 10.].iter().map(|k| k * mag).find(|s| *s >= rough * 0.999).unwrap_or(mag * 10.);
    let (a, b) = ((lo / step).floor() as i64, (hi / step - 1e-9).ceil() as i64);
    (a..=b.max(a + 1)).map(|i| i as f64 * step).collect()
}

/// A line that goes through all its points without going over them (Fritsch–Carlson).
fn curve(p: &[(f32, f32)]) -> Vec<(f32, f32)> {
    if p.len() < 3 {
        return p.to_vec();
    }
    let d: Vec<f32> = p.windows(2).map(|w| (w[1].1 - w[0].1) / (w[1].0 - w[0].0).max(0.001)).collect();
    let mut m: Vec<f32> = (0..p.len()).map(|i| if i == 0 { d[0] } else if i == d.len() { d[i - 1] } else if d[i - 1] * d[i] <= 0. { 0. } else { (d[i - 1] + d[i]) / 2. }).collect();
    for i in 0..d.len() {
        if d[i] == 0. {
            (m[i], m[i + 1]) = (0., 0.);
            continue;
        }
        let (a, b) = (m[i] / d[i], m[i + 1] / d[i]);
        let s = a * a + b * b;
        if s > 9. {
            let t = 3. / s.sqrt();
            (m[i], m[i + 1]) = (t * a * d[i], t * b * d[i]);
        }
    }
    let mut out = vec![p[0]];
    for i in 0..d.len() {
        let h = p[i + 1].0 - p[i].0;
        for k in 1..=10 {
            let t = k as f32 / 10.;
            let (t2, t3) = (t * t, t * t * t);
            let y = (2. * t3 - 3. * t2 + 1.) * p[i].1 + (t3 - 2. * t2 + t) * h * m[i] + (-2. * t3 + 3. * t2) * p[i + 1].1 + (t3 - t2) * h * m[i + 1];
            out.push((p[i].0 + h * t, y));
        }
    }
    out
}

/// White or near black, whichever is read over `c`.
fn over(c: Rgb) -> Rgb {
    let l = |v: u8| (v as f32 / 255.).powf(2.2);
    if 0.2126 * l(c[0]) + 0.7152 * l(c[1]) + 0.0722 * l(c[2]) > 0.36 { [0x17, 0x18, 0x14] } else { [255; 3] }
}

/// Everything there is to paint, in a width of `w`; how tall it is comes in it.
pub fn scene(f: &Figures, c: &Chart, w: f32, p: Paint) -> Scene {
    let w = w.max(120.);
    let mut s = Scene { width: w, ..Default::default() };
    let whole = |x: usize| At { group: x, serie: None };
    let text = |x: f32, y: f32, text: String, size: f32, ink: Ink, side: Side, at: Option<At>| Shape::Text { x, y, text, size, serif: false, ink, side, at };
    match c.kind {
        ChartKind::Number => {
            s.shapes.push(Shape::Text { x: 0., y: 26., text: f.say(f.total), size: 38., serif: true, ink: Ink::Strong, side: Side::Left, at: None });
            s.shapes.push(text(0., 62., fit(if c.caption.is_empty() { &f.says } else { &c.caption }, NAME, w), NAME, Ink::Soft, Side::Left, None));
            s.height = 76.;
            return s;
        }
        ChartKind::Donut => donut(&mut s, f, c, w, p),
        ChartKind::Bar => bars(&mut s, f, c, w, p),
        ChartKind::Column | ChartKind::Line => plot(&mut s, f, c, w, p),
    }
    if !f.series.is_empty() && c.legend {
        // The names of the parts, in as many lines as they take.
        let (mut x, mut y) = (0., s.height + 18.);
        for (n, serie) in f.series.iter().enumerate() {
            let name = fit(&serie.name, NAME, (w - 18.).min(200.));
            let need = 16. + wide(&name, NAME) + 18.;
            if x > 0. && x + need - 18. > w {
                (x, y) = (0., y + ROW);
            }
            s.shapes.push(Shape::Block { x, y: y - 5., w: 10., h: 10., round: [3.; 4], base: 0., up: false, rgb: tone(c.theme, p, n, f.series.len(), serie.tone), at: None });
            s.shapes.push(text(x + 16., y, name, NAME, Ink::Soft, Side::Left, None));
            x += need;
        }
        s.height = y + 12.;
    }
    if !c.caption.is_empty() {
        s.shapes.push(text(w / 2., s.height + 14., fit(&c.caption, NAME, w), NAME, Ink::Soft, Side::Middle, None));
        s.height += 26.;
    }
    let _ = whole;
    s
}

fn donut(s: &mut Scene, f: &Figures, c: &Chart, w: f32, p: Paint) {
    let sum: f64 = f.groups.iter().map(|g| g.value).sum();
    let n = f.groups.len();
    let d = c.tall.px().min(w);
    let r = d / 2.;
    let gap = 26.;
    let names = f.groups.iter().map(|g| wide(&g.name, NAME)).fold(0., f32::max);
    let figs = f.groups.iter().map(|g| wide(&f.say(g.value), NAME)).fold(0., f32::max);
    let room = w - d - gap;
    let beside = c.legend && room >= (names.min(110.) + figs + 44.).max(150.);
    let lw = (names + figs + 52.).max(170.).min(if beside { room } else { w }).min(320.);
    let list = n as f32 * ROW;
    let left = if beside { (w - d - gap - lw) / 2. } else { (w - d) / 2. };
    s.height = if !c.legend { d } else if beside { d.max(list) } else { d + 14. + list };
    let (cx, cy) = (left + r, if beside { s.height / 2. } else { r });
    let thick = (d * 0.15).clamp(16., 44.);
    let mut at = 0.;
    for (i, g) in f.groups.iter().enumerate() {
        let part = if sum > 0. { (g.value / sum) as f32 } else { 0. };
        let rgb = tone(c.theme, p, i, n, g.tone);
        let me = At { group: i, serie: None };
        s.shapes.push(Shape::Slice { x: cx, y: cy, outer: r, inner: r - thick, from: at, to: at + part, rgb, at: me });
        if c.labels && part >= 0.08 && thick >= 24. {
            let a = (at + part / 2.) * std::f32::consts::TAU;
            let m = r - thick / 2.;
            s.shapes.push(Shape::Text { x: cx + m * a.sin(), y: cy - m * a.cos(), text: value::pretty_num((part as f64 * 100.).round(), Some("%")).replace('\u{a0}', ""), size: 11., serif: false, ink: Ink::Is(over(rgb)), side: Side::Middle, at: Some(me) });
        }
        at += part;
    }
    // (percentages and averages have no total to say)
    let total = f.say(f.total);
    let hole = (r - thick) * 2. - 14.;
    let size = (hole / wide(&total, 1.)).min(22. + (d - 150.) / 30.);
    if size >= 11. {
        s.shapes.push(Shape::Text { x: cx, y: cy - 6., text: total, size, serif: true, ink: Ink::Strong, side: Side::Middle, at: None });
        s.shapes.push(Shape::Text { x: cx, y: cy + 14., text: tr!("editor-db-chart-total"), size: SMALL, serif: false, ink: Ink::Soft, side: Side::Middle, at: None });
    }
    if !c.legend {
        return;
    }
    let (lx, top) = if beside { (left + d + gap, (s.height - list) / 2.) } else { ((w - lw) / 2., d + 14.) };
    for (i, g) in f.groups.iter().enumerate() {
        let me = At { group: i, serie: None };
        let y = top + ROW * (i as f32 + 0.5);
        s.shapes.push(Shape::Block { x: lx, y: y - 5., w: 10., h: 10., round: [3.; 4], base: lx, up: false, rgb: tone(c.theme, p, i, n, g.tone), at: Some(me) });
        s.shapes.push(Shape::Text { x: lx + 19., y, text: fit(&g.name, NAME, lw - 19. - figs - 12.), size: NAME, serif: false, ink: Ink::Soft, side: Side::Left, at: Some(me) });
        s.shapes.push(Shape::Text { x: lx + lw, y, text: f.say(g.value), size: NAME, serif: false, ink: Ink::Strong, side: Side::Right, at: Some(me) });
        s.zones.push(Zone { x: lx - 6., y: y - ROW / 2., w: lw + 12., h: ROW, at: me });
    }
}

/// The lowest and the highest that has to fit, zero included.
fn reach(f: &Figures, c: &Chart) -> (f64, f64) {
    let (mut lo, mut hi) = (0f64, 0f64);
    let mut see = |v: f64| {
        lo = lo.min(v);
        hi = hi.max(v);
    };
    for g in &f.groups {
        if f.series.is_empty() {
            see(g.value);
        } else if c.kind == ChartKind::Line || c.split == Split::Beside {
            g.parts.iter().for_each(|v| see(*v));
        } else {
            see(g.parts.iter().filter(|v| **v > 0.).sum());
            see(g.parts.iter().filter(|v| **v < 0.).sum());
        }
    }
    c.marks.iter().for_each(|m| see(m.value));
    if hi <= lo { (lo, lo + 1.) } else { (lo, hi) }
}

/// A group in shares of a hundred.
fn shares(parts: &[f64]) -> Vec<f64> {
    let all: f64 = parts.iter().map(|v| v.abs()).sum();
    parts.iter().map(|v| if all > 0. { v.abs() * 100. / all } else { 0. }).collect()
}

fn plot(s: &mut Scene, f: &Figures, c: &Chart, w: f32, p: Paint) {
    let n = f.groups.len().max(1);
    let line = c.kind == ChartKind::Line;
    let share = !f.series.is_empty() && !line && c.split == Split::Percent;
    let (lo, hi) = if share { (0., 100.) } else { reach(f, c) };
    let high = c.tall.px();
    // (the figure over the highest one is not on the line of the top)
    let hi = if c.labels && !share && hi > 0. { hi + (hi - lo) * 0.06 } else { hi };
    let marks = ticks(lo, hi, if high > 250. { 5 } else { 3 });
    let (lo, hi) = (marks[0], marks[marks.len() - 1]);
    let say = |v: f64| value::pretty_num(v, if share { Some("%") } else { f.unit.as_deref() });
    let x0 = marks.iter().map(|m| wide(&say(*m), SMALL)).fold(0., f32::max) + 10.;
    let top = if c.axis_names { 30. } else { 16. };
    let y = |v: f64| top + high * (1. - ((v - lo) / (hi - lo)) as f32);
    let zero = y(0.);
    if c.axis_names {
        s.shapes.push(Shape::Text { x: 0., y: 8., text: fit(&f.says, SMALL, w), size: SMALL, serif: false, ink: Ink::Soft, side: Side::Left, at: None });
    }
    for m in &marks {
        s.shapes.push(Shape::Line { points: vec![(x0, y(*m)), (w, y(*m))], width: 1., ink: Ink::Grid, dashed: false, base: None });
        s.shapes.push(Shape::Text { x: x0 - 8., y: y(*m), text: say(*m), size: SMALL, serif: false, ink: Ink::Soft, side: Side::Right, at: None });
    }
    let band = (w - x0) / n as f32;
    // The names that fit: all, cut a little, or one of every few.
    let longest = f.groups.iter().map(|g| wide(&g.name, SMALL)).fold(0., f32::max);
    let every = if longest <= band - 6. || band >= 54. { 1 } else { ((longest.min(80.) + 8.) / band).ceil().max(1.) as usize };
    let foot = top + high + 18.;
    for (i, g) in f.groups.iter().enumerate() {
        let cx = x0 + band * (i as f32 + 0.5);
        let me = At { group: i, serie: None };
        if i % every == 0 {
            let room = band * every as f32 - 6.;
            // (that of the ends does not go out)
            let name = fit(&g.name, SMALL, room.max(30.));
            let half = wide(&name, SMALL) / 2.;
            s.shapes.push(Shape::Text { x: cx.min(w - half).max(half), y: foot, text: name, size: SMALL, serif: false, ink: Ink::Soft, side: Side::Middle, at: Some(me) });
        }
        if line {
            s.zones.push(Zone { x: x0 + band * i as f32, y: 0., w: band, h: foot + 10., at: me });
            continue;
        }
        let parts: Vec<f64> = if share { shares(&g.parts) } else { g.parts.clone() };
        let block = |x: f32, bw: f32, a: f64, b: f64, end: bool, rgb: Rgb, at: At| {
            let (t, u) = (y(a.max(b)), y(a.min(b)));
            let r = if end { 4f32.min(bw / 2.).min(u - t) } else { 0. };
            let round = if b >= a { [r, r, 0., 0.] } else { [0., 0., r, r] };
            Shape::Block { x, y: t, w: bw, h: u - t, round, base: zero, up: true, rgb, at: Some(at) }
        };
        if parts.is_empty() {
            let bw = (band * 0.6).min(28.).max(1.);
            let rgb = if c.theme == Theme::Colorful { tone(c.theme, p, i, n, g.tone) } else { base(c.theme, p) };
            s.shapes.push(block(cx - bw / 2., bw, 0., g.value, true, rgb, me));
        } else if c.split == Split::Beside {
            let k = parts.len() as f32;
            let bw = ((band * 0.76 - 2. * (k - 1.)) / k).min(24.).max(1.);
            let from = cx - (bw * k + 2. * (k - 1.)) / 2.;
            for (j, v) in parts.iter().enumerate() {
                let at = At { group: i, serie: Some(j) };
                let x = from + (bw + 2.) * j as f32;
                s.shapes.push(block(x, bw, 0., *v, true, tone(c.theme, p, j, parts.len(), f.series[j].tone), at));
                s.zones.push(Zone { x: x - 1., y: 0., w: bw + 2., h: foot + 10., at });
            }
        } else {
            let bw = (band * 0.6).min(32.).max(1.);
            let (mut up, mut down) = (0., 0.);
            let last = |plus: bool| parts.iter().rposition(|v| if plus { *v > 0. } else { *v < 0. });
            for (j, v) in parts.iter().enumerate().filter(|x| *x.1 != 0.) {
                let from = if *v > 0. { &mut up } else { &mut down };
                let (a, b) = (*from, *from + *v);
                *from = b;
                let at = At { group: i, serie: Some(j) };
                let mut shape = block(cx - bw / 2., bw, a, b, last(*v > 0.) == Some(j), tone(c.theme, p, j, parts.len(), f.series[j].tone), at);
                // (the paper between one and the next)
                if let Shape::Block { y, h, .. } = &mut shape {
                    if *h > 3. && a != 0. {
                        *h -= 2.;
                        if *v < 0. {
                            *y += 2.;
                        }
                    }
                    s.zones.push(Zone { x: cx - band / 2., y: *y, w: band, h: *h, at });
                }
                s.shapes.push(shape);
            }
        }
        s.zones.push(Zone { x: x0 + band * i as f32, y: 0., w: band, h: foot + 10., at: me });
        let v = f.say(g.value);
        if c.labels && !share && (parts.is_empty() || c.split == Split::Stacked) && wide(&v, SMALL) <= band - 2. {
            let high = if parts.is_empty() { g.value.max(0.) } else { parts.iter().filter(|v| **v > 0.).sum() };
            s.shapes.push(Shape::Text { x: cx, y: y(high) - 9., text: v, size: SMALL, serif: false, ink: Ink::Soft, side: Side::Middle, at: Some(me) });
        }
    }
    if line {
        let of = |v: &dyn Fn(&Group) -> f64| f.groups.iter().enumerate().map(|(i, g)| (x0 + band * (i as f32 + 0.5), y(v(g)))).collect::<Vec<_>>();
        let lines: Vec<(Option<usize>, Vec<(f32, f32)>, Rgb)> = if f.series.is_empty() {
            vec![(None, of(&|g| g.value), base(c.theme, p))]
        } else {
            f.series.iter().enumerate().map(|(j, x)| (Some(j), of(&|g| g.parts[j]), tone(c.theme, p, j, f.series.len(), x.tone))).collect()
        };
        let alone = lines.len() == 1;
        for (serie, points, rgb) in lines {
            let path = if c.smooth { curve(&points) } else { points.clone() };
            if alone && path.len() > 1 {
                s.shapes.push(Shape::Area { points: path.clone(), base: zero, rgb });
            }
            s.shapes.push(Shape::Line { points: path, width: 2., ink: Ink::Is(rgb), dashed: false, base: Some(zero) });
            // (with many, the line says it all)
            if band >= 14. || n == 1 {
                s.shapes.extend(points.iter().enumerate().map(|(i, q)| Shape::Dot { x: q.0, y: q.1, r: 4., rgb, at: At { group: i, serie }, base: zero }));
            }
            for (i, q) in points.iter().enumerate().filter(|_| serie.is_some()) {
                s.zones.insert(0, Zone { x: q.0 - (band / 2.).min(14.), y: q.1 - 10., w: band.min(28.), h: 20., at: At { group: i, serie } });
            }
            if let (true, true, Some((i, q))) = (c.labels, alone, points.iter().enumerate().next_back()) {
                let v = f.say(f.groups[i].value);
                s.shapes.push(Shape::Text { x: q.0.min(w - wide(&v, SMALL) / 2.), y: q.1 - 14., text: v, size: SMALL, serif: false, ink: Ink::Strong, side: Side::Middle, at: Some(At { group: i, serie: None }) });
            }
        }
    }
    for m in c.marks.iter().filter(|_| !share) {
        s.shapes.push(Shape::Line { points: vec![(x0, y(m.value)), (w, y(m.value))], width: 1.5, ink: Ink::Soft, dashed: true, base: None });
        let v = value::pretty_num(m.value, f.unit.as_deref());
        let t = if m.label.trim().is_empty() { v } else { format!("{} · {v}", m.label.trim()) };
        s.shapes.push(Shape::Text { x: w, y: y(m.value) - 9., text: fit(&t, SMALL, w - x0), size: SMALL, serif: false, ink: Ink::Soft, side: Side::Right, at: None });
    }
    s.height = foot + 10.;
    if c.axis_names {
        s.shapes.push(Shape::Text { x: x0 + (w - x0) / 2., y: s.height + 8., text: fit(&f.along, SMALL, w - x0), size: SMALL, serif: false, ink: Ink::Soft, side: Side::Middle, at: None });
        s.height += 18.;
    }
}

fn bars(s: &mut Scene, f: &Figures, c: &Chart, w: f32, p: Paint) {
    let n = f.groups.len();
    let share = !f.series.is_empty() && c.split == Split::Percent;
    let (lo, hi) = if share { (0., 100.) } else { reach(f, c) };
    let row = match c.tall {
        Tall::Small => 28.,
        Tall::Medium => 34.,
        Tall::Large => 42.,
        Tall::Huge => 52.,
    };
    let beside = !f.series.is_empty() && c.split == Split::Beside;
    let row = if beside { f32::max(row, f.series.len() as f32 * 12. + 12.) } else { row };
    let names = f.groups.iter().map(|g| wide(&g.name, NAME)).fold(0., f32::max).min(w * 0.34);
    let figs = if c.labels && !share && !beside { f.groups.iter().map(|g| wide(&f.say(g.value), SMALL)).fold(0., f32::max) + 10. } else { 0. };
    let (x0, x1) = (names + 12., (w - figs).max(names + 40.));
    let x = |v: f64| x0 + (x1 - x0) * ((v - lo) / (hi - lo)) as f32;
    let zero = x(0.);
    let mut top = 4.;
    if c.axis_names {
        s.shapes.push(Shape::Text { x: x0, y: 8., text: fit(&f.says, SMALL, w - x0), size: SMALL, serif: false, ink: Ink::Soft, side: Side::Left, at: None });
        top += 18.;
    }
    if !c.marks.is_empty() {
        top += 18.;
    }
    for (i, g) in f.groups.iter().enumerate() {
        let cy = top + row * (i as f32 + 0.5);
        let me = At { group: i, serie: None };
        let bh = (row * 0.56).min(24.);
        s.shapes.push(Shape::Text { x: names, y: cy, text: fit(&g.name, NAME, names + 1.), size: NAME, serif: false, ink: Ink::Soft, side: Side::Right, at: Some(me) });
        let block = |y: f32, h: f32, a: f64, b: f64, end: bool, rgb: Rgb, at: At| {
            let (l, r) = (x(a.min(b)), x(a.max(b)));
            let q = if end { 4f32.min(h / 2.).min(r - l) } else { 0. };
            let round = if b >= a { [0., q, q, 0.] } else { [q, 0., 0., q] };
            Shape::Block { x: l, y, w: r - l, h, round, base: zero, up: false, rgb, at: Some(at) }
        };
        let parts = if share { shares(&g.parts) } else { g.parts.clone() };
        let mut end = g.value.max(0.);
        if parts.is_empty() {
            let rgb = if c.theme == Theme::Colorful { tone(c.theme, p, i, n, g.tone) } else { base(c.theme, p) };
            s.shapes.push(block(cy - bh / 2., bh, 0., g.value, true, rgb, me));
        } else if beside {
            let k = parts.len() as f32;
            let h = ((row - 10. - 2. * (k - 1.)) / k).min(20.);
            let from = cy - (h * k + 2. * (k - 1.)) / 2.;
            for (j, v) in parts.iter().enumerate() {
                let at = At { group: i, serie: Some(j) };
                let y = from + (h + 2.) * j as f32;
                s.shapes.push(block(y, h, 0., *v, true, tone(c.theme, p, j, parts.len(), f.series[j].tone), at));
                s.zones.push(Zone { x: x0, y: y - 1., w: w - x0, h: h + 2., at });
            }
        } else {
            let (mut up, mut down) = (0., 0.);
            let last = |plus: bool| parts.iter().rposition(|v| if plus { *v > 0. } else { *v < 0. });
            for (j, v) in parts.iter().enumerate().filter(|x| *x.1 != 0.) {
                let from = if *v > 0. { &mut up } else { &mut down };
                let (a, b) = (*from, *from + *v);
                *from = b;
                let at = At { group: i, serie: Some(j) };
                let mut shape = block(cy - bh / 2., bh, a, b, last(*v > 0.) == Some(j), tone(c.theme, p, j, parts.len(), f.series[j].tone), at);
                if let Shape::Block { x, w, .. } = &mut shape {
                    if *w > 3. && a != 0. {
                        *w -= 2.;
                        if *v > 0. {
                            *x += 2.;
                        }
                    }
                    s.zones.push(Zone { x: *x, y: cy - row / 2., w: *w, h: row, at });
                }
                s.shapes.push(shape);
            }
            end = up;
        }
        if figs > 0. {
            s.shapes.push(Shape::Text { x: x(end) + 8., y: cy, text: f.say(g.value), size: SMALL, serif: false, ink: Ink::Soft, side: Side::Left, at: Some(me) });
        }
        s.zones.push(Zone { x: 0., y: cy - row / 2., w, h: row, at: me });
    }
    s.height = top + row * n as f32 + 4.;
    for m in c.marks.iter().filter(|_| !share) {
        s.shapes.push(Shape::Line { points: vec![(x(m.value), top - 4.), (x(m.value), s.height)], width: 1.5, ink: Ink::Soft, dashed: true, base: None });
        let v = value::pretty_num(m.value, f.unit.as_deref());
        let t = fit(&if m.label.trim().is_empty() { v } else { format!("{} · {v}", m.label.trim()) }, SMALL, w);
        let half = wide(&t, SMALL) / 2.;
        s.shapes.push(Shape::Text { x: x(m.value).min(w - half).max(half), y: top - 14., text: t, size: SMALL, serif: false, ink: Ink::Soft, side: Side::Middle, at: None });
    }
}

impl Scene {
    /// What is under a point.
    pub fn hit(&self, x: f32, y: f32) -> Option<At> {
        for s in &self.shapes {
            if let Shape::Slice { x: cx, y: cy, outer, inner, from, to, at, .. } = s {
                let (dx, dy) = (x - cx, y - cy);
                let d = (dx * dx + dy * dy).sqrt();
                let a = (dx.atan2(-dy) / std::f32::consts::TAU).rem_euclid(1.);
                if d <= outer + 4. && d >= inner - 6. && a >= *from && a < *to {
                    return Some(*at);
                }
            }
        }
        self.zones.iter().find(|z| x >= z.x && x < z.x + z.w && y >= z.y && y < z.y + z.h).map(|z| z.at)
    }

    /// Part of the way in (`k` from 0 to 1): the slices open, the columns grow out of the axis.
    pub fn grown(&self, k: f32) -> Scene {
        let mut out = self.clone();
        if k >= 1. {
            return out;
        }
        let to = |v: f32, base: f32| base + (v - base) * k;
        for s in &mut out.shapes {
            match s {
                Shape::Slice { from, to: end, .. } => (*from, *end) = (*from * k, *end * k),
                Shape::Block { x, y, w, h, base, up, at: Some(_), .. } => {
                    if *up {
                        (*y, *h) = (to(*y, *base), *h * k);
                    } else if *w != 10. {
                        (*x, *w) = (to(*x, *base), *w * k);
                    }
                }
                Shape::Line { points, base: Some(b), .. } => points.iter_mut().for_each(|p| p.1 = to(p.1, *b)),
                Shape::Area { points, base, .. } => points.iter_mut().for_each(|p| p.1 = to(p.1, *base)),
                Shape::Dot { y, base, .. } => *y = to(*y, *base),
                _ => {}
            }
        }
        out
    }

    /// The outline of a slice, in points, with the paper between it and the next (`gap`, in pixels).
    pub fn outline(outer: f32, inner: f32, from: f32, to: f32, gap: f32) -> Vec<(f32, f32)> {
        use std::f32::consts::TAU;
        let alone = to - from >= 0.9995;
        let (a, b) = (from * TAU, to * TAU);
        let side = |r: f32| if alone { 0. } else { (gap / 2. / r).min((b - a) * 0.4) };
        let steps = (((b - a) * outer / 4.).ceil() as usize).clamp(2, 180);
        let arc = |r: f32| {
            let (a, b) = (a + side(r), b - side(r));
            (0..=steps).map(move |i| a + (b - a) * i as f32 / steps as f32).map(move |t| (r * t.sin(), -r * t.cos()))
        };
        let mut out: Vec<(f32, f32)> = arc(outer).collect();
        let mut back: Vec<(f32, f32)> = arc(inner).collect();
        back.reverse();
        out.extend(back);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn db() -> Database {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let mut db = Database::from_records(
            &s(&["Concepto", "Importe", "Fecha", "Etiqueta"]),
            &[
                s(&["Alquiler", "620", "2026-10-01", "Casa"]),
                s(&["Compra", "214.5", "2026-10-05", "Comida"]),
                s(&["Luz", "96.2", "2026-12-09", "Casa"]),
                s(&["Cine", "18", "2026-12-14", "Ocio"]),
                s(&["Fruta", "37.8", "2026-12-16", "Comida"]),
                s(&["Suelto", "5", "", ""]),
            ],
        );
        db.add_view(ViewType::Chart);
        db
    }

    fn figures(db: &Database) -> Figures {
        let v = db.active_view();
        read(db, v, &(0..db.rows.len()).collect::<Vec<_>>(), Ctx::default())
    }

    fn set(db: &mut Database, f: impl FnOnce(&mut Chart)) {
        let id = db.active_view().id.clone();
        f(&mut db.view_mut(&id).unwrap().chart);
    }

    #[test]
    fn a_new_one_is_a_ring_of_the_options_with_the_sum_of_the_first_number() {
        let db = db();
        let c = &db.active_view().chart;
        assert_eq!((c.kind, c.agg, c.order), (ChartKind::Donut, Agg::Sum, Order::High));
        let f = figures(&db);
        let got: Vec<(&str, f64)> = f.groups.iter().map(|g| (g.name.as_str(), g.value)).collect();
        assert_eq!(got, [("Casa", 716.2), ("Comida", 252.3), ("Ocio", 18.), ("Sin valor", 5.)]);
        assert_eq!(f.says, "Suma de Importe");
        assert!((f.total - 991.5).abs() < 1e-9);
        let c = c.clone();
        assert_eq!(f.tip(&c, At { group: 0, serie: None }), "Casa · 716,20 · 72\u{a0}%");
    }

    #[test]
    fn the_one_of_the_menu_draws_as_soon_as_it_has_a_row() {
        let mut db = Database::with_chart();
        assert!(figures(&db).is_empty());
        let o = db.properties[1].options[0].clone();
        db.add_row_with(&[("p_tag", json!(o)), ("p_amount", json!(3))]);
        assert_eq!(figures(&db).groups[0].value, 3.);
    }

    #[test]
    fn every_option_can_be_chosen() {
        let mut db = db();
        let id = db.active_view().id.clone();
        for kind in ChartKind::ALL {
            db.set_chart_option(&id, What::Kind, kind.stored());
            for o in db.active_view().chart.options(&db) {
                assert!(o.choices.is_empty() || o.choices.iter().any(|c| c.id == o.now), "{o:?}");
                let all: Vec<String> = if o.choices.is_empty() { vec!["1".into(), "".into()] } else { o.choices.iter().map(|c| c.id.clone()).collect() };
                for to in all.iter().filter(|_| o.what != What::Kind) {
                    let mut other = db.clone();
                    other.set_chart_option(&id, o.what, to);
                    let now = other.active_view().chart.options(&other).into_iter().find(|x| x.what == o.what).unwrap();
                    assert_eq!(now.now, *to, "{:?}", o.what);
                    let f = figures(&other);
                    sound(&scene(&f, &other.active_view().chart, 420., Paint::PAPER));
                }
            }
        }
        assert!(!db.set_chart_option(&id, What::Y, "gone"));
    }

    #[test]
    fn months_without_anything_are_there() {
        let mut db = db();
        let day = db.properties[2].id.clone();
        set(&mut db, |c| (c.x, c.kind, c.order) = (Some(day), ChartKind::Column, Order::Own));
        let f = figures(&db);
        assert_eq!(f.groups.iter().map(|g| (g.name.as_str(), g.rows.len())).collect::<Vec<_>>(), [("oct", 2), ("nov", 0), ("dic", 3), ("Sin valor", 1)]);
        set(&mut db, |c| c.running = true);
        assert!((figures(&db).groups[2].value - 986.5).abs() < 1e-9);
        assert_eq!(Step::Week.start(days_from_civil(2026, 12, 29)), days_from_civil(2026, 12, 28));
        assert_eq!(Step::Quarter.start(days_from_civil(2026, 12, 29)), days_from_civil(2026, 10, 1));
        assert_eq!(Step::Month.next(days_from_civil(2026, 12, 1)), days_from_civil(2027, 1, 1));
    }

    #[test]
    fn parts_of_a_column_and_colours_that_stay() {
        let mut db = db();
        let (day, tag) = (db.properties[2].id.clone(), db.properties[3].id.clone());
        set(&mut db, |c| (c.x, c.by, c.kind, c.order) = (Some(day), Some(tag), ChartKind::Column, Order::Own));
        let f = figures(&db);
        assert_eq!(f.series.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Casa", "Comida", "Ocio", "Sin valor"]);
        assert_eq!(f.groups[0].parts, [620., 214.5, 0., 0.]);
        // Without «Casa», «Comida» keeps its place.
        let v = db.active_view().clone();
        assert_eq!(read(&db, &v, &[1, 3], Ctx::default()).series[0].tone, 1);
        for split in Split::ALL {
            for kind in [ChartKind::Column, ChartKind::Bar, ChartKind::Line] {
                let c = Chart { kind, split: *split, ..v.chart.clone() };
                sound(&scene(&f, &c, 520., Paint::PAPER));
            }
        }
    }

    /// Nothing out of its place, nor what cannot be drawn.
    fn sound(s: &Scene) {
        assert!(s.height > 0. && s.height.is_finite());
        for x in &s.shapes {
            if let Shape::Block { x, y, w, h, .. } = x {
                assert!(*x >= -0.5 && *y >= -0.5 && *w >= 0. && *h >= 0. && x + w <= s.width + 0.5 && y + h <= s.height + 0.5, "{x} {y} {w} {h} in {} {}", s.width, s.height);
            }
            if let Shape::Text { x, text, size, side, .. } = x {
                let half = wide(text, *size) * match side { Side::Left => 0., Side::Middle => 0.5, Side::Right => 1. };
                assert!(x - half >= -3., "{text:?} starts at {}", x - half);
            }
        }
    }

    #[test]
    fn every_kind_is_drawn_at_any_width_and_with_nothing() {
        let mut db = db();
        for kind in ChartKind::ALL {
            set(&mut db, |c| c.kind = *kind);
            let c = db.active_view().chart.clone();
            let f = figures(&db);
            for w in [140., 300., 420., 980.] {
                sound(&scene(&f, &c, w, Paint::PAPER));
            }
            let none = read(&db, db.active_view(), &[], Ctx::default());
            sound(&scene(&none, &c, 300., Paint { dark: true, ..Paint::PAPER }));
        }
    }

    #[test]
    fn what_is_under_the_pointer() {
        let db = db();
        let (c, f) = (db.active_view().chart.clone(), figures(&db));
        let s = scene(&f, &c, 300., Paint::PAPER);
        let Shape::Slice { x, y, outer, .. } = s.shapes[0].clone() else { panic!() };
        // To the right is the first (72 %); just left of the top, the last; in the middle, nothing.
        assert_eq!(s.hit(x + outer - 8., y).unwrap().group, 0);
        assert_eq!(s.hit(x - 0.5, y - outer + 8.).unwrap().group, 3);
        assert_eq!(s.hit(x, y), None);
        assert!(s.zones.iter().all(|z| s.hit(z.x + 1., z.y + 1.) == Some(z.at)));
        let half = s.grown(0.5);
        assert!(matches!(half.shapes[0], Shape::Slice { to, .. } if to < 0.4));
    }

    #[test]
    fn a_ring_with_many_puts_the_small_ones_together() {
        let rows: Vec<Vec<String>> = (0..40).map(|i| vec![format!("f{i}"), (i + 1).to_string(), format!("t{}", i % 12)]).collect();
        let mut db = Database::from_records(&["A".into(), "N".into(), "T".into()], &rows);
        db.add_view(ViewType::Chart);
        let f = figures(&db);
        assert_eq!((f.groups.len(), f.groups[7].key.as_str(), f.groups[7].name.as_str()), (8, REST, "Otros"));
        assert!((f.groups.iter().map(|g| g.value).sum::<f64>() - 820.).abs() < 1e-9);
        set(&mut db, |c| c.order = Order::Az);
        assert_eq!(figures(&db).groups.last().unwrap().key, REST);
    }

    #[test]
    fn it_is_stored_and_what_is_not_known_goes_back() {
        let mut db = db();
        set(&mut db, |c| {
            c.marks.push(Mark { value: 300., label: "Tope".into() });
            c.theme = Theme::Red;
        });
        let again = Database::parse(&db.encode()).unwrap();
        assert_eq!(again.active_view().chart, db.active_view().chart);
        let new = db.encode().replace("\"theme\":\"red\"", "\"theme\":\"gold\",\"depth\":3");
        let back = Database::parse(&new).unwrap();
        assert_eq!(back.active_view().chart.theme, Theme::Accent);
        assert!(back.encode().contains("\"theme\":\"gold\"") && back.encode().contains("\"depth\":3"));
        // A table says nothing of charts.
        assert!(!Database::empty().encode().contains("chart"));
    }

    #[test]
    fn what_is_worked_out() {
        let v = [json!(3), json!(1), Value::Null, json!(8)];
        for (a, is) in [(Agg::Count, 4.), (Agg::Sum, 12.), (Agg::Avg, 4.), (Agg::Median, 3.), (Agg::Min, 1.), (Agg::Max, 8.), (Agg::Range, 7.), (Agg::Filled, 3.), (Agg::Empty, 1.), (Agg::PercentEmpty, 25.), (Agg::Unique, 3.)] {
            assert_eq!(a.of(&v), Some(is), "{a:?}");
        }
        assert_eq!(Agg::PercentChecked.of(&[json!(true), json!(false)]), Some(50.));
        assert_eq!(ticks(0., 1069., 3), [0., 500., 1000., 1500.]);
        assert_eq!(ticks(-20., 30., 3), [-20., 0., 20., 40.]);
        assert_eq!(value::pretty_num(1204.5, Some("€")), "1.204,50\u{a0}€");
        assert_eq!(value::pretty_num(-1234567., None), "-1.234.567");
    }
}
