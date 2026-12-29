//! What each row says of itself without anyone writing it: when and by whom it was made and changed, and its number.

use serde_json::Value;

use super::model::{Database, PropType, Property, Row};
use super::value::{Ctx, DateTime, When, sanitize};

// In the row, next to its values. Times, in Unix milliseconds.
pub const MADE: &str = "createdAt";
pub const MADE_BY: &str = "createdBy";
pub const CHANGED: &str = "editedAt";
pub const CHANGED_BY: &str = "editedBy";
pub const NUMBER: &str = "number";

/// What a cell keeps, before anything is worked out.
pub fn stored(row: &Row, p: &Property, ctx: Ctx) -> Value {
    let said = |k: &str, or: &str| row.extra.get(k).or_else(|| row.extra.get(or)).cloned().unwrap_or(Value::Null);
    let time = |v: Value| match v.as_i64() {
        Some(ms) => Value::String(When::time(DateTime(ms + ctx.offset_ms)).iso()),
        None => Value::String(String::new()),
    };
    let who = |v: Value| Value::String(v.as_str().unwrap_or_default().to_string());
    match p.ty {
        PropType::CreatedTime => time(said(MADE, "")),
        PropType::EditedTime => time(said(CHANGED, MADE)),
        PropType::CreatedBy => who(said(MADE_BY, "")),
        PropType::EditedBy => who(said(CHANGED_BY, MADE_BY)),
        PropType::Id => said(NUMBER, ""),
        _ => sanitize(p, row.values.get(&p.id)),
    }
}

impl Database {
    /// Say when, and by whom, the rows changed since `before`.
    pub fn stamp(&mut self, before: &Database, now_ms: i64, who: Option<&str>) {
        let has = |t: &[PropType]| self.properties.iter().any(|p| t.contains(&p.ty));
        let edits = has(&[PropType::EditedTime, PropType::EditedBy]);
        let numbers = has(&[PropType::Id]);
        let who = who.map(str::trim).filter(|w| !w.is_empty());
        for r in &mut self.rows {
            let (at, by) = match before.find(&r.id) {
                None => {
                    for k in [CHANGED, CHANGED_BY, NUMBER] {
                        r.extra.remove(k);
                    }
                    (MADE, MADE_BY)
                }
                Some(b) if edits && b.values != r.values => (CHANGED, CHANGED_BY),
                Some(_) => continue,
            };
            r.extra.insert(at.into(), now_ms.into());
            match who {
                Some(w) => r.extra.insert(by.into(), w.into()),
                None => r.extra.remove(by),
            };
        }
        if numbers {
            self.number_rows();
        }
    }
}
