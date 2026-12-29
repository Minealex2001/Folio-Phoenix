//! Rendering of a single block (one row of the page list).

use folio_i18n::tr;
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use gpui::{
    AnyElement, FontStyle, FontWeight, HighlightStyle, IntoElement, MouseButton, ParentElement,
    Point, SharedString, StrikethroughStyle, Styled, StyledText, TextLayout, UnderlineStyle,
    WeakEntity, div, prelude::*, px,
};

use folio_ui::primitives::Checkbox;
use folio_ui::{Icon, IconName};

use crate::mention::{self, Directory, MentionSpan};
use crate::model::{DocBlock, Kind};
use crate::page::PageView;
use crate::page_ext::{ImgState, MenuKind};
use crate::table::{Align, CellMetrics};
use gpui::{ObjectFit, ScrollHandle, relative};
use crate::theme::Theme;

/// Inline-formatted text of a block as a wrapping `StyledText`, plus its text
/// layout (for turning a click into a character index once it was painted).
pub fn rich_text(
    block: &DocBlock,
    theme: &Theme,
    muted_strike: bool,
) -> (AnyElement, Option<TextLayout>) {
    rich_text_of(block.display(), block.runs(), theme, muted_strike, &[])
}

/// Like [`rich_text`], with the mentions of pages drawn as chips that carry the pages' live
/// titles. Also returns where the chips are (empty for the usual block without mentions).
pub fn rich_text_dir(
    block: &DocBlock,
    theme: &Theme,
    muted_strike: bool,
    dir: Option<&Directory>,
) -> (AnyElement, Option<TextLayout>, Vec<MentionSpan>) {
    if !block.runs().iter().any(|r| r.mention.is_some()) {
        let (el, layout) = rich_text_of(block.display(), block.runs(), theme, muted_strike, &[]);
        return (el, layout, Vec::new());
    }
    let (display, runs, spans) = mention::substitute(block.display(), block.runs(), dir);
    let (el, layout) = rich_text_of(&display, &runs, theme, muted_strike, &spans);
    (el, layout, spans)
}

/// Inline Markdown `source` (a table cell) as wrapping text.
pub fn inline_text(source: &str, theme: &Theme) -> (AnyElement, Option<TextLayout>) {
    let (display, runs) = crate::model::inline_runs(source);
    rich_text_of(&display, &runs, theme, false, &[])
}

fn rich_text_of(
    display: &std::sync::Arc<str>,
    runs: &[crate::model::InlineRun],
    theme: &Theme,
    muted_strike: bool,
    mentions: &[MentionSpan],
) -> (AnyElement, Option<TextLayout>) {
    if display.is_empty() {
        // Keep one line of height for empty blocks.
        return (div().child(SharedString::from(" ")).into_any_element(), None);
    }
    // Inline formulas: drawn over placeholders of the same length (offsets stay; see `inline_math`).
    let (shown, maths) = if runs.iter().any(|r| r.marks.math) {
        let (t, items) = crate::inline_math::read_only(display, runs.iter().filter(|r| r.marks.math).map(|r| r.range.clone()));
        (SharedString::from(t), items)
    } else {
        (SharedString::from(display.clone()), Vec::new())
    };
    let math_style = |range: &std::ops::Range<usize>| {
        use crate::inline_math::ItemLook;
        let it = maths.iter().find(|i| i.range == *range)?;
        Some(match &it.look {
            // Invisible (a highlight colour blends over the text colour: fade it out instead).
            ItemLook::Drawn => HighlightStyle { fade_out: Some(1.), ..Default::default() },
            ItemLook::Pending => HighlightStyle { color: Some(theme.text_faint), ..Default::default() },
            ItemLook::Failed(_) => HighlightStyle {
                underline: Some(UnderlineStyle { thickness: px(1.), color: Some(theme.error), wavy: true }),
                ..Default::default()
            },
            ItemLook::Source => HighlightStyle::default(),
        })
    };
    let highlights: Vec<_> = runs
        .iter()
        .map(|run| {
            let m = run.marks;
            if m.math
                && let Some(style) = math_style(&run.range)
            {
                return (run.range.clone(), style);
            }
            if run.mention.is_some() {
                // A chip: tinted, no underline; muted when the page is gone.
                let missing = mentions.iter().any(|s| s.orig.start <= run.range.start && s.new == run.range && s.missing);
                let style = HighlightStyle {
                    color: Some(if missing { theme.text_faint } else { theme.link }),
                    font_weight: m.bold.then_some(FontWeight::BOLD),
                    font_style: m.italic.then_some(FontStyle::Italic),
                    background_color: Some(theme.inline_code_bg),
                    strikethrough: missing.then_some(StrikethroughStyle { thickness: px(1.), color: None }),
                    ..Default::default()
                };
                return (run.range.clone(), style);
            }
            let style = HighlightStyle {
                color: m.ink.map(|i| crate::theme::ink(&theme.inks, i)).or(run.link.then_some(theme.link)),
                font_weight: m.bold.then_some(FontWeight::BOLD),
                font_style: m.italic.then_some(FontStyle::Italic),
                background_color: if m.code { Some(theme.inline_code_bg) } else { m.highlight.map(|h| crate::theme::mark(&theme.marks, h)) },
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
    let mono: Vec<_> = runs
        .iter()
        .filter(|r| r.marks.code)
        .map(|r| (r.range.clone(), theme.mono.clone()))
        .collect();
    let text = StyledText::new(shown).with_highlights(highlights).with_font_family_overrides(mono);
    let layout = text.layout().clone();
    let text = if maths.is_empty() {
        text.into_any_element()
    } else {
        let id = std::sync::Arc::as_ptr(display) as *const u8 as usize as u64;
        let color = muted_strike.then_some(theme.text_faint);
        crate::inline_math::MathText::new(text.into_any_element(), layout.clone(), maths, id, color).into_any_element()
    };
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
pub(crate) fn hit_display_index(layout: &Option<TextLayout>, position: Point<gpui::Pixels>) -> Option<usize> {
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
    /// Table blocks: the cell the editor sits in, and the block's horizontal scroll state.
    pub cell: Option<(usize, usize)>,
    pub scroll: Option<ScrollHandle>,
    /// Image blocks: what to show.
    pub image: Option<ImageUi>,
    /// Code blocks: the copy button shows its "copied" tick.
    pub copied: bool,
    /// The notebook's pages, for the mention chips.
    pub dir: Option<std::sync::Arc<Directory>>,
    /// Data for the bookmark, file, media, breadcrumb and contents cards (see `kinds::row_ui`).
    pub kinds: Option<crate::kinds::KindUi>,
    /// "Reducir movimiento" (the cards' fades and the skeleton pulse stand still).
    pub still: bool,
    /// Other people's cursors in its text.
    pub peers: Vec<crate::peers::Peer>,
    /// The words of it with a comment.
    pub remarks: Vec<crate::remarks::Remark>,
    /// Share of the content width of a picture, a video, a PDF or an embed (live while its handle is dragged).
    pub factor: f32,
    /// It has a width of its own: chosen, or being dragged.
    pub sized: bool,
    /// The depth of the blocks around it that are not under any other (inside a column).
    pub base: u32,
    /// The callouts whose box goes behind it, the outer first, with their ground and their line.
    pub shells: Vec<(crate::callout::Shell, (gpui::Hsla, gpui::Hsla))>,
}

/// What an image block needs to draw itself.
pub struct ImageUi {
    pub source: crate::image::Source,
    pub state: ImgState,
    /// Share of the content width (live while the handle is dragged).
    pub factor: f32,
    pub caption: SharedString,
}

pub fn render_block(block: &DocBlock, mut rc: RowCtx<'_>) -> AnyElement {
    let theme = rc.theme;
    let ix = rc.block_ix;
    // Block appearance (colour role, background role, font scale): see `appearance.rs`.
    let ap = crate::appearance::of(block);
    let scale = ap.scale;
    let text_col = ap.text.as_deref().and_then(|r| crate::appearance::text_color(theme, r));
    let bg = ap.bg.as_deref().and_then(|r| crate::appearance::bg_colors(theme, r));
    let line_h = theme.body_line_height() * scale;
    let editable = block.kind.is_editable();

    // The text part of the block (editor or rich text), clickable to edit.
    let editor_slot = RefCell::new(rc.editor.take());
    let text_el = |muted_strike: bool| -> AnyElement {
        if let Some(editor) = editor_slot.borrow_mut().take() {
            return div().flex_1().min_w_0().child(editor).into_any_element();
        }
        let (el, layout, spans) = rich_text_dir(block, theme, muted_strike, rc.dir.as_deref());
        let el = if rc.remarks.is_empty() {
            el
        } else {
            let (l, s, src, parsed) = (layout.clone(), spans.clone(), block.source.clone(), crate::markup::parse(&block.source));
            crate::remarks::over(el, &block.source, &rc.remarks, move |head, _| crate::peers::in_layout(l.clone(), &src, &parsed, &s, head))
        };
        let el = if rc.peers.is_empty() {
            el
        } else {
            let (l, s, src, parsed) = (layout.clone(), spans.clone(), block.source.clone(), crate::markup::parse(&block.source));
            crate::peers::over(el, rc.peers.clone(), move |head, _| crate::peers::in_layout(l.clone(), &src, &parsed, &s, head))
        };
        if !editable {
            return div().flex_1().min_w_0().child(el).into_any_element();
        }
        let page = rc.page.clone();
        let uid = block.uid;
        let spans = std::rc::Rc::new(spans);
        let (page2, layout2, spans2) = (rc.page.clone(), layout.clone(), spans.clone());
        let (src, src2) = (block.source.clone(), block.source.clone());
        div()
            .id(("text", ix))
            .flex_1()
            .min_w_0()
            .cursor_text()
            .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                cx.stop_propagation();
                if let Some(url) = crate::follow::under(&layout, &spans, &src, ev.position)
                    && page.update(cx, |page, cx| page.press_link(&url, &ev.modifiers, cx)).unwrap_or(false)
                {
                    return;
                }
                let hit = hit_display_index(&layout, ev.position).map(|h| mention::map_back(&spans, h));
                page.update(cx, |page, cx| {
                    page.start_editing_from_click(uid, hit, window, cx)
                })
                .ok();
            })
            .on_mouse_down(MouseButton::Middle, move |ev, _, cx| {
                if let Some(url) = crate::follow::under(&layout2, &spans2, &src2, ev.position) {
                    cx.stop_propagation();
                    page2.update(cx, |page, cx| page.open_edited_link(&url, cx)).ok();
                }
            })
            .child(el)
            .into_any_element()
    };

    let body: AnyElement = match &block.kind {
        Kind::Paragraph => text_el(false),
        Kind::H1 | Kind::H2 | Kind::H3 => {
            let (size, top) = heading_metrics(&block.kind, theme);
            let size = size * scale;
            div()
                .pt(top)
                .font_family(theme.heading.clone())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(text_col.unwrap_or(theme.text_strong))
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
            .text_color(text_col.unwrap_or(theme.text_muted))
            .child(text_el(false))
            .into_any_element(),
        Kind::Callout { icon } => div()
            .flex()
            .gap(px(12.))
            .px(px(crate::callout::PAD_X))
            .py(px(crate::callout::PAD_Y))
            .my(px(crate::callout::MARGIN))
            .border_1()
            .map(|d| {
                // (with blocks inside, its box goes behind them all)
                if rc.shells.iter().any(|(s, _)| s.first) {
                    return d.pb_0().mb_0().border_color(gpui::transparent_black());
                }
                d.rounded(theme.radius).bg(bg.map_or(theme.callout_bg, |c| c.0)).border_color(bg.map_or(theme.callout_border, |c| c.1))
            })
            .child({
                let (page, uid) = (rc.page.clone(), block.uid);
                let hover = theme.divider;
                div()
                    .id(("callout-icon", ix))
                    .flex_shrink_0()
                    .min_w(theme.icon_size + px(8.))
                    .h(line_h)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme.radius_small)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(match icon.clone() {
                        Some(emoji) => folio_ui::Glyph::new(emoji).size(theme.icon_size * 1.2).into_any_element(),
                        None => Icon::new(IconName::Info).size(theme.icon_size).color(theme.accent).into_any_element(),
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |ev, window, cx| {
                        let at = ev.position();
                        page.update(cx, |p, cx| p.open_header_pop(crate::page_header::HeaderPop::Callout(uid), at, window, cx)).ok();
                    })
            })
            .child(text_el(false))
            .into_any_element(),
        Kind::Divider => div()
            .py(px(12.))
            .child(div().h(px(1.)).w_full().bg(theme.divider))
            .into_any_element(),
        Kind::Code { .. } => code_body(block, &rc, theme, editor_slot.borrow_mut().take()),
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
            // The old app's toggle keeps `{v, title, body}` as JSON in its text: show it read-only.
            let legacy = (rc.editor.is_none()).then(|| crate::block_cards::legacy_toggle(&block.source)).flatten();
            let content = match legacy {
                Some((title, body)) => div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.text_strong).child(SharedString::from(title)))
                    .when(!rc.collapsed && !body.trim().is_empty(), |d| d.child(div().text_color(theme.text_muted).child(SharedString::from(body))))
                    .into_any_element(),
                None => text_el(false),
            };
            div().flex().gap(px(8.)).child(caret).child(content).into_any_element()
        }
        Kind::Table => table_body(block, &rc, theme, editor_slot.borrow_mut().take()),
        Kind::Image => image_body(block, &rc, theme),
        Kind::Other(name) => crate::block_cards::render(name, block, &rc, theme, editor_slot.borrow_mut().take()),
    };

    // The text of a block with an appearance: colour, size and background around the body.
    // (a callout has a ground of its own, and it is that one)
    let bg = bg.filter(|_| !matches!(block.kind, Kind::Callout { .. }));
    let body = if text_col.is_some() || bg.is_some() || scale != 1.0 {
        div()
            .when_some(text_col, |d, c| d.text_color(c))
            .when(scale != 1.0, |d| d.text_size(theme.body_size * scale).line_height(theme.body_line_height() * scale))
            .when_some(bg, |d, (fill, border)| {
                d.bg(fill)
                    .border_1()
                    .border_color(border)
                    .rounded(theme.radius)
                    .px(px(crate::appearance::BG_PAD_X))
                    .py(px(crate::appearance::BG_PAD_Y))
            })
            .child(body)
            .into_any_element()
    } else {
        body
    };
    let step = f32::from(theme.indent_per_depth);
    let lead = crate::callout::lead(f32::from(theme.icon_size), step);
    let inside = rc.shells.iter().filter(|(s, _)| !s.first).count() as f32;
    let ends = rc.shells.iter().filter(|(s, _)| s.last).count() as f32;
    let foot = f32::from(theme.block_gap) + crate::callout::MARGIN;
    div()
        .relative()
        .w_full()
        .py(theme.block_gap)
        .when(ends > 0., |d| d.pb(px(ends * (crate::callout::PAD_Y + foot + 1.))))
        .pl(px(step * block.depth.saturating_sub(rc.base) as f32 + lead * inside))
        .pr(px((crate::callout::PAD_X + 1.) * inside))
        .children(rc.shells.iter().enumerate().map(|(n, (s, colors))| {
            // Those that end here, one under another: the inner first.
            let under = rc.shells[..n].iter().filter(|(s, _)| s.last).count() as f32;
            let bottom = if s.last { foot + under * (crate::callout::PAD_Y + foot + 1.) } else { 0. };
            crate::callout::ground(s, px(step * s.depth.saturating_sub(rc.base) as f32 + lead * n as f32), px((crate::callout::PAD_X + 1.) * n as f32), px(bottom), *colors, theme)
        }))
        .child(body)
        .into_any_element()
}

/// A small flat button of the code block header.
fn code_button(id: &'static str, uid: u64, theme: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id((id, uid as usize))
        .h(px(22.))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(5.))
        .rounded(theme.radius_small)
        .cursor_pointer()
        .text_size(theme.small_size)
        .text_color(theme.text_muted)
        .hover(|s| s.bg(theme.divider).text_color(theme.text))
        // Presses on the header must not reach the page (it would end the editing).
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// A code block: header (language picker, wrap toggle, copy) and the code, which
/// scrolls sideways unless the block wraps. While it is edited the editor sits where
/// the read-only text is, so nothing moves.
fn code_body(block: &DocBlock, rc: &RowCtx<'_>, theme: &Theme, editor: Option<AnyElement>) -> AnyElement {
    let uid = block.uid;
    let wrap = block.code_wrap();
    let label = crate::code::language_label(block.code_language());
    let (page_lang, page_wrap, page_copy) = (rc.page.clone(), rc.page.clone(), rc.page.clone());
    let lang_chip = code_button("code-lang", uid, theme)
        .child(Icon::new(IconName::Code).size(theme.icon_size * 0.8).color(theme.accent))
        .child(SharedString::from(label.to_string()))
        .child(Icon::new(IconName::ChevronDown).size(theme.icon_size * 0.7).color(theme.text_faint))
        .on_click(move |ev, _, cx| {
            let at = ev.position();
            page_lang.update(cx, |p, cx| p.open_block_menu(uid, MenuKind::CodeLanguage, at, cx)).ok();
        });
    let wrap_chip = code_button("code-wrap", uid, theme)
        .when(wrap, |d| d.text_color(theme.text))
        .child(SharedString::from(tr!("editor-blocks-wrap-lines")))
        .when(wrap, |d| d.child(Icon::new(IconName::Check).size(theme.icon_size * 0.7).color(theme.accent)))
        .on_click(move |_, window, cx| {
            page_wrap.update(cx, |p, cx| p.toggle_code_wrap(uid, window, cx)).ok();
        });
    let copy_chip = code_button("code-copy", uid, theme)
        .child(
            Icon::new(if rc.copied { IconName::Check } else { IconName::Copy })
                .size(theme.icon_size * 0.8)
                .color(if rc.copied { theme.accent } else { theme.text_faint }),
        )
        .child(SharedString::from(if rc.copied { tr!("editor-blocks-copied") } else { tr!("editor-blocks-copy") }))
        .on_click(move |_, _, cx| {
            page_copy.update(cx, |p, cx| p.copy_code(uid, cx)).ok();
        });
    let header = div()
        .h(px(crate::code::HEADER_H))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(4.))
        .child(lang_chip)
        .child(wrap_chip)
        .child(div().flex_1())
        .child(copy_chip);

    let text_style = |d: gpui::Div| {
        d.font_family(theme.mono.clone())
            .text_color(theme.text)
            .text_size(theme.code_size)
            .line_height(theme.code_size * 1.5)
    };
    let inner: AnyElement = match editor {
        Some(editor) => editor,
        None => {
            let source = &block.source;
            // A trailing newline would not make a line of its own when painted: pad it.
            let shown: SharedString = if source.is_empty() || source.ends_with('\n') {
                SharedString::from(format!("{source} "))
            } else {
                SharedString::from(source.clone())
            };
            let highlights: Vec<_> = block
                .code_tokens()
                .iter()
                .map(|t| (t.range.clone(), HighlightStyle { color: Some(theme.syntax_color(t.tok)), ..Default::default() }))
                .collect();
            let text = StyledText::new(shown).with_highlights(highlights);
            let layout = text.layout().clone();
            let page = rc.page.clone();
            text_style(div())
                .id(("code-text", rc.block_ix))
                .cursor_text()
                .when(!wrap, |d| d.whitespace_nowrap().flex_none().min_w_full())
                .when(wrap, |d| d.w_full())
                .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                    cx.stop_propagation();
                    let hit = hit_display_index(&Some(layout.clone()), ev.position);
                    page.update(cx, |p, cx| p.start_editing_from_click(uid, hit, window, cx)).ok();
                })
                .child(text)
                .into_any_element()
        }
    };
    let mut scroller = div().id(("code-scroll", uid as usize)).w_full().flex();
    if !wrap {
        scroller = scroller.map(folio_ui::touch::sideways);
        if let Some(h) = &rc.scroll {
            scroller = scroller.track_scroll(h);
        }
    }
    div()
        .my(px(4.))
        .rounded(theme.radius)
        .bg(theme.code_bg)
        .border_1()
        .border_color(theme.border)
        .overflow_hidden()
        .child(header)
        .child(div().px(px(14.)).pt(px(4.)).pb(px(12.)).child(scroller.child(
            div().flex().when(!wrap, |d| d.flex_none().min_w_full()).when(wrap, |d| d.w_full()).child(inner),
        )))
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

/// The strip under a table with its add buttons (shown while the table is hovered).
fn table_strip(uid: u64, group: SharedString, theme: &Theme, page: &WeakEntity<PageView>, cols: usize, rows: usize) -> AnyElement {
    type Action = Box<dyn Fn(&mut PageView, &mut gpui::Window, &mut gpui::Context<PageView>)>;
    let button = |id: &'static str, label: &'static str, on: Action| {
        let page = page.clone();
        div()
            .id((id, uid as usize))
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(6.))
            .h(px(18.))
            .rounded(theme.radius_small)
            .cursor_pointer()
            .text_size(theme.small_size)
            .text_color(theme.text_faint)
            .hover(|s| s.bg(theme.divider).text_color(theme.text))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, cx| {
                page.update(cx, |p, cx| on(p, window, cx)).ok();
            })
            .child(Icon::new(IconName::Plus).size(theme.icon_size * 0.7).color(theme.text_faint))
            .child(label)
    };
    div()
        .h(px(crate::page::TABLE_STRIP))
        .flex()
        .items_center()
        .gap(px(4.))
        .map(folio_ui::touch::hidden)
        .group_hover(group, |s| s.visible())
        .child(button("tbl-add-row", folio_i18n::tr_static!("editor-blocks-row"), Box::new(move |p, w, cx| p.table_op(uid, crate::page_ext::TableOp::InsertRow(rows), w, cx))))
        .child(button("tbl-add-col", folio_i18n::tr_static!("editor-blocks-column"), Box::new(move |p, w, cx| p.table_op(uid, crate::page_ext::TableOp::InsertCol(cols), w, cx))))
        .into_any_element()
}

fn table_body(block: &DocBlock, rc: &RowCtx<'_>, theme: &Theme, mut editor: Option<AnyElement>) -> AnyElement {
    let t = block.table().clone();
    let uid = block.uid;
    let m = CellMetrics::for_body(f32::from(theme.body_size), f32::from(theme.body_line_height()));
    let widths = crate::table::column_widths(&t, &m);
    let total: f32 = widths.iter().sum::<f32>() + 1.;
    let group = SharedString::from(format!("tbl{uid}"));
    let mut grid = div().flex().flex_col().flex_none().w(px(total)).border_t_1().border_l_1().border_color(theme.border);
    for r in 0..t.row_count() {
        let header = t.header && r == 0;
        let mut row = div().flex().flex_none();
        for c in 0..t.cols {
            let editing = rc.cell == Some((r, c)) && editor.is_some();
            let mut cell = div()
                .id(("cell", r * 4096 + c))
                .flex_none()
                .w(px(widths[c]))
                .min_w_0()
                .px(px(m.pad_x))
                .py(px(m.pad_y))
                .border_r_1()
                .border_b_1()
                .border_color(theme.border)
                .when(header, |d| d.bg(theme.surface).font_weight(FontWeight::SEMIBOLD).text_color(theme.text_strong))
                .map(|d| match t.align(c) {
                    Align::Center => d.text_center(),
                    Align::Right => d.text_right(),
                    _ => d,
                });
            if editing {
                cell = cell.child(div().w_full().min_w_0().child(editor.take().unwrap()));
            } else {
                let (el, layout) = inline_text(t.cell(r, c), theme);
                let (page, page2) = (rc.page.clone(), rc.page.clone());
                let src = t.cell(r, c).to_string();
                cell = cell
                    .cursor_text()
                    .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                        cx.stop_propagation();
                        if let Some(url) = crate::follow::under(&layout, &[], &src, ev.position)
                            && page.update(cx, |p, cx| p.press_link(&url, &ev.modifiers, cx)).unwrap_or(false)
                        {
                            return;
                        }
                        let hit = hit_display_index(&layout, ev.position);
                        page.update(cx, |p, cx| p.start_cell_editing(uid, r, c, hit, true, window, cx)).ok();
                    })
                    .on_mouse_down(MouseButton::Right, move |ev, _, cx| {
                        cx.stop_propagation();
                        let pos = ev.position;
                        page2.update(cx, |p, cx| p.open_block_menu(uid, MenuKind::Table { row: r, col: c }, pos, cx)).ok();
                    })
                    .child(el);
            }
            row = row.child(cell);
        }
        grid = grid.child(row);
    }
    let mut scroller = div().id(("tbls", uid as usize)).w_full().map(folio_ui::touch::sideways);
    if let Some(h) = &rc.scroll {
        scroller = scroller.track_scroll(h);
    }
    div()
        .id(("tbl", uid as usize))
        .group(group.clone())
        .w_full()
        .mt(px(4.))
        .child(scroller.child(grid))
        .child(table_strip(uid, group, theme, rc.page, t.cols, t.row_count()))
        .into_any_element()
}

fn image_card(theme: &Theme, icon: IconName, title: &'static str, detail: Option<SharedString>, h: f32) -> AnyElement {
    div()
        .w_full()
        .h(px(h))
        .my(px(4.))
        .px(px(14.))
        .flex()
        .items_center()
        .gap(px(10.))
        .rounded(theme.radius)
        .bg(theme.surface)
        .border_1()
        .border_dashed()
        .border_color(theme.border)
        .text_size(theme.small_size)
        .text_color(theme.text_muted)
        .child(Icon::new(icon).size(theme.icon_size).color(theme.text_faint))
        .child(title)
        .when_some(detail, |d, t| d.child(div().min_w_0().truncate().text_color(theme.text_faint).child(t)))
        .into_any_element()
}

/// A remote picture that is not downloaded: where it lives and a button that loads just this one.
fn remote_card(url: &str, uid: u64, rc: &RowCtx<'_>, theme: &Theme) -> AnyElement {
    let host = crate::paste::host_of(url).unwrap_or(url).to_string();
    let (page, u) = (rc.page.clone(), url.to_string());
    div()
        .w_full()
        .h(px(56.))
        .my(px(4.))
        .px(px(14.))
        .flex()
        .items_center()
        .gap(px(10.))
        .rounded(theme.radius)
        .bg(theme.surface)
        .border_1()
        .border_dashed()
        .border_color(theme.border)
        .text_size(theme.small_size)
        .text_color(theme.text_muted)
        .child(Icon::new(IconName::ExternalLink).size(theme.icon_size).color(theme.text_faint))
        .child(div().flex_1().min_w_0().truncate().child(SharedString::from(tr!("editor-blocks-remote-image", host = host.as_str()))))
        .child(
            code_button("remote-load", uid, theme)
                .h(px(28.))
                .px(px(12.))
                .bg(theme.divider)
                .text_color(theme.text)
                .child(tr!("editor-blocks-load-image"))
                .on_click(move |_, _, cx| {
                    let u = u.clone();
                    page.update(cx, |p, cx| p.allow_remote(u, cx)).ok();
                }),
        )
        .into_any_element()
}

/// A block that can be made narrower from its right edge. `cap`: the widest it is until somebody says.
pub fn sized(body: AnyElement, uid: u64, rc: &RowCtx<'_>, theme: &Theme, cap: Option<f32>) -> AnyElement {
    let page = rc.page.clone();
    let group = SharedString::from(format!("sized{uid}"));
    let handle = div()
        .id(("block-resize", uid as usize))
        .absolute()
        .right_0()
        .top_0()
        .bottom_0()
        .w(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .cursor(gpui::CursorStyle::ResizeLeftRight)
        .map(folio_ui::touch::hidden)
        .group_hover(group.clone(), |s| s.visible())
        .on_mouse_down(MouseButton::Left, move |ev, _, cx| {
            cx.stop_propagation();
            let x = ev.position.x;
            page.update(cx, |p, cx| p.begin_image_resize(uid, x, cx)).ok();
        })
        .child(div().w(px(5.)).h(px(44.)).max_h(relative(0.6)).rounded_full().bg(theme.text_muted).border_1().border_color(theme.bg))
        .child(folio_ui::touch::direct());
    div()
        .group(group)
        .relative()
        .w(relative(rc.factor))
        .when_some(cap.filter(|_| !rc.sized), |d, w| d.max_w(px(w)))
        .child(body)
        .child(handle)
        .into_any_element()
}

fn image_body(block: &DocBlock, rc: &RowCtx<'_>, theme: &Theme) -> AnyElement {
    use crate::image::Source;
    let Some(ui) = &rc.image else { return div().into_any_element() };
    let uid = block.uid;
    match (&ui.source, &ui.state) {
        (Source::Empty, _) => image_card(theme, IconName::Image, folio_i18n::tr_static!("editor-blocks-image-drop"), None, 56.),
        (Source::Remote(url), ImgState::RemoteOff) => remote_card(url, uid, rc, theme),
        (_, ImgState::Loading | ImgState::RemoteOff) => div()
            .w(relative(ui.factor))
            .aspect_ratio(16. / 9.)
            .my(px(4.))
            .rounded(theme.radius)
            .bg(theme.surface)
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(IconName::LoaderCircle).size(theme.icon_size * 1.4).color(theme.text_faint).spin(true))
            .into_any_element(),
        (_, ImgState::Awaited) => image_card(theme, IconName::RefreshCw, folio_i18n::tr_static!("editor-blocks-awaited"), Some(folio_i18n::tr_static!("editor-blocks-awaited-hint").into()), 56.),
        (_, ImgState::Broken(_)) => image_card(theme, IconName::TriangleAlert, folio_i18n::tr_static!("editor-blocks-image-failed"), None, 56.),
        (_, ImgState::Ready { image, size }) => {
            let (nw, nh) = size.map(|(w, h)| (w as f32, h as f32)).unwrap_or((16., 9.));
            let (page, page2) = (rc.page.clone(), rc.page.clone());
            let group = SharedString::from(format!("img{uid}"));
            let handle = div()
                .id(("img-resize", uid as usize))
                .absolute()
                .right(px(4.))
                .bottom(px(4.))
                .size(px(18.))
                .rounded(theme.radius_small)
                .bg(theme.bg)
                .border_1()
                .border_color(theme.border)
                .cursor(gpui::CursorStyle::ResizeLeftRight)
                .flex()
                .items_center()
                .justify_center()
                .map(folio_ui::touch::hidden)
                .group_hover(group.clone(), |s| s.visible())
                .on_mouse_down(MouseButton::Left, move |ev, _, cx| {
                    cx.stop_propagation();
                    let x = ev.position.x;
                    page.update(cx, |p, cx| p.begin_image_resize(uid, x, cx)).ok();
                })
                .child(Icon::new(IconName::Maximize2).size(theme.icon_size * 0.6).color(theme.text_muted))
                .child(folio_ui::touch::direct());
            let picture = div()
                .id(("img", uid as usize))
                .group(group)
                .relative()
                .w(relative(ui.factor))
                .aspect_ratio(nw / nh)
                .max_h(px(crate::image::MAX_HEIGHT))
                .rounded(theme.radius)
                .overflow_hidden()
                .on_mouse_down(MouseButton::Right, move |ev, _, cx| {
                    cx.stop_propagation();
                    let pos = ev.position;
                    page2.update(cx, |p, cx| p.open_block_menu(uid, MenuKind::Image, pos, cx)).ok();
                })
                .child(gpui::img(image.clone()).size_full().object_fit(ObjectFit::Contain))
                .child(handle);
            div()
                .w_full()
                .my(px(4.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(picture)
                .when(!ui.caption.is_empty(), |d| {
                    d.child(div().text_size(theme.small_size).text_color(theme.text_muted).child(ui.caption.clone()))
                })
                .into_any_element()
        }
    }
}
