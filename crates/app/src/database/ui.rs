//! Small pieces the database views share: menu rows, popover panels, chips and their colours.

use folio_ui::{Icon, IconName, Tokens, mix};
use gpui::{AnyElement, FontWeight, Hsla, IntoElement, ParentElement, Pixels, Point, SharedString, Styled, anchored, deferred, div, prelude::*, px};

use folio_core::database::{PropType, ViewType};

/// Colour of option `i` of a selection (cycling through the design's tints).
pub fn tint(t: &Tokens, i: usize) -> Hsla {
    let palette = [t.text_faint, t.info, t.success, t.warning, t.violet, t.danger, t.accent];
    palette[i % palette.len()]
}

/// A rounded chip for a selection value.
pub fn chip(t: &Tokens, text: &str, color: Hsla) -> AnyElement {
    div()
        .flex_none()
        .max_w(px(220.))
        .h(px(20.))
        .px(t.space_1_5)
        .flex()
        .items_center()
        .rounded(t.radius_sm)
        .bg(mix(color, t.surface, 0.18))
        .border_1()
        .border_color(mix(color, t.surface, 0.32))
        .text_size(t.text_xs)
        .text_color(t.text_strong)
        .child(div().truncate().child(SharedString::from(text.to_string())))
        .into_any_element()
}

pub fn prop_icon(ty: PropType) -> IconName {
    match ty {
        PropType::Text => IconName::Type,
        PropType::Number => IconName::Hash,
        PropType::Select => IconName::Tag,
        PropType::MultiSelect => IconName::ListChecks,
        PropType::Date => IconName::Calendar,
        PropType::Checkbox => IconName::SquareCheck,
        PropType::Url => IconName::Link,
        PropType::Email => IconName::AtSign,
        PropType::Phone => IconName::MessageSquare,
        PropType::Files => IconName::Paperclip,
        PropType::Relation => IconName::ArrowUpRight,
        PropType::Rollup => IconName::Layers,
        PropType::Formula => IconName::Code,
        PropType::AiGenerated => IconName::Sparkles,
        PropType::Person | PropType::CreatedBy | PropType::EditedBy => IconName::User,
        PropType::Place => IconName::MapPin,
        PropType::CreatedTime | PropType::EditedTime => IconName::Clock,
        PropType::Id => IconName::Hash,
    }
}

pub fn view_icon(ty: ViewType) -> IconName {
    match ty {
        ViewType::Table => IconName::Table,
        ViewType::List => IconName::List,
        ViewType::Board => IconName::LayoutGrid,
        ViewType::Calendar => IconName::Calendar,
        ViewType::Gallery => IconName::Image,
        ViewType::Timeline => IconName::Clock,
        ViewType::Chart => IconName::ChartPie,
        ViewType::Panel => IconName::LayoutDashboard,
        ViewType::Form => IconName::ListChecks,
        ViewType::Map => IconName::MapPin,
    }
}

/// Someone, in small.
pub fn face(t: &Tokens, name: &str) -> AnyElement {
    folio_ui::prelude::Avatar::new(name.to_string()).size(folio_ui::prelude::ControlSize::Sm).diameter(t.icon_md + px(3.)).into_any_element()
}

/// One of a few choices side by side.
pub fn segment(t: &Tokens, id: SharedString, says: &str, on: bool) -> folio_ui::Tap {
    folio_ui::tap(id)
        .flex_1()
        .h(t.control_sm)
        .flex()
        .items_center()
        .justify_center()
        .rounded(t.radius_sm)
        .border_1()
        .border_color(if on { t.accent_border } else { t.border })
        .bg(if on { t.accent_faint } else { t.surface })
        .text_size(t.text_xs)
        .text_color(if on { t.accent_text } else { t.text })
        .cursor_pointer()
        .child(SharedString::from(says.to_string()))
}

/// The frame of a menu or popover.
pub fn panel(t: &Tokens, width: Pixels) -> gpui::Div {
    div()
        .w(width)
        .flex_none()
        .p(t.space_1)
        .rounded(t.radius_md)
        .bg(t.surface_raised)
        .border_1()
        .border_color(t.border)
        .shadow(t.shadow_raised())
        .flex()
        .flex_col()
}

/// A section title inside a menu.
pub fn label(t: &Tokens, text: &str) -> AnyElement {
    div().px(t.space_2).pt(t.space_1_5).pb(t.space_1).text_size(t.text_xs).font_weight(FontWeight::MEDIUM).text_color(t.text_faint).child(SharedString::from(text.to_string())).into_any_element()
}

pub fn sep(t: &Tokens) -> AnyElement {
    div().flex_none().h_px().mx(t.space_1).my(t.space_1).bg(t.border_subtle).into_any_element()
}

/// The look of a menu row (the caller adds the id and the click).
pub fn row(t: &Tokens, icon: Option<IconName>, text: &str, checked: bool, danger: bool) -> gpui::Div {
    let (fg, ic) = if danger { (t.danger_text, t.danger) } else { (t.text, t.text_secondary) };
    let hover = if danger { t.danger_soft } else { t.surface_raised_hover };
    div()
        .flex_none()
        .h(t.tree_row)
        .px(t.space_2)
        .flex()
        .items_center()
        .gap(t.space_2)
        .rounded(t.radius_sm)
        .text_size(t.text_sm)
        .text_color(fg)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .children(icon.map(|i| Icon::new(i).size(t.icon_md).color(ic)))
        .child(div().flex_1().min_w_0().truncate().child(SharedString::from(text.to_string())))
        .children(checked.then(|| Icon::new(IconName::Check).size(t.icon_sm).color(t.accent)))
}

/// A popover at `at` (window coordinates) that stays inside the window, pops in, and never lets
/// a press through to what is under it. Pressing outside closes it (the owner's `on_out`).
pub fn overlay(t: &Tokens, at: Point<Pixels>, epoch: usize, key: &str, content: gpui::Div, on_out: impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static) -> AnyElement {
    let body = div()
        .id(SharedString::from(format!("db-pop-{key}")))
        .occlude()
        // A real press must not move the focus away from a field inside (GPUI focus theft).
        .on_mouse_down_out(on_out)
        // Tall menus (the formula help, a long filter) scroll inside.
        .max_h(px(520.))
        .flex()
        .flex_col()
        .overflow_y_scroll()
        .rounded(t.radius_md)
        .shadow(t.shadow_raised())
        .child(content);
    let anim = folio_ui::motion::pop_in(body, folio_ui::motion::replay_id(SharedString::from(format!("db-pop-a-{key}")), epoch), t);
    deferred(anchored().position(at).snap_to_window_with_margin(px(8.)).child(anim)).with_priority(4).into_any_element()
}

/// A small flat button of the toolbar.
pub fn tool(t: &Tokens, id: impl Into<gpui::ElementId>, icon: IconName, text: Option<String>, active: bool) -> folio_ui::Tap {
    folio_ui::tap(id)
        .flex_none()
        .h(t.control_sm)
        .px(t.space_2)
        .flex()
        .items_center()
        .gap(t.space_1_5)
        .rounded(t.radius_sm)
        .text_size(t.text_meta)
        .text_color(if active { t.accent_text } else { t.text_secondary })
        .when(active, |d| d.bg(t.accent_faint))
        .cursor_pointer()
        .hover(|s| s.bg(t.surface_hover).text_color(t.text_strong))
        .child(Icon::new(icon).size(t.icon_sm).color(if active { t.accent } else { t.text_faint }))
        .children(text.map(SharedString::from))
}
