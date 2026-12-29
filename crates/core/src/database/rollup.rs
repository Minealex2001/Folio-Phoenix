//! Rollups: something worked out from a property of the pages of a relation.

use std::cmp::Ordering;

use folio_i18n::{tr, tr_static};

use super::around::Scope;
use super::formula::{self, FVal};
use super::model::{Database, PropType, Property, Row};
use super::value::{self, When, list_of, sanitize};

/// Rollup operations, as stored (`rollupOperation`) and as shown.
pub fn rollup_ops() -> [(&'static str, &'static str); 22] {
    [
        ("show_original", tr_static!("editor-db-rollup-show")),
        ("show_unique", tr_static!("editor-db-rollup-show-unique")),
        ("count", tr_static!("editor-db-rollup-count")),
        ("count_values", tr_static!("editor-db-rollup-count-values")),
        ("unique", tr_static!("editor-db-rollup-unique")),
        ("empty", tr_static!("editor-db-rollup-empty")),
        ("not_empty", tr_static!("editor-db-rollup-not-empty")),
        ("percent_empty", tr_static!("editor-db-rollup-percent-empty")),
        ("percent_not_empty", tr_static!("editor-db-rollup-percent-not-empty")),
        ("sum", tr_static!("editor-db-rollup-sum")),
        ("avg", tr_static!("editor-db-rollup-avg")),
        ("median", tr_static!("editor-db-rollup-median")),
        ("min", tr_static!("editor-db-rollup-min")),
        ("max", tr_static!("editor-db-rollup-max")),
        ("range", tr_static!("editor-db-rollup-range")),
        ("earliest_date", tr_static!("editor-db-rollup-earliest")),
        ("latest_date", tr_static!("editor-db-rollup-latest")),
        ("date_range", tr_static!("editor-db-rollup-date-range")),
        ("checked", tr_static!("editor-db-rollup-checked")),
        ("unchecked", tr_static!("editor-db-rollup-unchecked")),
        ("percent_checked", tr_static!("editor-db-rollup-percent-checked")),
        ("percent_unchecked", tr_static!("editor-db-rollup-percent-unchecked")),
    ]
}

/// Whether an operation says something of a property like `p`. What a formula gives is not known: all of them.
pub fn rollup_fits(op: &str, p: &Property) -> bool {
    let any = p.ty.is_computed();
    match op {
        "sum" | "avg" | "median" | "min" | "max" | "range" => any || p.ty == PropType::Number,
        "earliest_date" | "latest_date" | "date_range" => any || p.ty.is_date(),
        "checked" | "unchecked" | "percent_checked" | "percent_unchecked" => any || p.ty == PropType::Checkbox,
        _ => true,
    }
}

/// The mean or the one in the middle.
pub(super) fn middle(n: &mut [f64], mean: bool) -> Option<f64> {
    if n.is_empty() {
        return None;
    }
    if mean {
        return Some(n.iter().sum::<f64>() / n.len() as f64);
    }
    n.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
    let m = n.len() / 2;
    Some(if n.len() % 2 == 1 { n[m] } else { (n[m - 1] + n[m]) / 2. })
}

pub(super) fn work_out<'a>(scope: &Scope<'a>, db: &'a Database, row: &'a Row, p: &'a Property, depth: usize) -> Result<FVal<'a>, String> {
    let (Some(rel), Some(target)) = (p.rollup_relation.as_deref(), p.rollup_target.as_deref()) else { return Ok(FVal::Empty) };
    let op = p.rollup_op.as_deref().unwrap_or("count").to_lowercase();
    let Some(rel_p) = db.property(rel) else { return Err(tr!("editor-db-fx-relation-gone")) };
    let Some(to) = scope.target(db, rel_p) else { return Ok(FVal::Empty) };
    let related: Vec<&Row> = list_of(&sanitize(rel_p, row.values.get(rel))).iter().filter_map(|id| to.find(id)).collect();
    if op == "count" {
        return Ok(FVal::Num(related.len() as f64));
    }
    let Some(tp) = to.property(target) else { return Err(tr!("editor-db-fx-rollup-gone")) };
    if depth + 1 >= formula::MAX_DEPTH {
        return Err(tr!("editor-db-fx-circular"));
    }
    let vals: Vec<FVal> = related.iter().map(|r| formula::property(scope, to, r, tp, depth + 1).unwrap_or(FVal::Empty)).collect();
    let all = vals.len() as f64;
    let share = |n: usize| if all == 0. { 0. } else { n as f64 * 100. / all };
    let filled = vals.iter().filter(|v| !v.is_empty()).count();
    let on = vals.iter().filter(|v| matches!(v, FVal::Bool(true)) || matches!(v, FVal::Text(s) if s.eq_ignore_ascii_case("true"))).count();
    let nums = || -> Vec<f64> { vals.iter().filter_map(FVal::number).collect() };
    let dates = || vals.iter().flat_map(|v| if let FVal::List(l) = v { l.iter().filter_map(FVal::when).collect() } else { v.when().into_iter().collect::<Vec<When>>() });
    let ends = |max: bool| {
        let it = nums().into_iter();
        if max { it.reduce(f64::max) } else { it.reduce(f64::min) }
    };
    // What is in all of them, one by one.
    let each = || vals.iter().flat_map(|v| if let FVal::List(l) = v { l.clone() } else { vec![v.clone()] }).filter(|v| !v.is_empty());
    let distinct = || {
        let mut out: Vec<FVal> = Vec::new();
        for v in each() {
            if !out.iter().any(|o| o.same(&v)) {
                out.push(v);
            }
        }
        out
    };
    let or_empty = |n: Option<f64>| n.map_or(FVal::Empty, FVal::Num);
    Ok(match op.as_str() {
        "show_original" => FVal::List(each().collect()),
        "show_unique" => FVal::List(distinct()),
        "unique" => FVal::Num(distinct().len() as f64),
        "count_values" => FVal::Num(each().count() as f64),
        "empty" => FVal::Num(all - filled as f64),
        "not_empty" => FVal::Num(filled as f64),
        "percent_empty" => FVal::Num(share(vals.len() - filled)),
        "percent_not_empty" => FVal::Num(share(filled)),
        "checked" => FVal::Num(on as f64),
        "unchecked" => FVal::Num(all - on as f64),
        "percent_checked" => FVal::Num(share(on)),
        "percent_unchecked" => FVal::Num(share(vals.len() - on)),
        "sum" => FVal::Num(nums().iter().sum()),
        "avg" => FVal::Num(middle(&mut nums(), true).unwrap_or(0.)),
        "median" => or_empty(middle(&mut nums(), false)),
        "min" | "max" => or_empty(ends(op == "max")),
        "range" => or_empty(ends(true).zip(ends(false)).map(|(a, b)| a - b)),
        "earliest_date" => dates().min_by_key(|w| w.at).map_or(FVal::Empty, |w| FVal::Date(When { end: None, ..w })),
        "latest_date" => dates().max_by_key(|w| w.end.unwrap_or(w.at)).map_or(FVal::Empty, |w| FVal::Date(When { at: w.end.unwrap_or(w.at), end: None, ..w })),
        "date_range" => match (dates().map(|w| w.at).min(), dates().map(|w| w.end.unwrap_or(w.at)).max()) {
            (Some(a), Some(b)) => FVal::Date(When { at: a, timed: dates().any(|w| w.timed), end: Some(b).filter(|b| *b != a) }),
            _ => FVal::Empty,
        },
        _ => FVal::Empty,
    })
}

/// What the numbers of a property are of: its own unit, or that of what a rollup adds.
pub fn unit_of(db: &Database, p: &Property) -> Option<String> {
    fn of<'a>(scope: &Scope<'a>, db: &'a Database, p: &'a Property, depth: usize) -> Option<String> {
        if p.unit.is_some() || p.ty != PropType::Rollup || depth > 4 {
            return p.unit.clone();
        }
        match p.rollup_op.as_deref().unwrap_or("count") {
            op if op.starts_with("percent") => Some("%".into()),
            "sum" | "avg" | "median" | "min" | "max" | "range" | "show_original" | "show_unique" => {
                let to = scope.target(db, db.property(p.rollup_relation.as_deref()?)?)?;
                of(scope, to, to.property(p.rollup_target.as_deref()?)?, depth + 1)
            }
            _ => None,
        }
    }
    of(&Scope { root: db, ctx: Default::default() }, db, p, 0)
}

/// A value as it is read, its numbers with their unit.
pub fn say(v: &FVal, unit: Option<&str>) -> String {
    match v {
        FVal::Num(n) if unit.is_some() => value::pretty_num(*n, unit),
        FVal::Bool(b) => value::display(&(*b).into()),
        FVal::List(l) => l.iter().map(|v| say(v, unit)).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
        v => v.text(),
    }
}
