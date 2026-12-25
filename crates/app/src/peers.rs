//! Other people's cursors in the text of a page (C7): a bar of their colour, with their name for a moment after it moves.

use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{AnyElement, App, Bounds, Font, Hsla, Pixels, Point, SharedString, TextLayout, TextRun, Window, canvas, div, fill, point, px, size};

use crate::markup::Parsed;
use crate::mention::MentionSpan;

/// The open notebook is somebody else's, only to read: what makes new things is not offered.
struct Reader;

impl gpui::Global for Reader {}

pub fn reader(cx: &App) -> bool {
    cx.has_global::<Reader>()
}

pub fn set_reader(on: bool, cx: &mut App) {
    if on == reader(cx) {
        return;
    }
    if on {
        cx.set_global(Reader);
    } else {
        cx.remove_global::<Reader>();
    }
    cx.refresh_windows();
}

#[derive(Clone, Debug, PartialEq)]
pub struct Peer {
    pub name: SharedString,
    pub color: Hsla,
    /// Bytes of the block's text.
    pub head: usize,
    /// It moved just now: its name shows.
    pub named: bool,
}

/// `el` with `peers` over it; `at` says where a place of the block's text was drawn, and the height of its line.
pub fn over(el: AnyElement, peers: Vec<Peer>, at: impl Fn(usize, &App) -> Option<(Point<Pixels>, Pixels)> + 'static) -> AnyElement {
    if peers.is_empty() {
        return el;
    }
    div()
        .relative()
        .w_full()
        .child(el)
        .child(
            canvas(
                |_, _, _| {},
                move |_, _, window, cx| {
                    for p in &peers {
                        if let Some((o, h)) = at(p.head, cx) {
                            paint(p, o, h, window, cx);
                        }
                    }
                },
            )
            .absolute()
            .size_full(),
        )
        .into_any_element()
}

/// Where a place of the text is in text drawn without its marks.
pub fn in_layout(layout: Option<TextLayout>, source: &str, parsed: &Parsed, spans: &[MentionSpan], head: usize) -> Option<(Point<Pixels>, Pixels)> {
    let l = layout?;
    let mut d = shown_at(parsed, source, head);
    // The titles of the pages mentioned before it take another room than what is written.
    if let Some(s) = spans.iter().rev().find(|s| s.orig.start < d) {
        d = if d >= s.orig.end { s.new.end + (d - s.orig.end) } else { s.new.start };
    }
    // As `blocks::hit_display_index`: the layout panics if it was not painted.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Some((l.position_for_index(d.min(l.len()))?, l.line_height())))).ok()?
}

/// The other way of `markup::display_to_source`.
fn shown_at(parsed: &Parsed, source: &str, at: usize) -> usize {
    let at = crate::text::clamp_char(source, at.min(source.len()));
    parsed.segs.iter().filter(|s| !s.marker && s.range.start < at).map(|s| s.range.end.min(at) - s.range.start).sum()
}

fn paint(p: &Peer, o: Point<Pixels>, h: Pixels, window: &mut Window, cx: &mut App) {
    window.paint_quad(fill(Bounds::new(o - point(px(1.), px(0.)), size(px(2.), h)), p.color));
    if !p.named {
        return;
    }
    let t = tokens(cx).clone();
    let run = TextRun { len: p.name.len(), font: Font { weight: gpui::FontWeight::MEDIUM, ..gpui::font(t.sans.clone()) }, color: t.on_accent, background_color: None, underline: None, strikethrough: None };
    let line = window.text_system().shape_line(p.name.clone(), t.text_xs, &[run], None);
    let lh = t.text_xs * 1.35;
    let b = Bounds::new(point(o.x - px(1.), o.y - lh), size(line.width + px(8.), lh));
    window.paint_quad(fill(b, p.color).corner_radii(px(3.)));
    line.paint(b.origin + point(px(4.), px(0.)), lh, gpui::TextAlign::Left, None, window, cx).ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_found_in_text_without_its_marks() {
        let s = "a **bc** é";
        let p = crate::markup::parse(s);
        for (at, shown) in [(0, 0), (2, 2), (4, 2), (5, 3), (6, 4), (8, 4), (9, 5), (11, 7), (99, 7), (10, 5)] {
            assert_eq!(shown_at(&p, s, at), shown, "{at}");
        }
    }
}
