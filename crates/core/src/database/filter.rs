//! Which rows a view shows: the conditions of its filter.

use std::cmp::Ordering;

use serde_json::Value;

use super::around::ME;
use super::formula;
use super::model::{Condition, Database, FilterOp, Group, Logic, PropType, Property, Row, View};
use super::query::{cell_text, resolve};
use super::value::{self, Ctx, DAY_MS, DateTime, When, compare, display, is_empty_value, list_of, sanitize};

/// The stretches of time of [`FilterOp::Within`]: each moves with the day.
pub const STRETCHES: [&str; 9] = ["thisWeek", "pastWeek", "nextWeek", "thisMonth", "pastMonth", "nextMonth", "thisYear", "pastYear", "nextYear"];
/// The days that move, in the place of a date.
pub const MOMENTS: [&str; 7] = ["@today", "@yesterday", "@tomorrow", "@weekAgo", "@weekAhead", "@monthAgo", "@monthAhead"];
/// In a condition over a list of a rollup: `every` or `none` of what is in it (any, if it does not say).
pub const EACH: &str = "each";

pub fn stretch_label(s: &str) -> &'static str {
    use folio_i18n::tr_static;
    match s {
        "pastWeek" => tr_static!("editor-db-in-past-week"),
        "nextWeek" => tr_static!("editor-db-in-next-week"),
        "thisMonth" => tr_static!("editor-db-in-this-month"),
        "pastMonth" => tr_static!("editor-db-in-past-month"),
        "nextMonth" => tr_static!("editor-db-in-next-month"),
        "thisYear" => tr_static!("editor-db-in-this-year"),
        "pastYear" => tr_static!("editor-db-in-past-year"),
        "nextYear" => tr_static!("editor-db-in-next-year"),
        _ => tr_static!("editor-db-in-this-week"),
    }
}

pub fn moment_label(s: &str) -> Option<&'static str> {
    use folio_i18n::tr_static;
    Some(match s {
        "@today" => tr_static!("editor-db-at-today"),
        "@yesterday" => tr_static!("editor-db-at-yesterday"),
        "@tomorrow" => tr_static!("editor-db-at-tomorrow"),
        "@weekAgo" => tr_static!("editor-db-at-week-ago"),
        "@weekAhead" => tr_static!("editor-db-at-week-ahead"),
        "@monthAgo" => tr_static!("editor-db-at-month-ago"),
        "@monthAhead" => tr_static!("editor-db-at-month-ahead"),
        _ => return None,
    })
}

/// The day a moment is now.
pub fn moment(s: &str, ctx: Ctx) -> Option<DateTime> {
    let today = ctx.today();
    Some(match s {
        "@today" => today,
        "@yesterday" => DateTime(today.0 - DAY_MS),
        "@tomorrow" => DateTime(today.0 + DAY_MS),
        "@weekAgo" => DateTime(today.0 - 7 * DAY_MS),
        "@weekAhead" => DateTime(today.0 + 7 * DAY_MS),
        "@monthAgo" => formula::add_units(today, -1, "months"),
        "@monthAhead" => formula::add_units(today, 1, "months"),
        _ => return None,
    })
}

/// The first and the last day of a stretch.
pub fn stretch(s: &str, ctx: Ctx) -> Option<(i64, i64)> {
    let today = ctx.today();
    let day = today.day();
    let (y, m, _) = today.ymd();
    let months = |n: i64| formula::add_units(today, n, "months").day();
    let first = |y: i64, m: i64| value::days_from_civil(y, m, 1);
    Some(match s {
        "thisWeek" => {
            let from = day - i64::from(today.weekday()) + 1;
            (from, from + 6)
        }
        "pastWeek" => (day - 7, day),
        "nextWeek" => (day, day + 7),
        "thisMonth" => (first(y, m as i64), first(y, m as i64 + 1) - 1),
        "pastMonth" => (months(-1), day),
        "nextMonth" => (day, months(1)),
        "thisYear" => (first(y, 1), first(y + 1, 1) - 1),
        "pastYear" => (months(-12), day),
        "nextYear" => (day, months(12)),
        _ => return None,
    })
}

/// What a condition compares with, as it is read.
pub fn value_label(db: &Database, p: &Property, c: &Condition) -> String {
    let Some(v) = &c.value else { return String::new() };
    if c.op == FilterOp::Within {
        return stretch_label(v.as_str().unwrap_or("")).to_string();
    }
    let one = |s: &str| -> String {
        if s == ME {
            return folio_i18n::tr!("editor-db-me");
        }
        if let Some(m) = moment_label(s) {
            return m.to_string();
        }
        match p.ty {
            PropType::Relation => db.related(p).and_then(|d| d.find(s).map(|r| d.row_title(r))).unwrap_or_else(|| s.to_string()),
            t if t.is_date() => value::pretty_date(s),
            _ => crate::parse_inline(s).into_iter().map(|s| s.text).collect(),
        }
    };
    match v {
        Value::String(s) => one(s),
        Value::Array(a) => a.iter().filter_map(Value::as_str).map(one).collect::<Vec<_>>().join(", "),
        v => display(v),
    }
}

fn text(v: &Value) -> String {
    display(v)
}

/// A date against another: by days, unless both say the time.
fn dates(v: &Value, q: &Value, ctx: Ctx) -> Option<Ordering> {
    let q = q.as_str()?;
    let v = When::parse(v.as_str()?)?;
    let q = match moment(q, ctx) {
        Some(d) => When::day(d),
        None => When::parse(q)?,
    };
    Some(if v.timed && q.timed { v.at.cmp(&q.at) } else { v.at.day().cmp(&q.at.day()) })
}

fn holds(db: &Database, row: &Row, p: &Property, v: &Value, c: &Condition, ctx: Ctx) -> bool {
    let q = c.value.as_ref();
    let ty = p.ty;
    let not = |b: bool, op: FilterOp| b != (c.op == op);
    match c.op {
        FilterOp::Equals | FilterOp::NotEquals => {
            let by_date = q.and_then(|q| dates(v, q, ctx)).filter(|_| ty.is_date() || ty.is_computed());
            let eq = if let Some(o) = by_date {
                o == Ordering::Equal
            } else if let Value::Bool(b) = v {
                q.map(text).is_some_and(|q| q.eq_ignore_ascii_case("true") || q == display(&true.into())) == *b
            } else if ty.is_list() {
                let mut want = names(db, list_of(&sanitize(p, q)));
                let mut have = list_of(v);
                have.sort();
                want.sort();
                have == want
            } else if ty.is_computed() || ty.is_auto() {
                text(v).trim().to_lowercase() == q.map(text).unwrap_or_default().trim().to_lowercase()
            } else {
                text(v) == text(&sanitize(p, q))
            };
            not(eq, FilterOp::NotEquals)
        }
        FilterOp::Contains | FilterOp::NotContains => {
            let needle = q.map(text).unwrap_or_default();
            let has = if needle == ME {
                let me = &db.around.me;
                list_of(v).iter().any(|n| me.iter().any(|m| m == n))
            } else if ty == PropType::Relation {
                list_of(v).contains(&needle) || !needle.starts_with("r_") && cell_text(db, row, p, ctx).to_lowercase().contains(&needle.to_lowercase())
            } else {
                text(v).to_lowercase().contains(&needle.to_lowercase())
            };
            not(has, FilterOp::NotContains)
        }
        FilterOp::StartsWith | FilterOp::EndsWith => {
            let plain = |s: String| crate::parse_inline(&s).into_iter().map(|s| s.text).collect::<String>().trim().to_lowercase();
            let (v, q) = (plain(text(v)), plain(q.map(text).unwrap_or_default()));
            if c.op == FilterOp::StartsWith { v.starts_with(&q) } else { v.ends_with(&q) }
        }
        FilterOp::GreaterThan | FilterOp::LessThan | FilterOp::AtLeast | FilterOp::AtMost => {
            if is_empty_value(v) {
                return false;
            }
            let o = match q.and_then(|q| dates(v, q, ctx)) {
                Some(o) => o,
                None => {
                    let q = if ty.is_computed() || ty.is_auto() {
                        match q {
                            Some(Value::String(s)) => value::parse_num(s).map(value::num_value).unwrap_or(Value::String(s.clone())),
                            Some(o) => o.clone(),
                            None => Value::Null,
                        }
                    } else {
                        sanitize(p, q)
                    };
                    compare(v, &q)
                }
            };
            match c.op {
                FilterOp::GreaterThan => o == Ordering::Greater,
                FilterOp::LessThan => o == Ordering::Less,
                FilterOp::AtLeast => o != Ordering::Less,
                _ => o != Ordering::Greater,
            }
        }
        FilterOp::Within => {
            let Some((from, to)) = q.and_then(Value::as_str).and_then(|s| stretch(s, ctx)) else { return true };
            v.as_str().and_then(value::parse_date).is_some_and(|d| (from..=to).contains(&d.day()))
        }
        FilterOp::IsEmpty => is_empty_value(v),
        FilterOp::IsNotEmpty => !is_empty_value(v),
        FilterOp::InList | FilterOp::NotInList => {
            let Some(Value::Array(opts)) = q else { return false };
            let opts: Vec<String> = opts.iter().map(super::model::elem_string).collect();
            let has = if ty.is_list() { list_of(v).iter().any(|x| opts.contains(x)) } else { opts.contains(&text(v)) };
            not(has, FilterOp::NotInList)
        }
    }
}

/// With the reader in the place of [`ME`].
fn names(db: &Database, v: Vec<String>) -> Vec<String> {
    v.into_iter().map(|n| if n == ME { db.around.me.first().cloned().unwrap_or(n) } else { n }).collect()
}

pub(super) fn matches_condition(db: &Database, row: &Row, c: &Condition, ctx: Ctx) -> bool {
    let Some(p) = db.property(&c.property_id) else { return false };
    let v = resolve(db, row, p, ctx).unwrap_or(Value::Null);
    if let (Some(each), Value::Array(a)) = (c.extra.get(EACH).and_then(Value::as_str), &v) {
        let mut ok = a.iter().map(|x| holds(db, row, p, x, c, ctx));
        return match each {
            "every" => ok.all(|x| x),
            "none" => !ok.any(|x| x),
            _ => ok.any(|x| x),
        };
    }
    holds(db, row, p, &v, c, ctx)
}

pub fn matches_group(db: &Database, row: &Row, g: &Group, ctx: Ctx) -> bool {
    let mut results = g.conditions.iter().map(|c| matches_condition(db, row, c, ctx)).chain(g.groups.iter().filter(|g| !g.is_empty()).map(|sub| matches_group(db, row, sub, ctx)));
    match g.logical {
        Logic::And => results.all(|x| x),
        Logic::Or => {
            let v: Vec<bool> = results.collect();
            v.is_empty() || v.into_iter().any(|x| x)
        }
    }
}

impl Database {
    /// What the filter of a view asks of a row, when it is simple: a new one gets it (a task made in the table of its
    /// project is of that project).
    pub fn defaults(&self, view: &View) -> Vec<(String, Value)> {
        let Some(f) = view.filter.as_ref().filter(|f| f.logical == Logic::And) else { return Vec::new() };
        let of = |c: &Condition| -> Option<(String, Value)> {
            let p = self.property(&c.property_id)?;
            let mut v = c.value.clone()?;
            if v == ME {
                v = self.around.me.first()?.clone().into();
            }
            let s = v.as_str().unwrap_or("");
            // (a whole link in a column of text: the relations of before)
            let whole = match p.ty {
                PropType::Relation => s.starts_with("r_"),
                PropType::Person | PropType::MultiSelect => !s.is_empty(),
                _ => matches!(crate::parse_inline(s).as_slice(), [one] if one.link.is_some()),
            };
            (!p.ty.is_fixed() && !s.starts_with('@') && (c.op == FilterOp::Equals || c.op == FilterOp::Contains && whole)).then(|| (c.property_id.clone(), v))
        };
        f.conditions.iter().filter_map(of).collect()
    }
}

/// What a condition can compare with, to choose from: what is kept and what is read. `None`: it is written.
pub fn choices(db: &Database, p: &Property, c: &Condition) -> Option<Vec<(String, String)>> {
    use folio_i18n::tr;
    let pair = |s: &str| (s.to_string(), s.to_string());
    if c.op == FilterOp::Within {
        return Some(STRETCHES.iter().map(|s| (s.to_string(), stretch_label(s).to_string())).collect());
    }
    match p.ty {
        PropType::Select | PropType::MultiSelect => Some(p.options.iter().map(|o| pair(o)).collect()),
        ty if ty.is_date() => {
            let exact = std::iter::once((String::new(), tr!("editor-db-ui-exact-date")));
            Some(exact.chain(MOMENTS.iter().map(|m| (m.to_string(), moment_label(m).unwrap_or("").to_string()))).collect())
        }
        ty if ty.is_people() => Some(std::iter::once((ME.to_string(), tr!("editor-db-me"))).chain(db.people().iter().map(|n| pair(n))).collect()),
        PropType::Relation => {
            let of = db.related(p)?;
            Some(of.rows.iter().map(|r| of.linked_row(r)).take(300).map(|l| (l.id, if l.title.is_empty() { tr!("editor-db-ui-untitled") } else { l.title })).collect())
        }
        _ => None,
    }
}
