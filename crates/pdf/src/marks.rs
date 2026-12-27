//! What people left on a page: highlights, underlines and notes.

use hayro::hayro_interpret::TransformExt;
use hayro::hayro_interpret::hayro_syntax::object::{Array, Dict, Name, Rect as PdfRect, String as PdfString};
use hayro::hayro_interpret::hayro_syntax::page::Page;
use hayro::kurbo::{Affine, Point};

use crate::{PageText, Rect};

/// Text as it is, whatever signs it has.
pub fn as_is(text: &str) -> String {
    folio_core::spans_to_inline(&[folio_core::Span { text: text.trim().into(), marks: Default::default(), link: None }])
}

/// What marks are in a page of Folio, as a kind of block and its text: what was marked, as a quote; what was written
/// about it, under it. `at` says a page, from 1.
pub fn written(marks: &[Mark], at: impl Fn(usize) -> String) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    for m in marks {
        let at = at(m.page + 1);
        let (quote, note) = (as_is(&m.quote), as_is(&m.note));
        if m.kind != MarkKind::Note && !quote.is_empty() {
            out.push(("quote", format!("{quote} ({at})")));
            if !note.is_empty() {
                out.push(("paragraph", note));
            }
        } else if !note.is_empty() {
            out.push(("paragraph", format!("{note} ({at})")));
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    Highlight,
    Underline,
    Strike,
    /// Of its own, not over any text.
    Note,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// From 0.
    pub page: usize,
    pub kind: MarkKind,
    /// The text it is over.
    pub quote: String,
    /// What was written on it.
    pub note: String,
    /// Red, green and blue, from 0 to 1.
    pub color: Option<[f32; 3]>,
    /// Where it is.
    pub boxes: Vec<Rect>,
}

pub(crate) fn read(page: &Page<'_>, index: usize, text: &PageText) -> Vec<Mark> {
    let Some(list) = page.raw().get::<Array<'_>>(b"Annots".as_slice()) else { return Vec::new() };
    let place = page.initial_transform(true).to_kurbo();
    let mut out: Vec<Mark> = list.filter_iter::<Dict<'_>>().filter_map(|a| one(&a, index, text, place)).collect();
    // As it is read: from the top down.
    let top = |m: &Mark| m.boxes.first().map_or((0., 0.), |b| (b.y, b.x));
    out.sort_by(|a, b| top(a).partial_cmp(&top(b)).unwrap_or(std::cmp::Ordering::Equal));
    out
}

fn one(a: &Dict<'_>, page: usize, text: &PageText, place: Affine) -> Option<Mark> {
    let kind = match a.get::<Name<'_>>(b"Subtype".as_slice())?.as_ref() {
        b"Highlight" => MarkKind::Highlight,
        b"Underline" | b"Squiggly" => MarkKind::Underline,
        b"StrikeOut" => MarkKind::Strike,
        b"Text" | b"FreeText" => MarkKind::Note,
        _ => return None,
    };
    let note = a.get::<PdfString<'_>>(b"Contents".as_slice()).map(|s| words(s.as_bytes())).unwrap_or_default();
    let numbers = |key: &[u8]| a.get::<Array<'_>>(key).map(|l| l.iter::<f32>().collect::<Vec<_>>()).unwrap_or_default();
    let mut boxes: Vec<Rect> = numbers(b"QuadPoints").chunks_exact(8).map(|q| bounds(place, q.chunks_exact(2).map(|p| (p[0], p[1])))).collect();
    if boxes.is_empty() {
        let r = a.get::<PdfRect>(b"Rect".as_slice())?;
        boxes.push(bounds(place, [(r.x0 as f32, r.y0 as f32), (r.x1 as f32, r.y1 as f32)].into_iter()));
    }
    let quote = if kind == MarkKind::Note { String::new() } else { text.inside(&boxes) };
    if quote.is_empty() && note.is_empty() {
        return None;
    }
    let color = match numbers(b"C")[..] {
        [r, g, b] => Some([r, g, b]),
        [g] => Some([g, g, g]),
        _ => None,
    };
    Some(Mark { page, kind, quote, note, color, boxes })
}

fn bounds(place: Affine, points: impl Iterator<Item = (f32, f32)>) -> Rect {
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for (x, y) in points {
        let p = place * Point::new(x.into(), y.into());
        (x0, y0, x1, y1) = (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y));
    }
    Rect { x: x0 as f32, y: y0 as f32, w: (x1 - x0) as f32, h: (y1 - y0) as f32 }
}

/// A text of the PDF: UTF-16 or UTF-8 when it says so, else the PDF's own set, that is Latin-1 for almost all of it.
fn words(b: &[u8]) -> String {
    let s = match b {
        [0xfe, 0xff, rest @ ..] => String::from_utf16_lossy(&rest.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        [0xff, 0xfe, rest @ ..] => String::from_utf16_lossy(&rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => b.iter().map(|c| *c as char).collect(),
    };
    s.replace("\r\n", "\n").replace('\r', "\n").trim().to_string()
}
