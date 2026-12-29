//! How a cell reads (the same in the table, the cards and the row sheet).

use folio_i18n::tr;
use folio_core::database::formula::FVal;
use folio_core::database::geo::Place;
use folio_core::database::{Ctx, Database, PropType, Property, Row, query, rollup, unit_of, value};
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
    if let PropType::Relation = p.ty {
        let items = db.linked(row, p).into_iter().map(|l| (if l.title.is_empty() { tr!("editor-db-ui-untitled") } else { l.title }, t.info)).collect();
        return chips(t, items, wrap);
    }
    if p.ty.is_computed() {
        return match query::computed(db, row, p, ctx) {
            Ok(FVal::Bool(b)) => check(t, b),
            Ok(v) => {
                let unit = unit_of(db, p);
                let d = if matches!(v, FVal::Num(_)) || !matches!(v, FVal::Rich(_) | FVal::List(_) | FVal::Page(..)) {
                    let d = div().min_w_0().text_color(t.text_secondary).child(SharedString::from(rollup::say(&v, unit.as_deref())));
                    if wrap { d } else { d.truncate() }
                } else {
                    rich(t, v.spans(), t.text_secondary, wrap)
                };
                if right && matches!(v, FVal::Num(_)) { div().w_full().flex().justify_end().child(d).into_any_element() } else { d.into_any_element() }
            }
            Err(e) => failed(t, e),
        };
    }
    let resolved = query::resolve(db, row, p, ctx);
    let v = match resolved {
        Ok(v) => v,
        Err(e) => return failed(t, e),
    };
    let number = |v: &Value| match (v.as_f64(), &p.unit) {
        (Some(f), Some(u)) => value::pretty_num(f, Some(u)),
        _ => value::display(v),
    };
    match p.ty {
        PropType::Text | PropType::AiGenerated => {
            // Links (web addresses, page mentions) read as links; Ctrl+click opens them.
            let spans = folio_core::parse_inline(&value::display(&v));
            if !spans.iter().any(|s| s.link.is_some() || s.marks.ink.is_some() || s.marks.highlight.is_some()) {
                return text(spans.into_iter().map(|s| s.text).collect());
            }
            rich(t, spans, t.text, wrap).into_any_element()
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
        PropType::Date | PropType::CreatedTime | PropType::EditedTime => text(value::pretty_date(&value::display(&v))),
        PropType::Checkbox => check(t, v == Value::Bool(true)),
        PropType::Select => {
            let s = value::display(&v);
            if s.trim().is_empty() { div().into_any_element() } else { chips(t, vec![(s.clone(), option_color(t, p, &s))], false) }
        }
        PropType::MultiSelect => chips(t, value::list_of(&v).into_iter().map(|s| (s.clone(), option_color(t, p, &s))).collect(), wrap),
        PropType::Files => chips(t, value::list_of(&v).into_iter().map(|s| (super::media::file_entry(&s).0, t.text_faint)).collect(), wrap),
        PropType::Person | PropType::CreatedBy | PropType::EditedBy => {
            let one = |n: String| div().flex_none().max_w(px(220.)).flex().items_center().gap(t.space_1).child(ui::face(t, &n)).child(div().truncate().child(SharedString::from(n)));
            div().flex().items_center().gap(t.space_1_5).min_w_0().overflow_hidden().text_color(t.text).when(wrap, |d| d.flex_wrap()).children(value::list_of(&v).into_iter().map(one)).into_any_element()
        }
        PropType::Place => match Place::parse(&value::display(&v)) {
            Some(p) => div().flex().items_center().gap(t.space_1).min_w_0().text_color(t.text).child(Icon::new(IconName::MapPin).size(t.icon_xs).color(if p.at.is_some() { t.accent } else { t.text_faint })).child(div().min_w_0().truncate().child(SharedString::from(p.label()))).into_any_element(),
            None => div().into_any_element(),
        },
        PropType::Id => muted(query::id_text(p, &v)),
        PropType::Relation | PropType::Formula | PropType::Rollup => div().into_any_element(),
    }
}

/// Text with its styles and links.
fn rich(t: &Tokens, spans: Vec<folio_core::Span>, color: gpui::Hsla, wrap: bool) -> gpui::Div {
    let mut plain = String::new();
    let mut hl = Vec::new();
    for sp in spans {
        let at = plain.len();
        plain.push_str(&sp.text);
        let mut h = gpui::HighlightStyle::default();
        if sp.link.is_some() {
            (h.color, h.underline) = (Some(t.accent_text), Some(gpui::UnderlineStyle { thickness: px(1.), color: Some(t.accent_text), wavy: false }));
        }
        if sp.marks.bold {
            h.font_weight = Some(gpui::FontWeight::SEMIBOLD);
        }
        if sp.marks.italic {
            h.font_style = Some(gpui::FontStyle::Italic);
        }
        if sp.marks.strike {
            h.strikethrough = Some(gpui::StrikethroughStyle { thickness: px(1.), color: None });
        }
        if let Some(i) = sp.marks.ink {
            h.color = Some(crate::theme::ink(&t.inks, i));
        }
        if let Some(i) = sp.marks.highlight {
            h.background_color = Some(crate::theme::mark(&t.highlighters, i));
        }
        if h != Default::default() && at < plain.len() {
            hl.push((at..plain.len(), h));
        }
    }
    let d = div().min_w_0().text_color(color).child(gpui::StyledText::new(SharedString::from(plain)).with_highlights(hl));
    if wrap { d } else { d.truncate() }
}

fn failed(t: &Tokens, e: String) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(t.space_1)
        .min_w_0()
        .text_color(t.danger_text)
        .child(Icon::new(IconName::CircleAlert).size(t.icon_xs).color(t.danger))
        .child(div().truncate().child(SharedString::from(e)))
        .into_any_element()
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
