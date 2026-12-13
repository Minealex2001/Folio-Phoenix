//! How a cell reads (the same in the table, the cards and the row sheet).

use folio_core::database::{Ctx, Database, PropType, Property, Row, query, value};
use folio_ui::{Icon, IconName, Tokens};
use gpui::{AnyElement, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px};
use serde_json::Value;

use super::ui;

/// Text of a file entry: its last path segment.
pub fn file_name(s: &str) -> String {
    let s = s.trim_end_matches('/');
    s.rsplit(['/', '\\']).next().unwrap_or(s).to_string()
}

/// Chips for the values of a list cell (selection, files, relation).
fn chips(t: &Tokens, items: Vec<(String, gpui::Hsla)>, wrap: bool) -> AnyElement {
    let mut d = div().flex().items_center().gap(t.space_1).min_w_0().overflow_hidden();
    if wrap {
        d = d.flex_wrap();
    }
    d.children(items.into_iter().map(|(s, c)| ui::chip(t, &s, c))).into_any_element()
}

pub fn option_color(t: &Tokens, p: &Property, v: &str) -> gpui::Hsla {
    match p.options.iter().position(|o| o == v) {
        Some(i) => ui::tint(t, i + 1),
        None => ui::tint(t, 0),
    }
}

/// The cell of `row` for `p`, as shown (one line unless `wrap`).
/// `right`: numbers to the right (the table's columns).
pub fn cell_view(t: &Tokens, db: &Database, row: &Row, p: &Property, ctx: Ctx, wrap: bool, right: bool) -> AnyElement {
    let muted = |s: String| div().min_w_0().truncate().text_color(t.text_secondary).child(SharedString::from(s)).into_any_element();
    let text = |s: String| {
        let d = div().min_w_0().text_color(t.text);
        if wrap { d.child(SharedString::from(s)).into_any_element() } else { d.truncate().child(SharedString::from(s)).into_any_element() }
    };
    let resolved = query::resolve(db, row, p, ctx);
    let v = match resolved {
        Ok(v) => v,
        Err(e) => {
            return div()
                .flex()
                .items_center()
                .gap(t.space_1)
                .min_w_0()
                .text_color(t.danger_text)
                .child(Icon::new(IconName::CircleAlert).size(t.icon_xs).color(t.danger))
                .child(div().truncate().child(SharedString::from(e)))
                .into_any_element();
        }
    };
    match p.ty {
        PropType::Text | PropType::AiGenerated => text(crate::tasks::plain_text(&value::display(&v))),
        PropType::Url | PropType::Email | PropType::Phone => {
            div().min_w_0().truncate().text_color(t.accent_text).child(SharedString::from(value::display(&v))).into_any_element()
        }
        PropType::Number if right => div().w_full().flex().justify_end().child(text(value::display(&v))).into_any_element(),
        PropType::Number => text(value::display(&v)),
        PropType::Date => text(value::pretty_date(&value::display(&v))),
        PropType::Checkbox => check(t, v == Value::Bool(true)),
        PropType::Select => {
            let s = value::display(&v);
            if s.trim().is_empty() { div().into_any_element() } else { chips(t, vec![(s.clone(), option_color(t, p, &s))], false) }
        }
        PropType::MultiSelect => chips(t, value::list_of(&v).into_iter().map(|s| (s.clone(), option_color(t, p, &s))).collect(), wrap),
        PropType::Files => chips(t, value::list_of(&v).into_iter().map(|s| (file_name(&s), t.text_faint)).collect(), wrap),
        PropType::Relation => {
            let items = value::list_of(&v).into_iter().map(|id| (db.row(&id).map(|r| db.row_title(r)).filter(|s| !s.is_empty()).unwrap_or_else(|| "Sin título".into()), t.info)).collect();
            chips(t, items, wrap)
        }
        PropType::Formula | PropType::Rollup => match v {
            Value::Bool(b) => check(t, b),
            Value::Number(_) if right => div().w_full().flex().justify_end().child(muted(value::display(&v))).into_any_element(),
            other => muted(value::display(&other)),
        },
    }
}

pub fn check(t: &Tokens, on: bool) -> AnyElement {
    div()
        .flex_none()
        .size(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(t.radius_xs)
        .border_1()
        .border_color(if on { t.accent } else { t.border_strong })
        .when(on, |d| d.bg(t.accent))
        .children(on.then(|| Icon::new(IconName::Check).size(t.icon_xs).color(t.on_accent)))
        .into_any_element()
}
