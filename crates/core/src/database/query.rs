//! Reading a database through a view: the value of every cell (formulas and rollups included),
//! filters, sorts, the rows a view shows and how the board, calendar and timeline group them.

use folio_i18n::tr;
use std::cmp::Ordering;

use serde_json::Value;

use super::formula;
use super::model::{Condition, Database, FilterOp, Group, Logic, PropType, Property, Row, View};
use super::value::{self, Ctx, DateTime, compare, display, is_empty_value, list_of, parse_date, sanitize};

/// What a cell holds once computed. `Err` is a formula or rollup that cannot be computed.
pub fn resolve(db: &Database, row: &Row, p: &Property, ctx: Ctx) -> Result<Value, String> {
    resolve_depth(db, row, p, ctx, 0)
}

pub(crate) fn resolve_depth(db: &Database, row: &Row, p: &Property, ctx: Ctx, depth: usize) -> Result<Value, String> {
    match p.ty {
        PropType::Formula => formula::evaluate(p.formula.as_deref().unwrap_or(""), db, row, ctx, depth).map(|v| v.to_json()),
        PropType::Rollup => rollup(db, row, p, ctx, depth),
        _ => Ok(sanitize(p, row.values.get(&p.id))),
    }
}

/// The value as the user reads it (errors as `#Error: …`).
pub fn cell_text(db: &Database, row: &Row, p: &Property, ctx: Ctx) -> String {
    match resolve(db, row, p, ctx) {
        Ok(v) if p.ty == PropType::Date => value::pretty_date(&display(&v)),
        Ok(Value::Array(a)) if p.ty == PropType::Relation => {
            a.iter().filter_map(|id| id.as_str()).map(|id| db.row(id).map(|r| db.row_title(r)).filter(|t| !t.is_empty()).unwrap_or_else(|| tr!("common-untitled"))).collect::<Vec<_>>().join(", ")
        }
        Ok(Value::Number(n)) if p.unit.is_some() => value::pretty_num(n.as_f64().unwrap_or(0.), p.unit.as_deref()),
        Ok(v) => display(&v),
        Err(e) => format!("#Error: {e}"),
    }
}

/// Rollup operations, as stored (`rollupOperation`) and as shown.
pub fn rollup_ops() -> [(&'static str, &'static str); 6] {
    [
        ("count", folio_i18n::tr_static!("editor-db-rollup-count")),
        ("sum", folio_i18n::tr_static!("editor-db-rollup-sum")),
        ("avg", folio_i18n::tr_static!("editor-db-rollup-avg")),
        ("min", folio_i18n::tr_static!("editor-db-rollup-min")),
        ("max", folio_i18n::tr_static!("editor-db-rollup-max")),
        ("percent_checked", folio_i18n::tr_static!("editor-db-rollup-percent-checked")),
    ]
}

fn rollup(db: &Database, row: &Row, p: &Property, ctx: Ctx, depth: usize) -> Result<Value, String> {
    let (Some(rel), Some(target)) = (p.rollup_relation.as_deref(), p.rollup_target.as_deref()) else { return Ok(Value::Null) };
    let op = p.rollup_op.as_deref().unwrap_or("count").to_lowercase();
    let Some(rel_p) = db.property(rel) else { return Err(tr!("editor-db-fx-relation-gone")) };
    let linked = list_of(&sanitize(rel_p, row.values.get(rel)));
    let related: Vec<&Row> = db.rows.iter().filter(|r| linked.contains(&r.id)).collect();
    if op == "count" {
        return Ok(Value::from(related.len() as i64));
    }
    let Some(tp) = db.property(target) else { return Err(tr!("editor-db-fx-rollup-gone")) };
    if depth >= formula::MAX_DEPTH {
        return Err(tr!("editor-db-fx-circular"));
    }
    let vals: Vec<Value> = related.iter().map(|r| resolve_depth(db, r, tp, ctx, depth + 1).unwrap_or(Value::Null)).collect();
    let nums = || -> Vec<f64> {
        vals.iter()
            .filter_map(|v| match v {
                Value::Number(n) => n.as_f64(),
                Value::String(s) => value::parse_num(s),
                _ => None,
            })
            .collect()
    };
    Ok(match op.as_str() {
        "percent_checked" => {
            if related.is_empty() {
                Value::from(0)
            } else {
                let checked = vals.iter().filter(|v| matches!(v, Value::Bool(true)) || matches!(v, Value::String(s) if s.eq_ignore_ascii_case("true"))).count();
                value::num_value(checked as f64 * 100. / related.len() as f64)
            }
        }
        "sum" => value::num_value(nums().iter().sum()),
        "avg" => {
            if related.is_empty() {
                Value::from(0)
            } else {
                value::num_value(nums().iter().sum::<f64>() / related.len() as f64)
            }
        }
        "min" | "max" => {
            let mut n = nums();
            if n.is_empty() {
                Value::Null
            } else {
                n.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
                value::num_value(if op == "min" { n[0] } else { n[n.len() - 1] })
            }
        }
        _ => Value::Null,
    })
}

// ---------------------------------------------------------------------------------- filters

fn matches_condition(db: &Database, row: &Row, c: &Condition, ctx: Ctx) -> bool {
    let Some(p) = db.property(&c.property_id) else { return false };
    let v = resolve(db, row, p, ctx).unwrap_or(Value::Null);
    let q = c.value.as_ref();
    let text = |v: &Value| display(v);
    match c.op {
        FilterOp::Equals | FilterOp::NotEquals => {
            let eq = if p.ty.is_list() {
                let want = list_of(&sanitize(p, q));
                let mut have = list_of(&v);
                have.sort();
                let mut w = want.clone();
                w.sort();
                have == w
            } else if p.ty.is_computed() {
                text(&v).trim().to_lowercase() == q.map(text).unwrap_or_default().trim().to_lowercase()
            } else {
                text(&v) == text(&sanitize(p, q))
            };
            eq == (c.op == FilterOp::Equals)
        }
        FilterOp::Contains | FilterOp::NotContains => {
            let needle = q.map(text).unwrap_or_default().to_lowercase();
            let hay = if p.ty == PropType::Relation { cell_text(db, row, p, ctx) } else { text(&v) };
            hay.to_lowercase().contains(&needle) == (c.op == FilterOp::Contains)
        }
        FilterOp::GreaterThan | FilterOp::LessThan => {
            let q = if p.ty.is_computed() {
                match q {
                    Some(Value::String(s)) => value::parse_num(s).map(value::num_value).unwrap_or(Value::String(s.clone())),
                    Some(o) => o.clone(),
                    None => Value::Null,
                }
            } else {
                sanitize(p, q)
            };
            if is_empty_value(&v) {
                return false;
            }
            let o = compare(&v, &q);
            if c.op == FilterOp::GreaterThan { o == Ordering::Greater } else { o == Ordering::Less }
        }
        FilterOp::IsEmpty => is_empty_value(&v),
        FilterOp::IsNotEmpty => !is_empty_value(&v),
        FilterOp::InList => {
            let Some(Value::Array(opts)) = q else { return false };
            let opts: Vec<String> = opts.iter().map(super::model::elem_string).collect();
            if p.ty.is_list() { list_of(&v).iter().any(|x| opts.contains(x)) } else { opts.contains(&text(&v)) }
        }
    }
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

/// Indices of the rows `view` shows, filtered and sorted. `search` (the box above the view,
/// not saved) keeps the rows where any visible cell contains it.
pub fn view_rows(db: &Database, view: &View, ctx: Ctx, search: &str) -> Vec<usize> {
    let needle = search.trim().to_lowercase();
    let visible = db.visible_properties(view);
    let mut out: Vec<usize> = (0..db.rows.len())
        .filter(|&i| {
            let r = &db.rows[i];
            if let Some(f) = &view.filter
                && !matches_group(db, r, f, ctx)
            {
                return false;
            }
            needle.is_empty() || visible.iter().any(|p| cell_text(db, r, p, ctx).to_lowercase().contains(&needle) || p.unit.is_some() && resolve(db, r, p, ctx).is_ok_and(|v| display(&v).contains(&needle)))
        })
        .collect();
    let keys: Vec<(&Property, bool)> = view.sorts.iter().filter_map(|s| Some((db.property(&s.property_id)?, s.desc))).collect();
    if !keys.is_empty() {
        let vals: Vec<Vec<Value>> = out.iter().map(|&i| keys.iter().map(|(p, _)| resolve(db, &db.rows[i], p, ctx).unwrap_or(Value::Null)).collect()).collect();
        let mut order: Vec<usize> = (0..out.len()).collect();
        order.sort_by(|&a, &b| {
            for (k, (_, desc)) in keys.iter().enumerate() {
                let o = compare(&vals[a][k], &vals[b][k]);
                let o = if *desc { o.reverse() } else { o };
                if o != Ordering::Equal {
                    return o;
                }
            }
            Ordering::Equal
        });
        out = order.into_iter().map(|i| out[i]).collect();
    }
    out
}

// ------------------------------------------------------------------------------------ board

/// A column of the board: `key` is the value a card dropped there gets ("" for no value).
#[derive(Clone, Debug, PartialEq)]
pub struct BoardColumn {
    pub key: String,
    pub label: String,
    pub rows: Vec<usize>,
}

pub fn no_value() -> String {
    tr!("editor-db-no-status")
}

/// Columns of a board grouped by `group_by`: every option, then "Sin estado", then values that
/// are not options (the old app's order).
pub fn board_columns(db: &Database, group_by: &Property, rows: &[usize]) -> Vec<BoardColumn> {
    let mut cols: Vec<BoardColumn> = Vec::new();
    if group_by.ty == PropType::Select && !group_by.options.is_empty() {
        for o in &group_by.options {
            cols.push(BoardColumn { key: o.clone(), label: o.clone(), rows: Vec::new() });
        }
    }
    let empty_ix = |cols: &mut Vec<BoardColumn>| match cols.iter().position(|c| c.key.is_empty()) {
        Some(i) => i,
        None => {
            cols.push(BoardColumn { key: String::new(), label: no_value(), rows: Vec::new() });
            cols.len() - 1
        }
    };
    if !cols.is_empty() {
        empty_ix(&mut cols);
    }
    for &i in rows {
        let raw = db.rows[i].values.get(&group_by.id).map(|v| if v.is_null() { String::new() } else { display(v) }).unwrap_or_default();
        let key = raw.trim().to_string();
        let ix = if key.is_empty() {
            empty_ix(&mut cols)
        } else {
            match cols.iter().position(|c| c.key == key) {
                Some(i) => i,
                None => {
                    cols.push(BoardColumn { key: key.clone(), label: key, rows: Vec::new() });
                    cols.len() - 1
                }
            }
        };
        cols[ix].rows.push(i);
    }
    cols
}

// --------------------------------------------------------------------------- calendar, timeline

/// Day number of a row's date property, if it has a date.
pub fn row_day(db: &Database, row: &Row, prop: &str, ctx: Ctx) -> Option<i64> {
    let p = db.property(prop)?;
    let v = resolve(db, row, p, ctx).ok()?;
    parse_date(&display(&v)).map(DateTime::day)
}

/// A bar of the timeline: start and end days (end inclusive, at least the start).
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub row: usize,
    pub start: i64,
    pub end: i64,
}

pub fn timeline_bars(db: &Database, view: &View, rows: &[usize], ctx: Ctx) -> Vec<Bar> {
    let Some(start) = view.timeline_start.as_deref() else { return Vec::new() };
    rows.iter()
        .filter_map(|&i| {
            let r = &db.rows[i];
            let s = row_day(db, r, start, ctx)?;
            let e = view.timeline_end.as_deref().and_then(|e| row_day(db, r, e, ctx)).unwrap_or(s).max(s);
            Some(Bar { row: i, start: s, end: e })
        })
        .collect()
}
