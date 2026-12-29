//! Working out a formula for a row.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

use folio_i18n::tr;
use regex_lite::Regex;

use super::super::around::Scope;
use super::super::model::{Database, PropType, Property, Row, elem_string};
use super::super::rollup;
use super::super::stamp::stored;
use super::super::value::{self, Ctx, DAY_MS, DateTime, When, days_from_civil};
use super::read::{Expr, Op};
use super::{FUNCTIONS, MAX_DEPTH, usage_text};
use crate::{Highlight, Ink, Marks, Span};

/// A formula's value.
#[derive(Clone, Debug, PartialEq)]
pub enum FVal<'a> {
    Empty,
    Text(String),
    /// A text with styles or links.
    Rich(Vec<Span>),
    Num(f64),
    Bool(bool),
    Date(When),
    /// A row of a database.
    Page(&'a Database, &'a Row),
    List(Vec<FVal<'a>>),
}

type Got<'a> = Result<FVal<'a>, String>;

fn span(text: String) -> Span {
    Span { text, marks: Marks::default(), link: None }
}

fn joined(spans: &[Span]) -> String {
    spans.iter().map(|s| s.text.as_str()).collect()
}

impl<'a> FVal<'a> {
    /// As it is read.
    pub fn text(&self) -> String {
        match self {
            FVal::Empty => String::new(),
            FVal::Text(s) => s.clone(),
            FVal::Rich(s) => joined(s),
            FVal::Num(n) => value::fmt_num(*n),
            FVal::Bool(b) => b.to_string(),
            FVal::Date(w) => w.pretty(),
            FVal::Page(db, r) => db.row_title(r),
            FVal::List(l) => l.iter().map(FVal::text).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
        }
    }

    /// The same, with its styles and its links.
    pub fn spans(&self) -> Vec<Span> {
        match self {
            FVal::Rich(s) => s.clone(),
            FVal::Page(db, r) => {
                let title = db.row_title(r);
                let title = if title.is_empty() { tr!("common-untitled") } else { title };
                vec![Span { link: db.row_page(r).map(|p| format!("folio://open/{p}")), ..span(title) }]
            }
            FVal::List(l) => {
                let mut out: Vec<Span> = Vec::new();
                for v in l.iter().map(FVal::spans).filter(|s| s.iter().any(|s| !s.text.is_empty())) {
                    if !out.is_empty() {
                        out.push(span(", ".into()));
                    }
                    out.extend(v);
                }
                out
            }
            v => Some(v.text()).filter(|t| !t.is_empty()).map(span).into_iter().collect(),
        }
    }

    pub fn truthy(&self) -> bool {
        match self {
            FVal::Empty => false,
            FVal::Bool(b) => *b,
            FVal::Num(n) => *n != 0.,
            FVal::Text(_) | FVal::Rich(_) => {
                let s = self.text();
                !s.trim().is_empty() && s.to_lowercase() != "false"
            }
            FVal::List(l) => !l.is_empty(),
            FVal::Date(_) | FVal::Page(..) => true,
        }
    }

    pub fn num(&self) -> f64 {
        self.number().unwrap_or(0.)
    }

    /// The number it is, if it is one.
    pub fn number(&self) -> Option<f64> {
        match self {
            FVal::Num(n) => Some(*n),
            FVal::Bool(b) => Some(f64::from(u8::from(*b))),
            FVal::Text(_) | FVal::Rich(_) => value::parse_num(&self.text()),
            // (a relation with one page, a rollup with one value)
            FVal::List(l) => match l.as_slice() {
                [one] => one.number(),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            FVal::Empty => true,
            FVal::Text(s) => s.trim().is_empty(),
            FVal::Rich(s) => joined(s).trim().is_empty(),
            FVal::List(l) => l.is_empty(),
            _ => false,
        }
    }

    pub fn when(&self) -> Option<When> {
        match self {
            FVal::Date(w) => Some(*w),
            FVal::Text(s) => When::parse(s),
            FVal::List(l) => match l.as_slice() {
                [one] => one.when(),
                _ => None,
            },
            _ => None,
        }
    }

    fn items(self) -> Vec<FVal<'a>> {
        match self {
            FVal::List(l) => l,
            FVal::Empty => Vec::new(),
            v => vec![v],
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::Value;
        match self {
            FVal::Empty => Value::Null,
            FVal::Num(n) => value::num_value(*n),
            FVal::Bool(b) => Value::Bool(*b),
            FVal::Date(w) => Value::String(w.iso()),
            FVal::List(l) => Value::Array(l.iter().map(FVal::to_json).collect()),
            v => Value::String(v.text()),
        }
    }

    pub fn same(&self, o: &FVal) -> bool {
        match (self, o) {
            _ if self.is_empty() || o.is_empty() => self.is_empty() && o.is_empty(),
            (FVal::Page(_, a), FVal::Page(_, b)) => a.id == b.id,
            (FVal::List(a), FVal::List(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.same(b)),
            // (a list of one is that one)
            (FVal::List(l), v) | (v, FVal::List(l)) => matches!(l.as_slice(), [one] if one.same(v)),
            (FVal::Bool(a), FVal::Bool(b)) => a == b,
            (FVal::Date(a), FVal::Date(b)) => a == b,
            (FVal::Num(a), FVal::Num(b)) => (a - b).abs() <= 1e-9 * a.abs().max(b.abs()),
            (FVal::Num(_), _) | (_, FVal::Num(_)) => self.number().zip(o.number()).is_some_and(|(a, b)| a == b),
            _ => self.text() == o.text(),
        }
    }

    pub fn order(&self, o: &FVal) -> Ordering {
        match (self, o) {
            _ if self.is_empty() || o.is_empty() => o.is_empty().cmp(&self.is_empty()),
            (FVal::Date(a), FVal::Date(b)) => a.at.cmp(&b.at).then(a.end.cmp(&b.end)),
            _ => match (self.number(), o.number()) {
                (Some(a), Some(b)) => a.partial_cmp(&b).unwrap_or(Ordering::Equal),
                _ => self.text().to_lowercase().cmp(&o.text().to_lowercase()),
            },
        }
    }
}

// ------------------------------------------------------------------------------------ dates

fn last_day_of(y: i64, m: i64) -> i64 {
    days_from_civil(y, m + 1, 1) - days_from_civil(y, m, 1)
}

/// `n` units later. A month that has no such day ends in its last one (31 January, a month later: 28 February).
pub(crate) fn add_units(d: DateTime, n: i64, unit: &str) -> DateTime {
    let (y, m, day) = d.ymd();
    let months = |n: i64| {
        let m = m as i64 + n;
        DateTime((days_from_civil(y, m, 1) + (day as i64).min(last_day_of(y, m)) - 1) * DAY_MS + d.ms_of_day())
    };
    match unit.trim().to_lowercase().trim_end_matches('s') {
        "year" | "año" | "y" => months(n.saturating_mul(12)),
        "quarter" | "trimestre" | "q" => months(n.saturating_mul(3)),
        "month" | "mes" | "mese" => months(n),
        "week" | "semana" | "w" => DateTime(d.0 + n * 7 * DAY_MS),
        "hour" | "hora" | "h" => DateTime(d.0 + n * 3_600_000),
        "minute" | "minuto" => DateTime(d.0 + n * 60_000),
        _ => DateTime(d.0 + n * DAY_MS),
    }
}

/// Whole units from `b` to `a`.
fn between(a: DateTime, b: DateTime, unit: &str) -> i64 {
    let ms = a.0 - b.0;
    let months = || {
        let ((y, m, _), (y2, m2, _)) = (a.ymd(), b.ymd());
        let mut n = (y - y2) * 12 + m as i64 - m2 as i64;
        // (not whole: one less)
        if n > 0 && add_units(b, n, "month") > a {
            n -= 1;
        } else if n < 0 && add_units(b, n, "month") < a {
            n += 1;
        }
        n
    };
    match unit.trim().to_lowercase().trim_end_matches('s') {
        "year" | "año" => months() / 12,
        "quarter" | "trimestre" => months() / 3,
        "month" | "mes" | "mese" => months(),
        "week" | "semana" => ms / (7 * DAY_MS),
        "hour" | "hora" => ms / 3_600_000,
        "minute" | "minuto" => ms / 60_000,
        "second" | "segundo" => ms / 1000,
        "millisecond" => ms,
        _ => ms / DAY_MS,
    }
}

/// `DD/MM/YYYY`, `D MMMM Y`, `dddd`, `HH:mm`, `h:mm A`, `[as it is]`…
fn format_date(d: DateTime, pattern: &str) -> String {
    const PARTS: [&str; 27] = ["YYYY", "MMMM", "dddd", "MMM", "ddd", "YY", "MM", "DD", "Do", "dd", "HH", "hh", "mm", "ss", "WW", "Y", "M", "D", "d", "E", "H", "h", "m", "W", "Q", "A", "a"];
    let (y, m, day) = d.ymd();
    let ms = d.ms_of_day();
    let (h, mi, s) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    let wd = d.weekday() as usize - 1;
    let mut out = String::new();
    let mut rest = match pattern.trim() {
        "L" => folio_i18n::pick("DD/MM/YYYY", "MM/DD/YYYY"),
        "LL" => folio_i18n::pick("D MMMM YYYY", "MMMM D, YYYY"),
        "LLL" => folio_i18n::pick("D MMMM YYYY HH:mm", "MMMM D, YYYY h:mm A"),
        p => p,
    };
    'next: while let Some(c) = rest.chars().next() {
        if c == '['
            && let Some(e) = rest.find(']')
        {
            out.push_str(&rest[1..e]);
            rest = &rest[e + 1..];
            continue;
        }
        for p in PARTS {
            let Some(after) = rest.strip_prefix(p) else { continue };
            let one = p.chars().next().unwrap_or(' ');
            // (a letter of a word: «de», «at»)
            let word = p.len() == 1 && !matches!(p, "Y" | "M" | "D") && (after.starts_with(|c: char| c.is_alphabetic() && c != one && !"YMDHhmsWQdEAa".contains(c)) || out.ends_with(char::is_alphabetic));
            if word {
                break;
            }
            out.push_str(&match p {
                "YYYY" | "Y" => format!("{y:04}"),
                "YY" => format!("{:02}", y.rem_euclid(100)),
                "MMMM" => value::months_long()[(m - 1) as usize].to_string(),
                "MMM" => value::months_short()[(m - 1) as usize].to_string(),
                "MM" => format!("{m:02}"),
                "M" => m.to_string(),
                "DD" => format!("{day:02}"),
                "D" | "Do" => day.to_string(),
                "dddd" => value::weekdays()[wd].to_string(),
                "ddd" | "dd" => value::weekdays_short()[wd].to_string(),
                "d" | "E" => (wd + 1).to_string(),
                "HH" => format!("{h:02}"),
                "H" => h.to_string(),
                "hh" => format!("{h12:02}"),
                "h" => h12.to_string(),
                "mm" => format!("{mi:02}"),
                "m" => mi.to_string(),
                "ss" => format!("{s:02}"),
                "WW" => format!("{:02}", value::iso_week(d.day())),
                "W" => value::iso_week(d.day()).to_string(),
                "Q" => ((m - 1) / 3 + 1).to_string(),
                "A" => (if h < 12 { "AM" } else { "PM" }).to_string(),
                _ => (if h < 12 { "am" } else { "pm" }).to_string(),
            });
            rest = after;
            continue 'next;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

// ----------------------------------------------------------------------------------- evaluation

/// The variables: `let`, and `current` and `index` in a list.
#[derive(Clone)]
struct Vars<'a>(Option<Rc<(String, FVal<'a>, Vars<'a>)>>);

impl<'a> Vars<'a> {
    fn with(&self, name: &str, v: FVal<'a>) -> Self {
        Vars(Some(Rc::new((name.to_string(), v, self.clone()))))
    }

    fn get(&self, name: &str) -> Option<&FVal<'a>> {
        let mut at = self.0.as_deref();
        while let Some((n, v, up)) = at {
            if n == name {
                return Some(v);
            }
            at = up.0.as_deref();
        }
        None
    }
}

/// Everything a formula needs to read the row it is in.
struct Env<'a, 's> {
    scope: &'s Scope<'a>,
    db: &'a Database,
    row: &'a Row,
    /// How many formulas deep we are (a formula that reads itself stops here).
    depth: usize,
}

fn date_of(v: &FVal) -> Result<Option<When>, String> {
    if v.is_empty() {
        return Ok(None);
    }
    v.when().map(Some).ok_or_else(|| tr!("editor-db-fx-bad-date", text = v.text()))
}

fn pattern(p: &str) -> Result<Rc<Regex>, String> {
    thread_local!(static SEEN: RefCell<HashMap<String, Rc<Regex>>> = RefCell::default());
    SEEN.with(|s| {
        let mut s = s.borrow_mut();
        if let Some(r) = s.get(p) {
            return Ok(r.clone());
        }
        if s.len() > 100 {
            s.clear();
        }
        let r = Rc::new(Regex::new(p).map_err(|_| tr!("editor-db-fx-bad-pattern", text = p))?);
        s.insert(p.to_string(), r.clone());
        Ok(r)
    })
}

/// The value of a property of `row`, of whichever database.
pub fn property<'a>(scope: &Scope<'a>, db: &'a Database, row: &'a Row, p: &'a Property, depth: usize) -> Got<'a> {
    if depth >= MAX_DEPTH {
        return Err(tr!("editor-db-fx-circular"));
    }
    let raw = || stored(row, p, scope.ctx);
    let texts = |v: serde_json::Value| FVal::List(value::list_of(&v).into_iter().map(FVal::Text).collect());
    Ok(match p.ty {
        PropType::Formula => return formula(scope, db, row, p.formula.as_deref().unwrap_or(""), depth),
        PropType::Rollup => return rollup::work_out(scope, db, row, p, depth),
        PropType::Relation => match scope.target(db, p) {
            Some(to) => FVal::List(value::list_of(&raw()).iter().filter_map(|id| to.find(id)).map(|r| FVal::Page(to, r)).collect()),
            None => FVal::List(Vec::new()),
        },
        PropType::Number | PropType::Checkbox => match raw() {
            serde_json::Value::Bool(b) => FVal::Bool(b),
            v => v.as_f64().map_or(FVal::Empty, FVal::Num),
        },
        PropType::MultiSelect | PropType::Person => texts(raw()),
        PropType::Files => FVal::List(value::list_of(&raw()).into_iter().map(|f| rich(crate::parse_inline(&f))).collect()),
        // (its link is to the page itself: it says nothing in it)
        _ if db.title_property().id == p.id => FVal::Text(db.row_title(row)),
        PropType::Text | PropType::AiGenerated => rich(crate::parse_inline(&elem_string(&raw()))),
        t if t.is_date() => When::parse(&elem_string(&raw())).map_or(FVal::Empty, FVal::Date),
        PropType::Id => FVal::Text(super::super::query::id_text(p, &raw())),
        PropType::Place => FVal::Text(super::super::geo::Place::parse(&elem_string(&raw())).map(|p| p.label()).unwrap_or_default()),
        _ => FVal::Text(elem_string(&raw())),
    })
}

/// A text without styles is only a text.
fn rich<'a>(spans: Vec<Span>) -> FVal<'a> {
    if spans.iter().all(|s| s.marks == Marks::default() && s.link.is_none()) { FVal::Text(joined(&spans)) } else { FVal::Rich(spans) }
}

/// Parse and evaluate `src` for `row` (an empty formula is an empty value).
pub fn evaluate<'a>(src: &str, db: &'a Database, row: &'a Row, ctx: Ctx, depth: usize) -> Got<'a> {
    formula(&Scope { root: db, ctx }, db, row, src, depth)
}

fn formula<'a>(scope: &Scope<'a>, db: &'a Database, row: &'a Row, src: &str, depth: usize) -> Got<'a> {
    if src.trim().is_empty() {
        return Ok(FVal::Empty);
    }
    let e = cached(src, db)?;
    eval(&e, &Env { scope, db, row, depth }, &Vars(None))
}

/// Read once, not for every row.
fn cached(src: &str, db: &Database) -> Result<Rc<Expr>, String> {
    thread_local!(static SEEN: RefCell<HashMap<(String, u64), Rc<Expr>>> = RefCell::default());
    // (how it reads depends on the names there are)
    let names = {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        db.properties.iter().for_each(|p| (&p.name, &p.id).hash(&mut h));
        h.finish()
    };
    let key = (src.to_string(), names);
    SEEN.with(|s| {
        if let Some(e) = s.borrow().get(&key) {
            return Ok(e.clone());
        }
        let e = Rc::new(super::read(src, db)?);
        let mut s = s.borrow_mut();
        if s.len() > 300 {
            s.clear();
        }
        s.insert(key, e.clone());
        Ok(e)
    })
}

fn named<'a>(name: &str, db: &'a Database) -> Option<&'a Property> {
    db.properties.iter().find(|p| p.name == name || p.id == name).or_else(|| db.properties.iter().find(|p| p.name.eq_ignore_ascii_case(name)))
}

fn prop<'a>(name: &str, db: &'a Database, row: &'a Row, env: &Env<'a, '_>) -> Got<'a> {
    let Some(p) = named(name, db) else { return Err(tr!("editor-db-fx-no-property", name = name)) };
    property(env.scope, db, row, p, env.depth + 1)
}

fn eval<'a>(e: &Expr, env: &Env<'a, '_>, vars: &Vars<'a>) -> Got<'a> {
    let on = |e: &Expr| eval(e, env, vars);
    Ok(match e {
        Expr::Str(s) => FVal::Text(s.clone()),
        Expr::Num(n) => FVal::Num(*n),
        Expr::Bool(b) => FVal::Bool(*b),
        Expr::List(l) => FVal::List(l.iter().map(on).collect::<Result<_, _>>()?),
        Expr::Name(n) => match vars.get(n) {
            Some(v) => v.clone(),
            None => prop(n, env.db, env.row, env)?,
        },
        Expr::One(Op::Not, a) => FVal::Bool(!on(a)?.truthy()),
        Expr::One(_, a) => match on(a)? {
            FVal::Empty => FVal::Empty,
            v => FVal::Num(-v.num()),
        },
        Expr::Two(Op::And, a, b) => FVal::Bool(on(a)?.truthy() && on(b)?.truthy()),
        Expr::Two(Op::Or, a, b) => FVal::Bool(on(a)?.truthy() || on(b)?.truthy()),
        Expr::Two(op, a, b) => two(*op, on(a)?, on(b)?),
        Expr::Call { name, args } => call(name, args, env, vars)?,
    })
}

fn two<'a>(op: Op, a: FVal<'a>, b: FVal<'a>) -> FVal<'a> {
    match op {
        Op::Eq => return FVal::Bool(a.same(&b)),
        Op::Ne => return FVal::Bool(!a.same(&b)),
        Op::Lt | Op::Le | Op::Gt | Op::Ge => {
            let o = match (&a, &b) {
                // (nothing counts as zero next to a number)
                (FVal::Empty, FVal::Num(_)) | (FVal::Num(_), FVal::Empty) => a.num().partial_cmp(&b.num()).unwrap_or(Ordering::Equal),
                // (a date and the text of one)
                _ => match (a.when(), b.when()) {
                    (Some(x), Some(y)) if matches!(a, FVal::Date(_)) || matches!(b, FVal::Date(_)) => x.at.cmp(&y.at),
                    _ if a.is_empty() || b.is_empty() => return FVal::Bool(false),
                    _ => a.order(&b),
                },
            };
            return FVal::Bool(match op {
                Op::Lt => o == Ordering::Less,
                Op::Le => o != Ordering::Greater,
                Op::Gt => o == Ordering::Greater,
                _ => o != Ordering::Less,
            });
        }
        Op::Add if ![&a, &b].iter().all(|v| matches!(v, FVal::Num(_) | FVal::Empty | FVal::Bool(_)) || matches!(v, FVal::List(l) if matches!(l.as_slice(), [FVal::Num(_)]))) => return glue([a, b]),
        _ => {}
    }
    if a.is_empty() && b.is_empty() {
        return FVal::Empty;
    }
    let (x, y) = (a.num(), b.num());
    let r = match op {
        Op::Add => x + y,
        Op::Sub => x - y,
        Op::Mul => x * y,
        Op::Div => x / y,
        Op::Mod => x % y,
        _ => x.powf(y),
    };
    if r.is_finite() { FVal::Num(r) } else { FVal::Empty }
}

/// Texts one after the other.
fn glue<'a>(parts: impl IntoIterator<Item = FVal<'a>>) -> FVal<'a> {
    let parts: Vec<FVal> = parts.into_iter().collect();
    if parts.iter().any(|p| matches!(p, FVal::Rich(_))) {
        return rich(crate::merge_spans(&parts.iter().flat_map(|p| if matches!(p, FVal::Rich(_)) { p.spans() } else { vec![span(p.text())] }).collect::<Vec<_>>()));
    }
    FVal::Text(parts.iter().map(FVal::text).collect())
}

/// `$1x`: the first group and an x (here it would be the group «1x»).
fn groups(to: &str) -> String {
    let mut out = String::new();
    let mut it = to.chars().peekable();
    while let Some(c) = it.next() {
        out.push(c);
        if c == '$' && it.peek().is_some_and(char::is_ascii_digit) {
            out.push('{');
            while let Some(d) = it.next_if(char::is_ascii_digit) {
                out.push(d);
            }
            out.push('}');
        }
    }
    out
}

fn flat<'a>(v: Vec<FVal<'a>>) -> Vec<FVal<'a>> {
    v.into_iter().flat_map(|v| if let FVal::List(l) = v { flat(l) } else { vec![v] }).collect()
}

/// Styles by their names: `b`, `i`, `u`, `s`, `c`, a colour, or one with `_background`.
fn style(spans: &mut [Span], how: &str, on: bool) {
    for s in spans {
        let m = &mut s.marks;
        match how {
            "b" | "bold" => m.bold = on,
            "i" | "italic" => m.italic = on,
            "u" | "underline" => m.underline = on,
            "s" | "strikethrough" => m.strike = on,
            "c" | "code" => m.code = on,
            _ => match how.strip_suffix("_background") {
                Some(c) => m.highlight = on.then(|| Highlight::from_name(c)),
                None => m.ink = if on { Ink::from_name(how).or(m.ink) } else { m.ink.filter(|_| Ink::from_name(how).is_none()) },
            },
        }
    }
}

fn call<'a>(name: &str, args: &[Expr], env: &Env<'a, '_>, vars: &Vars<'a>) -> Got<'a> {
    let fname = name.to_lowercase();
    let Some(&(_, min, max, usage)) = FUNCTIONS.iter().find(|f| f.0 == fname) else {
        // (`pagina.Horas`, a property of what is before the dot)
        if let [of] = args
            && let FVal::Page(db, r) = eval(of, env, vars)?
        {
            return prop(name, db, r, env);
        }
        return Err(tr!("editor-db-fx-no-function", name = name));
    };
    if args.len() < min || args.len() > max {
        return Err(tr!("editor-db-fx-usage", usage = usage_text(usage)));
    }
    let on = |e: &Expr| eval(e, env, vars);
    // Those that do not want the value of all they are given.
    match fname.as_str() {
        "prop" => {
            let (of, which) = match args {
                [w] => (None, w),
                [of, w] => (Some(on(of)?), w),
                _ => unreachable!("counted"),
            };
            let which = on(which)?.text();
            return match of {
                None => prop(&which, env.db, env.row, env),
                Some(FVal::Page(db, r)) => prop(&which, db, r, env),
                // (a relation with one page is that page)
                Some(FVal::List(l)) => {
                    let all: Vec<FVal> = l.iter().filter_map(|p| if let FVal::Page(db, r) = p { Some(prop(&which, db, r, env)) } else { None }).collect::<Result<_, _>>()?;
                    Ok(if all.len() == 1 { all.into_iter().next().unwrap_or(FVal::Empty) } else { FVal::List(all) })
                }
                Some(_) => Ok(FVal::Empty),
            };
        }
        "if" => return if on(&args[0])?.truthy() { on(&args[1]) } else { on(&args[2]) },
        "ifs" => {
            for two in args.chunks(2) {
                match two {
                    [c, v] => {
                        if on(c)?.truthy() {
                            return on(v);
                        }
                    }
                    [other] => return on(other),
                    _ => {}
                }
            }
            return Ok(FVal::Empty);
        }
        "and" => {
            for a in args {
                if !on(a)?.truthy() {
                    return Ok(FVal::Bool(false));
                }
            }
            return Ok(FVal::Bool(true));
        }
        "or" => {
            for a in args {
                if on(a)?.truthy() {
                    return Ok(FVal::Bool(true));
                }
            }
            return Ok(FVal::Bool(false));
        }
        "let" | "lets" => {
            let mut vars = vars.clone();
            for two in args.chunks(2) {
                match two {
                    [Expr::Name(n), v] => vars = vars.with(n, eval(v, env, &vars)?),
                    [body] => return eval(body, env, &vars),
                    _ => return Err(tr!("editor-db-fx-usage", usage = usage_text(usage))),
                }
            }
            return Err(tr!("editor-db-fx-usage", usage = usage_text(usage)));
        }
        "map" | "filter" | "find" | "findindex" | "some" | "every" | "count" | "sort" if args.len() == 2 => {
            let list = on(&args[0])?.items();
            let mut of = Vec::with_capacity(list.len());
            for (n, v) in list.into_iter().enumerate() {
                let vars = vars.with("index", FVal::Num(n as f64)).with("current", v.clone());
                let r = eval(&args[1], env, &vars)?;
                match fname.as_str() {
                    "find" if r.truthy() => return Ok(v),
                    "findindex" if r.truthy() => return Ok(FVal::Num(n as f64)),
                    "some" if r.truthy() => return Ok(FVal::Bool(true)),
                    "every" if !r.truthy() => return Ok(FVal::Bool(false)),
                    _ => of.push((v, r)),
                }
            }
            return Ok(match fname.as_str() {
                "map" => FVal::List(of.into_iter().map(|x| x.1).collect()),
                "filter" => FVal::List(of.into_iter().filter(|x| x.1.truthy()).map(|x| x.0).collect()),
                "count" => FVal::Num(of.iter().filter(|x| x.1.truthy()).count() as f64),
                "sort" => {
                    of.sort_by(|a, b| a.1.order(&b.1));
                    FVal::List(of.into_iter().map(|x| x.0).collect())
                }
                "find" => FVal::Empty,
                "findindex" => FVal::Num(-1.),
                other => FVal::Bool(other == "every"),
            });
        }
        _ => {}
    }
    let vals = args.iter().map(on).collect::<Result<Vec<_>, _>>()?;
    simple(&fname, vals, env)
}

/// Those that work with values.
fn simple<'a>(name: &str, mut a: Vec<FVal<'a>>, env: &Env<'a, '_>) -> Got<'a> {
    let n = |i: usize| a[i].num();
    let t = |i: usize| a[i].text();
    let num = |f: f64| if f.is_finite() { Ok(FVal::Num(f)) } else { Err(tr!("editor-db-fx-not-number")) };
    // The numbers of a list or of the arguments.
    let nums = || -> Vec<f64> { flat(a.clone()).iter().filter_map(FVal::number).collect() };
    let by = |i: usize| a.get(i).map(FVal::num);
    Ok(match name {
        "concat" if !a.is_empty() && a.iter().all(|v| matches!(v, FVal::List(_))) && a.len() > 1 => FVal::List(a.into_iter().flat_map(FVal::items).collect()),
        "concat" => glue(a),
        "upper" => FVal::Text(t(0).to_uppercase()),
        "lower" => FVal::Text(t(0).to_lowercase()),
        "contains" | "includes" => match &a[0] {
            FVal::List(l) => FVal::Bool(l.iter().any(|v| v.same(&a[1])) || name == "contains" && t(0).to_lowercase().contains(&t(1).to_lowercase())),
            v => FVal::Bool(v.text().to_lowercase().contains(&t(1).to_lowercase())),
        },
        "add" if a.iter().any(|v| matches!(v, FVal::Rich(_)) || matches!(v, FVal::Text(_)) && v.number().is_none() && !v.is_empty() && a.iter().all(|v| v.number().is_none())) => glue(a),
        "add" => FVal::Num(n(0) + n(1)),
        "sub" | "subtract" => FVal::Num(n(0) - n(1)),
        "mul" | "multiply" => FVal::Num(n(0) * n(1)),
        "divide" => two(Op::Div, a.remove(0), a.remove(0)),
        "div" => {
            if n(1) == 0. {
                return Err(tr!("editor-db-fx-div-zero"));
            }
            FVal::Num(n(0) / n(1))
        }
        "floor" => FVal::Num(n(0).floor()),
        "ceil" => FVal::Num(n(0).ceil()),
        "round" if a[0].is_empty() => FVal::Empty,
        "round" => {
            let d = if a.len() > 1 { n(1).trunc().clamp(-12., 12.) } else { 0. };
            let f = 10f64.powi(d as i32);
            FVal::Num((n(0) * f).round() / f)
        }
        "abs" => FVal::Num(n(0).abs()),
        "mod" => {
            if n(1) == 0. {
                return Err(tr!("editor-db-fx-div-zero"));
            }
            FVal::Num(n(0).rem_euclid(n(1)))
        }
        "power" | "pow" => num(n(0).powf(n(1)))?,
        "sqrt" => num(n(0).sqrt())?,
        "cbrt" => num(n(0).cbrt())?,
        "exp" => num(n(0).exp())?,
        "ln" => num(n(0).ln())?,
        "log10" => num(n(0).log10())?,
        "log2" => num(n(0).log2())?,
        "sign" => FVal::Num(if n(0) == 0. { 0. } else { n(0).signum() }),
        "pi" => FVal::Num(std::f64::consts::PI),
        "e" => FVal::Num(std::f64::consts::E),
        "sum" => FVal::Num(nums().iter().sum()),
        "mean" | "median" => match rollup::middle(&mut nums(), name == "mean") {
            Some(v) => FVal::Num(v),
            None => FVal::Empty,
        },
        "min" | "max" => {
            let mut l: Vec<FVal> = flat(a).into_iter().filter(|v| matches!(v, FVal::Date(_)) || v.number().is_some()).collect();
            l.sort_by(FVal::order);
            if name == "max" {
                l.reverse();
            }
            match l.into_iter().next() {
                Some(d @ FVal::Date(_)) => d,
                Some(v) => FVal::Num(v.num()),
                None => FVal::Empty,
            }
        }
        "not" => FVal::Bool(!a[0].truthy()),
        "isempty" => FVal::Bool(a[0].is_empty()),
        "isnotempty" => FVal::Bool(!a[0].is_empty()),
        "empty" => FVal::Bool(match a.first() {
            None => true,
            Some(FVal::Num(n)) => *n == 0.,
            Some(FVal::Bool(b)) => !b,
            Some(v) => v.is_empty(),
        }),
        "equal" => FVal::Bool(a[0].same(&a[1])),
        "unequal" => FVal::Bool(!a[0].same(&a[1])),
        "length" | "count" => match &a[0] {
            FVal::List(l) => FVal::Num(l.len() as f64),
            v => FVal::Num(v.text().chars().count() as f64),
        },
        "trim" => FVal::Text(t(0).trim().to_string()),
        "replace" => {
            let (s, from) = (t(0), t(1));
            FVal::Text(if from.is_empty() { s } else { s.replace(&from, &t(2)) })
        }
        "replacefirst" => FVal::Text(pattern(&t(1))?.replace(&t(0), groups(&t(2)).as_str()).into_owned()),
        "replaceall" => FVal::Text(pattern(&t(1))?.replace_all(&t(0), groups(&t(2)).as_str()).into_owned()),
        "test" => FVal::Bool(pattern(&t(1))?.is_match(&t(0))),
        "match" => FVal::List(pattern(&t(1))?.find_iter(&t(0)).map(|m| FVal::Text(m.as_str().to_string())).collect()),
        "repeat" => FVal::Text(t(0).repeat(n(1).clamp(0., 10_000.) as usize)),
        "padstart" | "padend" => {
            let (s, with) = (t(0), if a.len() > 2 { t(2) } else { " ".into() });
            let miss = (n(1).clamp(0., 10_000.) as usize).saturating_sub(s.chars().count());
            let pad: String = with.chars().cycle().take(if with.is_empty() { 0 } else { miss }).collect();
            FVal::Text(if name == "padstart" { pad + &s } else { s + &pad })
        }
        "slice" | "substring" => {
            let ends = |len: usize| {
                // (from the end, if it is negative)
                let at = |i: usize, or: usize| by(i).map_or(or, |v| if v < 0. { (len as f64 + v.trunc()).max(0.) as usize } else { v.trunc().min(len as f64) as usize });
                let (from, to) = (at(1, 0), at(2, len));
                from..to.max(from)
            };
            match &a[0] {
                FVal::List(l) => FVal::List(l[ends(l.len())].to_vec()),
                v => {
                    let chars: Vec<char> = v.text().chars().collect();
                    FVal::Text(chars[ends(chars.len())].iter().collect())
                }
            }
        }
        "split" => {
            let (s, by) = (t(0), if a.len() > 1 { t(1) } else { ",".into() });
            FVal::List(if by.is_empty() { s.chars().map(|c| FVal::Text(c.into())).collect() } else { s.split(&by).map(|p| FVal::Text(p.to_string())).collect() })
        }
        "format" => match a.remove(0) {
            r @ FVal::Rich(_) => r,
            v => FVal::Text(v.text()),
        },
        "formatnumber" => {
            let unit = if a.len() > 1 { t(1) } else { String::new() };
            let digits = by(2).map(|d| d.clamp(0., 12.) as usize);
            if a[0].is_empty() {
                return Ok(FVal::Empty);
            }
            FVal::Text(value::pretty_digits(n(0), value::currency(&unit).or(Some(unit.as_str())).filter(|u| !u.is_empty()), digits))
        }
        "tonumber" => match &a[0] {
            FVal::Date(w) => FVal::Num((w.at.0 - env.scope.ctx.offset_ms) as f64),
            v => v.number().or_else(|| value::parse_num(&v.text().replace(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-')), ""))).map_or(FVal::Empty, FVal::Num),
        },
        "link" => {
            let to = t(1).trim().to_string();
            let mut s = a[0].spans();
            s.iter_mut().for_each(|s| s.link = Some(to.clone()).filter(|l| !l.is_empty()));
            rich(s)
        }
        "style" | "unstyle" => {
            let mut s = a[0].spans();
            for how in flat(a[1..].to_vec()) {
                style(&mut s, how.text().trim(), name == "style");
            }
            if a.len() == 1 {
                s.iter_mut().for_each(|s| s.marks = Marks::default());
            }
            rich(s)
        }
        "at" => {
            let i = n(1);
            let l = a.swap_remove(0).items();
            let i = if i < 0. { l.len() as f64 + i } else { i };
            if i < 0. { FVal::Empty } else { l.into_iter().nth(i as usize).unwrap_or(FVal::Empty) }
        }
        "first" => a.remove(0).items().into_iter().next().unwrap_or(FVal::Empty),
        "last" => a.remove(0).items().pop().unwrap_or(FVal::Empty),
        "sort" => {
            let mut l = a.remove(0).items();
            l.sort_by(FVal::order);
            FVal::List(l)
        }
        "reverse" => {
            let mut l = a.remove(0).items();
            l.reverse();
            FVal::List(l)
        }
        "unique" => {
            let mut out: Vec<FVal> = Vec::new();
            for v in a.remove(0).items() {
                if !out.iter().any(|o| o.same(&v)) {
                    out.push(v);
                }
            }
            FVal::List(out)
        }
        "flat" => FVal::List(a.remove(0).items().into_iter().flat_map(FVal::items).collect()),
        "join" => {
            let with = if a.len() > 1 { a.remove(1) } else { FVal::Text(", ".into()) };
            let l = a.remove(0).items();
            glue(l.into_iter().enumerate().flat_map(|(n, v)| (n > 0).then(|| with.clone()).into_iter().chain([v])))
        }
        "name" => match a.remove(0) {
            FVal::List(mut l) if l.len() == 1 => FVal::Text(l.remove(0).text()),
            v => FVal::Text(v.text()),
        },
        "email" => {
            let who = t(0);
            env.scope.root.email_of(&who).map_or(FVal::Empty, |e| FVal::Text(e.to_string()))
        }
        "id" => match a.first() {
            Some(FVal::Page(_, r)) => FVal::Text(r.id.trim_start_matches("r_").to_string()),
            Some(_) => FVal::Empty,
            None => FVal::Text(env.row.id.trim_start_matches("r_").to_string()),
        },
        "now" => FVal::Date(When::time(DateTime(env.scope.ctx.now().0 / 60_000 * 60_000))),
        "today" => FVal::Date(When::day(env.scope.ctx.today())),
        "date" | "parsedate" | "datestart" | "dateend" => match date_of(&a[0])? {
            Some(w) if name == "dateend" => FVal::Date(When { at: w.end.unwrap_or(w.at), end: None, ..w }),
            Some(w) if name == "datestart" => FVal::Date(When { end: None, ..w }),
            Some(w) => FVal::Date(w),
            None => FVal::Empty,
        },
        "daterange" => match (date_of(&a[0])?, date_of(&a[1])?) {
            (Some(x), Some(y)) => FVal::Date(When { at: x.at, timed: x.timed || y.timed, end: Some(y.end.unwrap_or(y.at)).filter(|e| *e >= x.at) }),
            (Some(x), None) => FVal::Date(x),
            _ => FVal::Empty,
        },
        "daysbetween" => match (date_of(&a[0])?, date_of(&a[1])?) {
            (Some(x), Some(y)) => FVal::Num(((y.at.0 - x.at.0) / DAY_MS) as f64),
            _ => FVal::Empty,
        },
        "datebetween" => match (date_of(&a[0])?, date_of(&a[1])?) {
            (Some(x), Some(y)) => FVal::Num(between(x.at, y.at, &t(2)) as f64),
            _ => FVal::Empty,
        },
        "dateadd" | "datesubtract" => match date_of(&a[0])? {
            Some(w) => {
                let k = n(1).trunc() as i64;
                let (k, unit) = (if name == "datesubtract" { -k } else { k }, t(2));
                // (hours of a day without them: that day at midnight)
                let timed = w.timed || matches!(unit.trim().to_lowercase().trim_end_matches('s'), "hour" | "hora" | "minute" | "minuto");
                FVal::Date(When { at: add_units(w.at, k, &unit), timed, end: w.end.map(|e| add_units(e, k, &unit)) })
            }
            None => FVal::Empty,
        },
        "dateformat" | "formatdate" => match date_of(&a[0])? {
            Some(w) => FVal::Text(format_date(w.at, &if a.len() > 1 { t(1) } else { "YYYY-MM-DD".into() })),
            None => FVal::Empty,
        },
        "timestamp" => date_of(&a[0])?.map_or(FVal::Empty, |w| FVal::Num((w.at.0 - env.scope.ctx.offset_ms) as f64)),
        "fromtimestamp" => FVal::Date(When::time(DateTime((n(0) as i64 + env.scope.ctx.offset_ms) / 60_000 * 60_000))),
        "year" | "month" | "day" | "weekday" | "week" | "hour" | "minute" => match date_of(&a[0])? {
            Some(w) => {
                let (y, m, dd) = w.at.ymd();
                FVal::Num(match name {
                    "year" => y as f64,
                    "month" => m as f64,
                    "day" => dd as f64,
                    "week" => value::iso_week(w.at.day()) as f64,
                    "hour" => (w.at.ms_of_day() / 3_600_000) as f64,
                    "minute" => (w.at.ms_of_day() / 60_000 % 60) as f64,
                    _ => w.at.weekday() as f64,
                })
            }
            None => FVal::Empty,
        },
        _ => return Err(tr!("editor-db-fx-no-function", name = name)),
    })
}
