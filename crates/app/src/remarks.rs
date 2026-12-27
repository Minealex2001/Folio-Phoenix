//! The text of a page that somebody commented on: a yellow wash over it, stronger on the comment being read
//! (`cloud/talk.rs`). A comment says which block and which words; words that are not there any more show nothing.

use std::ops::Range;

use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{AnyElement, App, Bounds, Hsla, Pixels, Point, canvas, div, fill, point, px, size};

use crate::markup::{Parsed, display_to_source, parse};

#[derive(Clone, Debug, PartialEq)]
pub struct Remark {
    pub thread: String,
    /// As it was read when commented on, without marks.
    pub quote: String,
    pub on: bool,
}

/// What is read of `sel` in a text with marks.
pub fn shown(source: &str, sel: Range<usize>) -> String {
    let mut out = String::new();
    for s in parse(source).segs.iter().filter(|s| !s.marker) {
        let (a, b) = (s.range.start.max(sel.start), s.range.end.min(sel.end));
        if let Some(t) = source.get(a..b).filter(|_| a < b) {
            out.push_str(t);
        }
    }
    out
}

/// Where `quote` is in the source.
pub fn place(source: &str, parsed: &Parsed, quote: &str) -> Option<Range<usize>> {
    let quote = quote.trim();
    if quote.is_empty() {
        return None;
    }
    let text: String = parsed.segs.iter().filter(|s| !s.marker).filter_map(|s| source.get(s.range.clone())).collect();
    let at = text.find(quote)?;
    // (the end is where its last letter ends: what follows may be a mark)
    let last = at + quote.len() - quote.chars().next_back()?.len_utf8();
    let end = display_to_source(parsed, source, last);
    let end = end + source.get(end..)?.chars().next()?.len_utf8();
    Some(display_to_source(parsed, source, at)..end)
}

/// The comment at a place of the text.
pub fn at<'a>(source: &str, remarks: &'a [Remark], head: usize) -> Option<&'a Remark> {
    let parsed = parse(source);
    remarks.iter().find(|r| place(source, &parsed, &r.quote).is_some_and(|p| p.start <= head && head <= p.end))
}

/// `el` with its commented words washed; `at` as in [`crate::peers::over`].
pub fn over(el: AnyElement, source: &str, remarks: &[Remark], at: impl Fn(usize, &App) -> Option<(Point<Pixels>, Pixels)> + 'static) -> AnyElement {
    let parsed = parse(source);
    let places: Vec<(Vec<usize>, bool)> = remarks
        .iter()
        .filter_map(|r| Some((place(source, &parsed, &r.quote)?, r.on)))
        .map(|(p, on)| (source[p.clone()].char_indices().map(|(i, _)| p.start + i).chain([p.end]).collect(), on))
        .collect();
    if places.is_empty() {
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
                    let color = tokens(cx).warning;
                    for (steps, on) in &places {
                        for b in lines(steps.iter().filter_map(|i| at(*i, cx))) {
                            window.paint_quad(fill(b, Hsla { a: if *on { 0.30 } else { 0.15 }, ..color }).corner_radii(px(2.)));
                            let foot = Bounds::new(point(b.left(), b.bottom() - px(2.)), size(b.size.width, px(if *on { 2. } else { 1. })));
                            window.paint_quad(fill(foot, Hsla { a: if *on { 0.9 } else { 0.5 }, ..color }));
                        }
                    }
                },
            )
            .absolute()
            .size_full(),
        )
        .into_any_element()
}

/// One box for each line the places go through.
fn lines(steps: impl Iterator<Item = (Point<Pixels>, Pixels)>) -> Vec<Bounds<Pixels>> {
    let mut out: Vec<Bounds<Pixels>> = Vec::new();
    for (p, h) in steps {
        match out.last_mut() {
            Some(b) if (b.top() - p.y).abs() < px(1.) && p.x >= b.left() => b.size.width = b.size.width.max(p.x - b.left()),
            _ => out.push(Bounds::new(p, size(px(0.), h))),
        }
    }
    out.retain(|b| b.size.width > px(0.5));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_are_found_among_the_marks() {
        let s = "The **train** is at [nine](https://x.example), é";
        let p = parse(s);
        let q = shown(s, 0..s.len());
        assert_eq!(q, "The train is at nine, é");
        assert_eq!(&s[place(s, &p, "train is").unwrap()], "train** is");
        assert_eq!(&s[place(s, &p, "train").unwrap()], "train");
        assert_eq!(&s[place(s, &p, ", é").unwrap()], ", é");
        assert_eq!(place(s, &p, "ten"), None);
        assert_eq!(place(s, &p, " "), None);
        assert_eq!(shown(s, 6..11), "train");
    }

    #[test]
    fn one_box_a_line() {
        let h = px(20.);
        let at = |x: f32, y: f32| (point(px(x), px(y)), h);
        let b = lines([at(50., 0.), at(60., 0.), at(70., 0.), at(0., 20.), at(9., 20.)].into_iter());
        assert_eq!(b.len(), 2);
        assert_eq!((b[0].size.width, b[1].size.width), (px(20.), px(9.)));
    }
}
