//! Rendering of a single block (one row of the page list).

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use gpui::{
    AnyElement, FontStyle, FontWeight, HighlightStyle, IntoElement, MouseButton, ParentElement,
    Point, SharedString, StrikethroughStyle, Styled, StyledText, TextLayout, UnderlineStyle,
    WeakEntity, div, prelude::*, px,
};

use folio_ui::primitives::Checkbox;
use folio_ui::{Icon, IconName};

use crate::model::{DocBlock, Kind};
use crate::page::PageView;
use crate::theme::Theme;

/// Inline-formatted text of a block as a wrapping `StyledText`, plus its text
/// layout (for turning a click into a character index once it was painted).
pub fn rich_text(
    block: &DocBlock,
    theme: &Theme,
    muted_strike: bool,
) -> (AnyElement, Option<TextLayout>) {
    if block.display().is_empty() {
        // Keep one line of height for empty blocks.
        return (div().child(SharedString::from(" ")).into_any_element(), None);
    }
    let highlights: Vec<_> = block
        .runs()
        .iter()
        .map(|run| {
            let m = run.marks;
            let style = HighlightStyle {
                color: run.link.then_some(theme.link),
                font_weight: m.bold.then_some(FontWeight::BOLD),
                font_style: m.italic.then_some(FontStyle::Italic),
                background_color: m.code.then_some(theme.inline_code_bg),
                underline: (m.underline || run.link).then_some(UnderlineStyle {
                    thickness: px(1.),
                    color: Some(if run.link { theme.link } else { theme.text_muted }),
                    wavy: false,
                }),
                strikethrough: m.strike.then_some(StrikethroughStyle {
                    thickness: px(1.),
                    color: None,
                }),
                fade_out: None,
            };
            (run.range.clone(), style)
        })
        .collect();
    let mono: Vec<_> = block
        .runs()
        .iter()
        .filter(|r| r.marks.code)
        .map(|r| (r.range.clone(), theme.mono.clone()))
        .collect();
    let text = StyledText::new(SharedString::from(block.display().clone()))
        .with_highlights(highlights)
        .with_font_family_overrides(mono);
    let layout = text.layout().clone();
    let el = if muted_strike {
        div()
            .text_color(theme.text_faint)
            .line_through()
            .child(text)
            .into_any_element()
    } else {
        text.into_any_element()
    };
    (el, Some(layout))
}

/// Character index (in the displayed, marker-free text) under `position`.
fn hit_display_index(layout: &Option<TextLayout>, position: Point<gpui::Pixels>) -> Option<usize> {
    let layout = layout.as_ref()?;
    // `index_for_position` asserts the element was measured and painted.
    catch_unwind(AssertUnwindSafe(|| layout.index_for_position(position)))
        .ok()
        .map(|r| match r {
            Ok(i) | Err(i) => i,
        })
}

/// Everything the block renderer needs besides the block itself.
pub struct RowCtx<'a> {
    pub theme: &'a Theme,
    pub page: &'a WeakEntity<PageView>,
    pub block_ix: usize,
    pub collapsed: bool,
    /// Takes the place of the rich text when the block is being edited.
    pub editor: Option<AnyElement>,
}

pub fn render_block(block: &DocBlock, rc: RowCtx<'_>) -> AnyElement {
    let theme = rc.theme;
    let ix = rc.block_ix;
    let line_h = theme.body_line_height();
    let editable = block.kind.is_editable();

    // The text part of the block (editor or rich text), clickable to edit.
    let editor_slot = RefCell::new(rc.editor);
    let text_el = |muted_strike: bool| -> AnyElement {
        if let Some(editor) = editor_slot.borrow_mut().take() {
            return div().flex_1().min_w_0().child(editor).into_any_element();
        }
        let (el, layout) = rich_text(block, theme, muted_strike);
        if !editable {
            return div().flex_1().min_w_0().child(el).into_any_element();
        }
        let page = rc.page.clone();
        let uid = block.uid;
        div()
            .id(("text", ix))
            .flex_1()
            .min_w_0()
            .cursor_text()
            .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                cx.stop_propagation();
                let hit = hit_display_index(&layout, ev.position);
                page.update(cx, |page, cx| {
                    page.start_editing_from_click(uid, hit, window, cx)
                })
                .ok();
            })
            .child(el)
            .into_any_element()
    };

    let body: AnyElement = match &block.kind {
        Kind::Paragraph => text_el(false),
        Kind::H1 | Kind::H2 | Kind::H3 => {
            let (size, top) = heading_metrics(&block.kind, theme);
            div()
                .pt(top)
                .font_family(theme.heading.clone())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_strong)
                .text_size(size)
                .line_height(size * theme.heading_line_height)
                .flex()
                .child(text_el(false))
                .into_any_element()
        }
        Kind::Bullet => {
            let glyph = match block.depth % 3 {
                0 => "•",
                1 => "◦",
                _ => "▪",
            };
            marker_row(theme, div().child(glyph), text_el(false))
        }
        Kind::Numbered(n) => marker_row(
            theme,
            div().text_size(theme.body_size * 0.95).child(format!("{n}.")),
            text_el(false),
        ),
        Kind::Todo => {
            let page = rc.page.clone();
            let uid = block.uid;
            let checked = block.checked;
            let box_size = theme.checkbox_size;
            let checkbox = Checkbox::new(("todo", uid as usize), checked).on_change(move |_, _, cx| {
                page.update(cx, |page, cx| page.toggle_todo(uid, cx)).ok();
            });
            div()
                .flex()
                .gap(theme.todo_gap)
                .child(div().mt((line_h - box_size) / 2.).flex_shrink_0().child(checkbox))
                .child(text_el(checked))
                .into_any_element()
        }
        Kind::Quote => div()
            .flex()
            .border_l_2()
            .border_color(theme.accent)
            .pl(px(16.))
            .text_color(theme.text_muted)
            .child(text_el(false))
            .into_any_element(),
        Kind::Callout { icon } => div()
            .flex()
            .gap(px(12.))
            .px(px(16.))
            .py(px(12.))
            .my(px(4.))
            .rounded(theme.radius)
            .bg(theme.callout_bg)
            .border_1()
            .border_color(theme.callout_border)
            .child(div().flex_shrink_0().child(match icon.clone() {
                Some(emoji) => div().child(SharedString::from(emoji)).into_any_element(),
                None => div()
                    .h(line_h)
                    .flex()
                    .items_center()
                    .child(Icon::new(IconName::Info).size(theme.icon_size).color(theme.accent))
                    .into_any_element(),
            }))
            .child(text_el(false))
            .into_any_element(),
        Kind::Divider => div()
            .py(px(12.))
            .child(div().h(px(1.)).w_full().bg(theme.divider))
            .into_any_element(),
        Kind::Code { language } => div()
            .my(px(4.))
            .rounded(theme.radius)
            .bg(theme.code_bg)
            .border_1()
            .border_color(theme.border)
            .overflow_hidden()
            .child(
                div()
                    .px(px(14.))
                    .pt(px(8.))
                    .text_size(theme.small_size)
                    .line_height(theme.small_size * 1.4)
                    .text_color(theme.text_faint)
                    .child(
                        language
                            .clone()
                            .map(SharedString::from)
                            .unwrap_or_else(|| SharedString::from("code")),
                    ),
            )
            .child(
                div()
                    .px(px(14.))
                    .pt(px(4.))
                    .pb(px(12.))
                    .font_family(theme.mono.clone())
                    .text_color(theme.text)
                    .text_size(theme.code_size)
                    .line_height(theme.code_size * 1.5)
                    .child(if block.display().is_empty() {
                        SharedString::from(" ")
                    } else {
                        SharedString::from(block.display().clone())
                    }),
            )
            .into_any_element(),
        Kind::Toggle => {
            let page = rc.page.clone();
            let caret = div()
                .id(("toggle", ix))
                .w(px(16.))
                .h(line_h)
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme.radius_small)
                .cursor_pointer()
                .hover(|s| s.bg(theme.divider))
                .child(Icon::new(if rc.collapsed { IconName::ChevronRight } else { IconName::ChevronDown }).size(theme.icon_size * 0.75).color(theme.text_muted))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, cx| {
                    page.update(cx, |page, cx| page.toggle_collapsed(ix, cx)).ok();
                });
            div()
                .flex()
                .gap(px(8.))
                .child(caret)
                .child(text_el(false))
                .into_any_element()
        }
        Kind::Other(name) => div()
            .flex()
            .items_center()
            .gap(px(8.))
            .my(px(4.))
            .px(px(12.))
            .py(px(8.))
            .rounded(theme.radius)
            .bg(theme.surface)
            .border_1()
            .border_dashed()
            .border_color(theme.border)
            .text_size(theme.small_size)
            .line_height(theme.small_size * 1.5)
            .text_color(theme.text_muted)
            .child(Icon::new(IconName::Puzzle).size(theme.icon_size).color(theme.text_faint))
            .child(SharedString::from(name.clone()))
            .child(div().text_color(theme.text_faint).child("· aún no se muestra en esta versión"))
            .into_any_element(),
    };

    div()
        .w_full()
        .py(theme.block_gap)
        .pl(theme.indent_per_depth * block.depth as f32)
        .child(body)
        .into_any_element()
}

/// Font size and space above for h1/h2/h3.
fn heading_metrics(kind: &Kind, theme: &Theme) -> (gpui::Pixels, gpui::Pixels) {
    match kind {
        Kind::H1 => (theme.h1_size, theme.heading_top[0]),
        Kind::H2 => (theme.h2_size, theme.heading_top[1]),
        _ => (theme.h3_size, theme.heading_top[2]),
    }
}

fn marker_row(theme: &Theme, marker: gpui::Div, text: AnyElement) -> AnyElement {
    div()
        .flex()
        .gap(px(6.))
        .child(
            marker
                .w(px(22.))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .pr(px(4.))
                .text_color(theme.text_muted),
        )
        .child(text)
        .into_any_element()
}
