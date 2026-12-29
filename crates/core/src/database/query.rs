//! Reading a database through a view: the value of every cell (formulas and rollups included),
//! filters, sorts, the rows a view shows and how the board, calendar and timeline group them.

use folio_i18n::tr;
use std::cmp::Ordering;

use serde_json::Value;

use super::around::Scope;
use super::filter::matches_group;
use super::formula::{self, FVal};
use super::model::{Database, PropType, Property, Row, View};
use super::rollup;
use super::stamp::stored;
use super::value::{self, Ctx, DateTime, When, compare, display, parse_date};

/// What a cell holds once computed. `Err` is a formula or rollup that cannot be computed.
pub fn resolve(db: &Database, row: &Row, p: &Property, ctx: Ctx) -> Result<Value, String> {
    match p.ty {
        t if t.is_computed() => computed(db, row, p, ctx).map(|v| v.to_json()),
        _ => Ok(stored(row, p, ctx)),
    }
}

/// The value of a formula or a rollup, with its styles, its pages and its dates.
pub fn computed<'a>(db: &'a Database, row: &'a Row, p: &'a Property, ctx: Ctx) -> Result<FVal<'a>, String> {
    formula::property(&Scope { root: db, ctx }, db, row, p, 0)
}

/// The value as the user reads it (errors as `#Error: …`).
pub fn cell_text(db: &Database, row: &Row, p: &Property, ctx: Ctx) -> String {
    let v = stored(row, p, ctx);
    match p.ty {
        t if t.is_computed() => match computed(db, row, p, ctx) {
            Ok(v) => rollup::say(&v, rollup::unit_of(db, p).as_deref()),
            Err(e) => format!("#Error: {e}"),
        },
        t if t.is_date() => value::pretty_date(&display(&v)),
        PropType::Relation => db.linked(row, p).into_iter().map(|l| if l.title.is_empty() { tr!("common-untitled") } else { l.title }).collect::<Vec<_>>().join(", "),
        PropType::Place => super::geo::Place::parse(&display(&v)).map(|p| p.label()).unwrap_or_default(),
        PropType::Id => id_text(p, &v),
        PropType::Number if p.unit.is_some() => v.as_f64().map(|n| value::pretty_num(n, p.unit.as_deref())).unwrap_or_default(),
        _ => display(&v),
    }
}

/// The number of a row, with what goes before it (`TAREA-12`).
pub fn id_text(p: &Property, v: &Value) -> String {
    let n = display(v);
    match p.unit.as_deref().map(str::trim).filter(|u| !u.is_empty() && !n.is_empty()) {
        Some(before) => format!("{before}-{n}"),
        None => n,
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
        let vals: Vec<Vec<Value>> = out.iter().map(|&i| keys.iter().map(|(p, _)| sort_key(db, &db.rows[i], p, ctx)).collect()).collect();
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

/// What a row is sorted by: an option, by its place among them; a relation, by the titles.
fn sort_key(db: &Database, row: &Row, p: &Property, ctx: Ctx) -> Value {
    let v = resolve(db, row, p, ctx).unwrap_or(Value::Null);
    match p.ty {
        PropType::Select => match p.options.iter().position(|o| v == o.as_str()) {
            Some(n) => n.into(),
            None if value::is_empty_value(&v) => Value::Null,
            None => p.options.len().into(),
        },
        PropType::Relation | PropType::Place => Value::String(cell_text(db, row, p, ctx)).pointer("").cloned().filter(|v| !value::is_empty_value(v)).unwrap_or(Value::Null),
        _ => v,
    }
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

/// The days a row takes in a calendar, the first and the last.
pub fn row_days(db: &Database, row: &Row, prop: &str, ctx: Ctx) -> Option<(i64, i64)> {
    let w = When::parse(&display(&resolve(db, row, db.property(prop)?, ctx).ok()?))?;
    Some((w.at.day(), w.last_day()))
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
            // (without a property for the end, that of the date itself)
            let own = || db.property(start).and_then(|p| resolve(db, r, p, ctx).ok()).and_then(|v| When::parse(&display(&v))).map(When::last_day);
            let e = view.timeline_end.as_deref().and_then(|e| row_day(db, r, e, ctx)).or_else(own).unwrap_or(s).max(s);
            Some(Bar { row: i, start: s, end: e })
        })
        .collect()
}
