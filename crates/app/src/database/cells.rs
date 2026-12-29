//! How a cell reads (the same in the table, the cards and the row sheet).

use folio_i18n::tr;
use folio_core::database::{Ctx, Database, PropType, Property, Row, query, value};
use folio_ui::{Icon, IconName, Tokens};
use gpui::{AnyElement, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px};
use serde_json::Value;

use super::ui;

/// Text of a file entry: its last path segment.
pub use folio_interop::cell_files::name_of as file_name;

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

/// A property in a card. What is only on or off says of what.
pub fn card_line(t: &Tokens, db: &Database, row: &Row, p: &Property, ctx: Ctx, wrap: bool) -> AnyElement {
    let cell = cell_view(t, db, row, p, ctx, wrap, false);
    let line = div().text_size(t.text_xs).overflow_hidden();
    if p.ty != PropType::Checkbox {
        return line.child(cell).into_any_element();
    }
    line.flex().items_center().gap(t.space_1_5).child(cell).child(div().truncate().text_color(t.text_secondary).child(SharedString::from(p.name.clone()))).into_any_element()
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
    let number = |v: &Value| match (v.as_f64(), &p.unit) {
        (Some(f), Some(u)) => value::pretty_num(f, Some(u)),
        _ => value::display(v),
    };
    match p.ty {
        PropType::Text | PropType::AiGenerated => {
            // Links (web addresses, page mentions) read as links; Ctrl+click opens them.
            let spans = folio_core::parse_inline(&value::display(&v));
            if !spans.iter().any(|s| s.link.is_some()) {
                return text(spans.into_iter().map(|s| s.text).collect());
            }
            let mut plain = String::new();
            let mut hl = Vec::new();
            for sp in spans {
                let at = plain.len();
                plain.push_str(&sp.text);
                if sp.link.is_some() {
                    hl.push((at..plain.len(), gpui::HighlightStyle { color: Some(t.accent_text), underline: Some(gpui::UnderlineStyle { thickness: px(1.), color: Some(t.accent_text), wavy: false }), ..Default::default() }));
                }
            }
            let styled = gpui::StyledText::new(SharedString::from(plain)).with_highlights(hl);
            let d = div().min_w_0().text_color(t.text);
            if wrap { d.child(styled).into_any_element() } else { d.truncate().child(styled).into_any_element() }
        }
        PropType::Url | PropType::Email | PropType::Phone => div()
            .min_w_0()
            .truncate()
            .text_color(t.accent_text)
            .text_decoration_1()
            .text_decoration_color(folio_ui::mix(t.accent_text, t.surface_sunken, 0.45))
            .child(SharedString::from(value::display(&v)))
            .into_any_element(),
        PropType::Number if right => div().w_full().flex().justify_end().child(text(number(&v))).into_any_element(),
        PropType::Number => text(number(&v)),
        PropType::Date => text(value::pretty_date(&value::display(&v))),
        PropType::Checkbox => check(t, v == Value::Bool(true)),
        PropType::Select => {
            let s = value::display(&v);
            if s.trim().is_empty() { div().into_any_element() } else { chips(t, vec![(s.clone(), option_color(t, p, &s))], false) }
        }
        PropType::MultiSelect => chips(t, value::list_of(&v).into_iter().map(|s| (s.clone(), option_color(t, p, &s))).collect(), wrap),
        PropType::Files => chips(t, value::list_of(&v).into_iter().map(|s| (super::media::file_entry(&s).0, t.text_faint)).collect(), wrap),
        PropType::Relation => {
            let items = value::list_of(&v).into_iter().map(|id| (db.row(&id).map(|r| db.row_title(r)).filter(|s| !s.is_empty()).unwrap_or_else(|| tr!("editor-db-ui-untitled").into()), t.info)).collect();
            chips(t, items, wrap)
        }
        PropType::Formula | PropType::Rollup => match v {
            Value::Bool(b) => check(t, b),
            Value::Number(_) if right => div().w_full().flex().justify_end().child(muted(number(&v))).into_any_element(),
            v @ Value::Number(_) => muted(number(&v)),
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

/// A small "open" button for a cell with a link (shown on hover in the table, always in the sheet).
pub fn open_button(t: &Tokens, id: SharedString, title: &str) -> gpui::Stateful<gpui::Div> {
    let _ = title;
    div()
        .id(id)
        .flex_none()
        .size(px(20.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(t.radius_xs)
        .bg(t.surface_raised)
        .border_1()
        .border_color(t.border_subtle)
        .cursor_pointer()
        .hover(|s| s.bg(t.surface_hover).border_color(t.border_strong))
        .child(Icon::new(IconName::ArrowUpRight).size(t.icon_xs).color(t.text_secondary))
}
