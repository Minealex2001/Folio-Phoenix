//! Formulas: the old app's language (`_evalFormulaExpr`), read by a parser of our own (no eval).
//!
//! An expression is a string literal (`"texto"`), a number, `true`/`false`, a function call
//! `nombre(arg, arg, …)` or the name (or id) of a property. There are no operators: arithmetic
//! is `add`, `sub`, `mul`, `div`… Function names ignore case. Property names may have spaces
//! (`concat(Nombre, " · ", Fecha límite)`). Unlike the old app, mistakes are reported (an unknown
//! function or property, a missing parenthesis, a wrong number of arguments, a division by zero)
//! instead of silently giving an empty value.

use folio_i18n::tr;
use super::model::{Database, Row};
use super::value::{self, Ctx, DAY_MS, DateTime, days_from_civil, parse_date};

/// The usage text of a function in the current language: the function names never change, only the
/// words of its arguments («texto» → «text»).
pub fn usage_text(usage: &str) -> String {
    if folio_i18n::lang() == folio_i18n::Lang::Es {
        return usage.to_string();
    }
    const WORDS: &[(&str, &str)] = &[
        ("condición", "condition"),
        ("sí", "then"),
        ("no", "else"),
        ("texto", "text"),
        ("buscado", "search"),
        ("decimales", "decimals"),
        ("exponente", "exponent"),
        ("inicio", "start"),
        ("fin", "end"),
        ("buscar", "find"),
        ("poner", "replacement"),
        ("desde", "from"),
        ("hasta", "to"),
        ("fecha", "date"),
        ("unidad", "unit"),
    ];
    let mut out = String::new();
    let mut word = String::new();
    let mut quoted = false;
    let flush = |word: &mut String, out: &mut String| {
        if !word.is_empty() {
            match WORDS.iter().find(|(es, _)| es == word) {
                Some((_, en)) => out.push_str(en),
                None => out.push_str(word),
            }
            word.clear();
        }
    };
    for ch in usage.chars() {
        if ch == '"' {
            flush(&mut word, &mut out);
            quoted = !quoted;
            out.push(ch);
        } else if !quoted && ch.is_alphabetic() {
            word.push(ch);
        } else {
            flush(&mut word, &mut out);
            out.push(ch);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// The functions, with their minimum and maximum number of arguments (`usize::MAX`: any).
pub const FUNCTIONS: &[(&str, usize, usize, &str)] = &[
    ("if", 3, 3, "if(condición, sí, no)"),
    ("concat", 0, usize::MAX, "concat(a, b, …)"),
    ("upper", 1, 1, "upper(texto)"),
    ("lower", 1, 1, "lower(texto)"),
    ("contains", 2, 2, "contains(texto, buscado)"),
    ("add", 2, 2, "add(a, b)"),
    ("sub", 2, 2, "sub(a, b)"),
    ("mul", 2, 2, "mul(a, b)"),
    ("div", 2, 2, "div(a, b)"),
    ("floor", 1, 1, "floor(n)"),
    ("ceil", 1, 1, "ceil(n)"),
    ("round", 1, 2, "round(n, decimales)"),
    ("abs", 1, 1, "abs(n)"),
    ("mod", 2, 2, "mod(a, b)"),
    ("power", 2, 2, "power(base, exponente)"),
    ("not", 1, 1, "not(a)"),
    ("and", 2, usize::MAX, "and(a, b)"),
    ("or", 2, usize::MAX, "or(a, b)"),
    ("isempty", 1, 1, "isEmpty(a)"),
    ("isnotempty", 1, 1, "isNotEmpty(a)"),
    ("length", 1, 1, "length(texto)"),
    ("trim", 1, 1, "trim(texto)"),
    ("replace", 3, 3, "replace(texto, buscar, poner)"),
    ("slice", 1, 3, "slice(texto, inicio, fin)"),
    ("now", 0, 0, "now()"),
    ("date", 1, 1, "date(texto)"),
    ("daysbetween", 2, 2, "daysBetween(desde, hasta)"),
    ("dateadd", 3, 3, "dateAdd(fecha, n, \"day|week|month|year\")"),
    ("datesubtract", 3, 3, "dateSubtract(fecha, n, unidad)"),
    ("dateformat", 1, 2, "dateFormat(fecha, \"DD/MM/YYYY\")"),
    ("year", 1, 1, "year(fecha)"),
    ("month", 1, 1, "month(fecha)"),
    ("day", 1, 1, "day(fecha)"),
    ("weekday", 1, 1, "weekday(fecha)"),
];

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Str(String),
    Num(f64),
    Bool(bool),
    /// `name` lower-cased; `raw` the whole text, tried as a property name when `name` is not a function.
    Call { name: String, args: Vec<Expr>, raw: String },
    Prop(String),
}

/// A formula's value.
#[derive(Clone, Debug, PartialEq)]
pub enum FVal {
    Empty,
    Text(String),
    Num(f64),
    Bool(bool),
    List(Vec<String>),
}

impl FVal {
    pub fn text(&self) -> String {
        match self {
            FVal::Empty => String::new(),
            FVal::Text(s) => s.clone(),
            FVal::Num(n) => value::fmt_num(*n),
            FVal::Bool(b) => b.to_string(),
            FVal::List(l) => l.join(", "),
        }
    }

    pub fn truthy(&self) -> bool {
        match self {
            FVal::Empty => false,
            FVal::Bool(b) => *b,
            FVal::Num(n) => *n != 0.,
            FVal::Text(s) => !s.trim().is_empty() && s.to_lowercase() != "false",
            FVal::List(l) => !l.is_empty(),
        }
    }

    pub fn num(&self) -> f64 {
        match self {
            FVal::Num(n) => *n,
            FVal::Text(s) => value::parse_num(s).unwrap_or(0.),
            _ => 0.,
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            FVal::Empty => true,
            FVal::Text(s) => s.trim().is_empty(),
            FVal::List(l) => l.is_empty(),
            _ => false,
        }
    }

    pub fn from_json(v: &serde_json::Value) -> FVal {
        use serde_json::Value;
        match v {
            Value::Null => FVal::Empty,
            Value::Bool(b) => FVal::Bool(*b),
            Value::Number(n) => FVal::Num(n.as_f64().unwrap_or(0.)),
            Value::String(s) => FVal::Text(s.clone()),
            Value::Array(a) => FVal::List(a.iter().map(super::model::elem_string).collect()),
            Value::Object(_) => FVal::Text(v.to_string()),
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::Value;
        match self {
            FVal::Empty => Value::String(String::new()),
            FVal::Text(s) => Value::String(s.clone()),
            FVal::Num(n) => value::num_value(*n),
            FVal::Bool(b) => Value::Bool(*b),
            FVal::List(l) => Value::Array(l.iter().map(|s| Value::String(s.clone())).collect()),
        }
    }
}

fn split_args(body: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut depth, mut quote) = (0i32, false);
    for ch in body.chars() {
        if ch == '"' {
            quote = !quote;
            cur.push(ch);
            continue;
        }
        if !quote {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth < 0 {
                        return Err(tr!("editor-db-fx-extra-paren"));
                    }
                }
                ',' if depth == 0 => {
                    out.push(cur.trim().to_string());
                    cur.clear();
                    continue;
                }
                _ => {}
            }
        }
        cur.push(ch);
    }
    if quote {
        return Err(tr!("editor-db-fx-open-quote"));
    }
    if depth != 0 {
        return Err(tr!("editor-db-fx-missing-paren"));
    }
    let tail = cur.trim();
    if !tail.is_empty() {
        out.push(tail.to_string());
    }
    Ok(out)
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Read an expression.
pub fn parse(src: &str) -> Result<Expr, String> {
    parse_depth(src, 0)
}

fn parse_depth(src: &str, depth: usize) -> Result<Expr, String> {
    if depth > 64 {
        return Err(tr!("editor-db-fx-too-nested"));
    }
    let s = src.trim();
    if s.is_empty() {
        return Ok(Expr::Str(String::new()));
    }
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') && !s[1..s.len() - 1].contains('"') {
        return Ok(Expr::Str(s[1..s.len() - 1].to_string()));
    }
    if s.starts_with('"') {
        return Err(if s.len() < 2 || !s.ends_with('"') { tr!("editor-db-fx-open-quote") } else { tr!("editor-db-fx-bad-text", text = s) });
    }
    if let Some(n) = value::parse_num(s) {
        return Ok(Expr::Num(n));
    }
    if s == "true" || s == "false" {
        return Ok(Expr::Bool(s == "true"));
    }
    if let Some(open) = s.find('(') {
        let name = s[..open].trim();
        let lname = name.to_lowercase();
        let known = FUNCTIONS.iter().any(|f| f.0 == lname);
        if open > 0 && s.ends_with(')') && is_ident(name) {
            let body = &s[open + 1..s.len() - 1];
            let args = split_args(body)?.iter().map(|a| parse_depth(a, depth + 1)).collect::<Result<Vec<_>, _>>()?;
            return Ok(Expr::Call { name: lname, args, raw: s.to_string() });
        }
        if known && !s.ends_with(')') {
            return Err(tr!("editor-db-fx-missing-paren-in", name = name));
        }
    }
    Ok(Expr::Prop(s.to_string()))
}

/// Everything a formula needs to read the row it is in.
pub struct Env<'a> {
    pub db: &'a Database,
    pub row: &'a Row,
    pub ctx: Ctx,
    /// How many formulas deep we are (a formula that reads itself stops here).
    pub depth: usize,
}

pub const MAX_DEPTH: usize = 12;

fn date_arg(v: &FVal) -> Result<Option<DateTime>, String> {
    let t = v.text();
    if t.trim().is_empty() {
        return Ok(None);
    }
    parse_date(&t).map(Some).ok_or_else(|| tr!("editor-db-fx-bad-date", text = t.as_str()))
}

fn add_units(d: DateTime, n: i64, unit: &str) -> DateTime {
    let (y, m, day) = d.ymd();
    match unit {
        "year" | "years" | "año" | "años" => DateTime(days_from_civil(y + n, m as i64, day as i64) * DAY_MS + d.ms_of_day()),
        "month" | "months" | "mes" | "meses" => DateTime(days_from_civil(y, m as i64 + n, day as i64) * DAY_MS + d.ms_of_day()),
        "week" | "weeks" | "semana" | "semanas" => DateTime(d.0 + n * 7 * DAY_MS),
        _ => DateTime(d.0 + n * DAY_MS),
    }
}

fn format_date(d: DateTime, pattern: &str) -> String {
    let (y, m, day) = d.ymd();
    let ms = d.ms_of_day();
    pattern
        .replace("YYYY", &format!("{y:04}"))
        .replace("MM", &format!("{m:02}"))
        .replace("DD", &format!("{day:02}"))
        .replace("HH", &format!("{:02}", ms / 3_600_000))
        .replace("mm", &format!("{:02}", ms / 60_000 % 60))
}

/// Evaluate a parsed expression for a row.
pub fn eval(e: &Expr, env: &Env) -> Result<FVal, String> {
    match e {
        Expr::Str(s) => Ok(FVal::Text(s.clone())),
        Expr::Num(n) => Ok(FVal::Num(*n)),
        Expr::Bool(b) => Ok(FVal::Bool(*b)),
        Expr::Prop(name) => prop(name, env),
        Expr::Call { name, args, raw } => {
            let Some(&(_, min, max, usage)) = FUNCTIONS.iter().find(|f| f.0 == name) else {
                // A property whose name has parentheses, "Coste (EUR)".
                if env.db.properties.iter().any(|p| p.name == *raw || p.id == *raw) {
                    return prop(raw, env);
                }
                return Err(tr!("editor-db-fx-no-function", name = name.as_str()));
            };
            if args.len() < min || args.len() > max {
                return Err(tr!("editor-db-fx-usage", usage = usage_text(usage)));
            }
            let vals = args.iter().map(|a| eval(a, env)).collect::<Result<Vec<_>, _>>()?;
            call(name, &vals, env)
        }
    }
}

fn prop(name: &str, env: &Env) -> Result<FVal, String> {
    let Some(p) = env.db.properties.iter().find(|p| p.name == name || p.id == name) else {
        return Err(tr!("editor-db-fx-no-property", name = name));
    };
    if env.depth >= MAX_DEPTH {
        return Err(tr!("editor-db-fx-circular"));
    }
    let v = super::query::resolve_depth(env.db, env.row, p, env.ctx, env.depth + 1)?;
    Ok(FVal::from_json(&v))
}

fn call(name: &str, a: &[FVal], env: &Env) -> Result<FVal, String> {
    let n = |i: usize| a[i].num();
    let t = |i: usize| a[i].text();
    Ok(match name {
        "concat" => FVal::Text(a.iter().map(FVal::text).collect()),
        "if" => {
            if a[0].truthy() {
                a[1].clone()
            } else {
                a[2].clone()
            }
        }
        "upper" => FVal::Text(t(0).to_uppercase()),
        "lower" => FVal::Text(t(0).to_lowercase()),
        "contains" => FVal::Bool(t(0).to_lowercase().contains(&t(1).to_lowercase())),
        "add" => FVal::Num(n(0) + n(1)),
        "sub" => FVal::Num(n(0) - n(1)),
        "mul" => FVal::Num(n(0) * n(1)),
        "div" => {
            if n(1) == 0. {
                return Err(tr!("editor-db-fx-div-zero"));
            }
            FVal::Num(n(0) / n(1))
        }
        "floor" => FVal::Num(n(0).floor()),
        "ceil" => FVal::Num(n(0).ceil()),
        "round" => {
            let d = if a.len() > 1 { n(1).trunc().clamp(0., 12.) } else { 0. };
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
        "power" => {
            let r = n(0).powf(n(1));
            if !r.is_finite() {
                return Err(tr!("editor-db-fx-not-number"));
            }
            FVal::Num(r)
        }
        "not" => FVal::Bool(!a[0].truthy()),
        "and" => FVal::Bool(a.iter().all(FVal::truthy)),
        "or" => FVal::Bool(a.iter().any(FVal::truthy)),
        "isempty" => FVal::Bool(a[0].is_empty()),
        "isnotempty" => FVal::Bool(!a[0].is_empty()),
        "length" => FVal::Num(t(0).chars().count() as f64),
        "trim" => FVal::Text(t(0).trim().to_string()),
        "replace" => {
            let (s, from) = (t(0), t(1));
            FVal::Text(if from.is_empty() { s } else { s.replace(&from, &t(2)) })
        }
        "slice" => {
            let chars: Vec<char> = t(0).chars().collect();
            let len = chars.len() as f64;
            let start = if a.len() > 1 { n(1).trunc().clamp(0., len) as usize } else { 0 };
            let end = if a.len() > 2 { n(2).trunc().clamp(0., len) as usize } else { chars.len() };
            FVal::Text(if end > start { chars[start..end].iter().collect() } else { String::new() })
        }
        "now" => FVal::Text(DateTime(env.ctx.now_ms + env.ctx.offset_ms).iso()),
        "date" => match date_arg(&a[0])? {
            Some(d) => FVal::Text(d.iso()),
            None => FVal::Empty,
        },
        "daysbetween" => match (date_arg(&a[0])?, date_arg(&a[1])?) {
            (Some(x), Some(y)) => FVal::Num(((y.0 - x.0) / DAY_MS) as f64),
            _ => FVal::Empty,
        },
        "dateadd" | "datesubtract" => match date_arg(&a[0])? {
            Some(d) => {
                let k = n(1).trunc() as i64;
                let k = if name == "datesubtract" { -k } else { k };
                FVal::Text(add_units(d, k, t(2).trim().to_lowercase().as_str()).iso_date())
            }
            None => FVal::Empty,
        },
        "dateformat" => match date_arg(&a[0])? {
            Some(d) => FVal::Text(format_date(d, &if a.len() > 1 { t(1) } else { "YYYY-MM-DD".into() })),
            None => FVal::Empty,
        },
        "year" | "month" | "day" | "weekday" => match date_arg(&a[0])? {
            Some(d) => {
                let (y, m, dd) = d.ymd();
                FVal::Num(match name {
                    "year" => y as f64,
                    "month" => m as f64,
                    "day" => dd as f64,
                    _ => d.weekday() as f64,
                })
            }
            None => FVal::Empty,
        },
        _ => return Err(tr!("editor-db-fx-no-function", name = name)),
    })
}

/// Parse and evaluate `src` for `row` (an empty formula is an empty value).
pub fn evaluate(src: &str, db: &Database, row: &Row, ctx: Ctx, depth: usize) -> Result<FVal, String> {
    if src.trim().is_empty() {
        return Ok(FVal::Empty);
    }
    let e = parse(src)?;
    eval(&e, &Env { db, row, ctx, depth })
}
