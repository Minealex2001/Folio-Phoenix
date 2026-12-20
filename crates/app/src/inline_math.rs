//! Inline maths `\( … \)` inside the text of blocks (the old app's format, stored as typed: no new
//! data). With the caret outside, a formula is drawn; with the caret in it, its source is edited.
//!
//! How it is drawn: GPUI 0.3.0 shapes text in runs of one font size and has no inline objects, so
//! the formula's source is swapped, in the shaped text, for invisible placeholder text **of the same
//! byte length** and of about the drawing's width: fixed-width spaces (em, en, ¼ and ⅙ em, whose
//! widths are set in ems by Unicode) joined by WORD JOINERs so a line never wraps inside, padded with
//! zero-width joiners up to the source's length. Every offset of the block then stays the same (the
//! caret, the selection, clicks, wrapping and the read-only views' hit-testing need no mapping), and
//! the drawing (a bitmap from `folio_formula`, made in the background) is painted over the
//! placeholder, on the text's baseline, at the text's size and colour. While a formula has no
//! drawing yet its source shows dimmed; when it does not draw, its source shows with a wavy red line
//! and the message in a tooltip. A formula whose drawing is far wider than its source can hold
//! placeholders for shows its source.
//!
//! Drawings are cached by (source, size, colour, screen scale); their measurements by source, so
//! any text size knows its placeholder before its own bitmap is made.

use folio_i18n::tr;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use folio_formula::{Lang, Palette, Rgba};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ElementId, GlobalElementId, Hsla, IntoElement, LayoutId, Pixels, Point,
    RenderImage, SharedString, Styled, TextLayout, Window, div, img, point, prelude::*, px, size,
};

/// A formula's font size, in ems of the text around it.
const EM_SCALE: f32 = 1.1;
/// The tallest drawing, in ems of the text: a taller one (a fraction) is drawn smaller to fit the line.
const MAX_HEIGHT: f32 = 1.45;
/// Air on each side of a drawing, in ems of the text.
const SIDE: f32 = 0.08;
/// How far (ems) a placeholder's width may be from its drawing's.
const MAX_ERR: f32 = 0.35;
/// Drawings kept (bitmaps of one formula each).
const MAX_IMAGES: usize = 600;

/// The invisible characters placeholders are made of, widest first. The dashes (Unicode line-break
/// class B2) never break between themselves; the spaces (class BA) are glued with WORD JOINERs.
const GLYPHS: [char; 6] = ['\u{2E3B}', '\u{2E3A}', '\u{2014}', '\u{2002}', '\u{2005}', '\u{2006}'];
/// Dashes among [`GLYPHS`] (the rest are spaces).
const DASHES: usize = 3;
/// Their widths in ems where nothing was measured yet (their nominal widths).
const NOMINAL: Widths = [3., 2., 1., 0.5, 0.25, 1. / 6.];
const WORD_JOINER: char = '\u{2060}';
const GRAPHEME_JOINER: char = '\u{034F}';

/// Widths of [`GLYPHS`] in ems of a font (they vary: the long dashes come from fallback fonts).
pub type Widths = [f32; 6];

thread_local! {
    /// Measured [`Widths`] by font family; `None`: the last measured.
    static WIDTHS: RefCell<HashMap<Option<SharedString>, Widths>> = RefCell::new(HashMap::new());
}

/// The [`Widths`] of the window's current font, measured once per family.
pub fn measure(window: &mut Window) -> Widths {
    let style = window.text_style();
    let family = Some(style.font_family.clone());
    if let Some(w) = WIDTHS.with(|m| m.borrow().get(&family).copied()) {
        return w;
    }
    let font_px = 20.;
    let mut w = NOMINAL;
    for (i, ch) in GLYPHS.iter().enumerate() {
        let s = ch.to_string();
        let run = gpui::TextRun { len: s.len(), font: style.font(), color: style.color, background_color: None, underline: None, strikethrough: None };
        let l = window.text_system().layout_line(&s, px(font_px), &[run], None);
        w[i] = f32::from(l.width) / font_px;
    }
    WIDTHS.with(|m| {
        let mut m = m.borrow_mut();
        m.insert(family, w);
        m.insert(None, w);
    });
    w
}

/// The [`Widths`] last measured (for text built without a window: the read-only views).
pub fn last_widths() -> Widths {
    WIDTHS.with(|m| m.borrow().get(&None).copied()).unwrap_or(NOMINAL)
}
/// What the text can show for a formula right now.
#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    /// It draws: its placeholder is this wide (ems of the text).
    Ready(f32),
    /// Not measured yet (its drawing is on its way once something asks for it).
    Pending,
    /// It does not draw: why (Spanish).
    Failed(SharedString),
}

/// Size of a drawing per em of the formula's own font, ink only.
#[derive(Clone, Copy, Debug)]
struct Metrics {
    w: f32,
    h: f32,
}

/// A drawing, in logical pixels; `base`: from its top to its baseline.
#[derive(Clone)]
pub struct Img {
    pub image: Arc<RenderImage>,
    pub w: f32,
    pub h: f32,
    pub base: f32,
}

enum Slot {
    Pending,
    Ready(Img),
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    src: u64,
    em: u32,
    color: u32,
    scale: u32,
}

struct Job {
    key: Key,
    src: String,
    em: f32,
    color: Rgba,
    scale: f32,
}

#[derive(Default)]
struct Cache {
    metrics: HashMap<String, Result<Metrics, String>>,
    images: HashMap<Key, (Slot, u64)>,
    jobs: Vec<Job>,
    evicted: Vec<Arc<RenderImage>>,
    tick: u64,
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
}

fn hash_of(s: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// Share of the formula's size it is drawn at so it fits the line.
fn fit(m: &Metrics) -> f32 {
    (MAX_HEIGHT / (EM_SCALE * m.h).max(1e-3)).min(1.)
}

/// What the text can show for the formula `src` (whole, `\(` to `\)`).
pub fn look(src: &str) -> Look {
    CACHE.with(|c| match c.borrow().metrics.get(src) {
        Some(Ok(m)) => Look::Ready(m.w * EM_SCALE * fit(m) + 2. * SIDE),
        Some(Err(e)) => Look::Failed(e.clone().into()),
        None => Look::Pending,
    })
}

/// Placeholder text for a formula whose source is `len` bytes and whose drawing is `w_em` ems of the
/// text wide, in a font whose glyphs are `widths` wide: exactly `len` bytes, about `w_em` wide, with
/// no line break inside. None when no such text fits in `len` bytes (the source then shows instead).
pub fn placeholder(len: usize, w_em: f32, widths: &Widths) -> Option<String> {
    let mut best: Option<([usize; 6], f32)> = None;
    let most = (w_em.max(0.) / widths[0].max(0.5)).ceil() as usize + 1;
    for combo in 0..(most + 1) * 32 {
        let mut n = [combo / 32, 0, 0, 0, 0, 0];
        for (i, slot) in n.iter_mut().enumerate().skip(1) {
            *slot = (combo >> (i - 1)) & 1;
        }
        let spaces: usize = n[DASHES..].iter().sum();
        // 3 bytes a glyph, and a WORD JOINER (3) between two spaces.
        let bytes = 3 * n.iter().sum::<usize>() + 3 * spaces.saturating_sub(1);
        if bytes == 0 || bytes > len || len - bytes == 1 {
            continue;
        }
        let w: f32 = n.iter().zip(widths).map(|(c, w)| *c as f32 * w).sum();
        let err = (w - w_em).abs();
        if best.is_none_or(|(_, e)| err < e - 1e-4) {
            best = Some((n, err));
        }
    }
    let (n, err) = best?;
    // Further off and the drawing would cover its neighbours (its side air is 0.16 em), or leave a hole.
    if err > MAX_ERR {
        return None;
    }
    let mut out = String::with_capacity(len);
    let mut spaces = 0;
    for (i, count) in n.iter().enumerate() {
        for _ in 0..*count {
            if i >= DASHES {
                if spaces > 0 {
                    out.push(WORD_JOINER);
                }
                spaces += 1;
            }
            out.push(GLYPHS[i]);
        }
    }
    let mut rest = len - out.len();
    // Zero-width padding: WORD JOINERs (3 bytes) to make the rest even, then GRAPHEME JOINERs (2).
    let joiners = if rest % 2 == 1 { 1 } else if rest >= 6 { 2 } else { 0 };
    for _ in 0..joiners {
        out.push(WORD_JOINER);
        rest -= 3;
    }
    for _ in 0..rest / 2 {
        out.push(GRAPHEME_JOINER);
    }
    debug_assert_eq!(out.len(), len);
    (out.len() == len).then_some(out)
}
/// The drawing of `src` for text of `font_px` in `color` on a screen of `scale`, asking for it when
/// missing (call [`start_jobs`] after building the frame).
pub fn image(src: &str, font_px: f32, color: Hsla, scale: f32) -> Option<Img> {
    let rgba = crate::formula_view::rgba(color);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        let f = match c.metrics.get(src) {
            Some(Ok(m)) => fit(m),
            Some(Err(_)) => return None,
            None => 1.,
        };
        let em = font_px * EM_SCALE * f;
        let key = Key {
            src: hash_of(src),
            em: (em * 100.).round() as u32,
            color: u32::from_be_bytes([rgba.r, rgba.g, rgba.b, rgba.a]),
            scale: (scale * 100.).round() as u32,
        };
        c.tick += 1;
        let tick = c.tick;
        if let Some((slot, t)) = c.images.get_mut(&key) {
            *t = tick;
            return match slot {
                Slot::Ready(i) => Some(i.clone()),
                _ => None,
            };
        }
        c.images.insert(key, (Slot::Pending, tick));
        c.jobs.push(Job { key, src: src.to_string(), em, color: rgba, scale });
        None
    })
}

/// Starts the drawings asked for and releases the evicted bitmaps; the windows are refreshed as each
/// arrives.
pub fn start_jobs(window: &mut Window, cx: &mut App) {
    let (jobs, evicted) = CACHE.with(|c| {
        let mut c = c.borrow_mut();
        (std::mem::take(&mut c.jobs), std::mem::take(&mut c.evicted))
    });
    for img in evicted {
        let _ = window.drop_image(img);
    }
    for job in jobs {
        let bg = cx.background_executor().clone();
        cx.spawn(async move |cx| {
            let Job { key, src, em, color, scale } = job;
            let source = src.clone();
            let started = std::time::Instant::now();
            let result = bg
                .spawn(async move {
                    let dark = 0.2126 * color.r as f32 + 0.7152 * color.g as f32 + 0.0722 * color.b as f32 > 128.;
                    let pal = Palette { text: color, ..Palette::dark_default() };
                    folio_formula::render(Lang::Tex { display: false }, &source, em, &pal, Some(scale)).and_then(|(r, b)| {
                        let no_image = || folio_formula::Problem::new(folio_formula::ProblemKind::Crashed, tr!("editor-blocks-no-image"));
                        let b = b.ok_or_else(no_image)?;
                        let image = crate::formula_view::to_render_image(&b, dark).ok_or_else(no_image)?;
                        Ok((r, image))
                    })
                })
                .await;
            crate::diag::debug(
                "inline_math: drawn",
                &[("bytes", src.len().into()), ("ok", result.is_ok().into()), ("took", started.elapsed().into())],
            );
            CACHE.with(|c| {
                let mut c = c.borrow_mut();
                let tick = c.tick;
                match result {
                    Ok((r, image)) => {
                        // The SVG has 2 units of padding on each side (see folio_formula's tex.rs).
                        let m = Metrics { w: ((r.width - 4.) / em).max(0.), h: ((r.height - 4.) / em).max(0.) };
                        c.metrics.insert(src, Ok(m));
                        let img = Img { image, w: r.width, h: r.height, base: r.baseline.unwrap_or(r.height) };
                        c.images.insert(key, (Slot::Ready(img), tick));
                    }
                    Err(p) => {
                        c.metrics.insert(src, Err(p.message));
                        c.images.insert(key, (Slot::Failed, tick));
                    }
                }
                if c.images.len() > MAX_IMAGES {
                    let mut old: Vec<(Key, u64)> = c.images.iter().map(|(k, (_, t))| (*k, *t)).collect();
                    old.sort_by_key(|x| x.1);
                    for (k, _) in old.into_iter().take(MAX_IMAGES / 4) {
                        if let Some((Slot::Ready(i), _)) = c.images.remove(&k) {
                            c.evicted.push(i.image);
                        }
                    }
                }
                if c.metrics.len() > 20_000 {
                    c.metrics.clear();
                }
            });
            let _ = cx.update(|cx| cx.refresh_windows());
        })
        .detach();
    }
}

/// Something drawn over the text at a formula.
pub enum Mark {
    /// The drawing of `src` over its placeholder, with this opacity (it fades in).
    Draw { src: String, opacity: f32 },
    /// A formula that does not draw: its message as a tooltip.
    Tip { msg: SharedString },
}

/// The elements for `marks` (with where the formula starts and ends in the text: the top of its line,
/// window coordinates), laid out and prepainted: paint them after the text. `font_px`, `line_h` and
/// `color`: the text's. Asks for missing drawings (and starts them).
pub fn overlay(id: u64, marks: Vec<(Point<Pixels>, Point<Pixels>, Mark)>, font_px: f32, line_h: Pixels, color: Hsla, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
    let style = window.text_style();
    // Where gpui puts the baseline in a line (as in its own text painting).
    let run = gpui::TextRun { len: 1, font: style.font(), color, background_color: None, underline: None, strikethrough: None };
    let probe = window.text_system().layout_line("x", px(font_px), &[run], None);
    let baseline = (line_h - probe.ascent - probe.descent) / 2. + probe.ascent;
    let scale = window.scale_factor();
    let any = AvailableSpace::MinContent;
    let mut out = Vec::new();
    for (i, (a, b, mark)) in marks.into_iter().enumerate() {
        // A line can break just before a placeholder: its start is then the end of the line above.
        let same_line = a.y == b.y && b.x > a.x;
        match mark {
            Mark::Draw { src, opacity } => {
                let Some(d) = image(&src, font_px, color, scale) else { continue };
                // Centred in its placeholder; after a break, against the placeholder's end.
                let x = if same_line { a.x + (b.x - a.x - px(d.w)) / 2. } else { b.x - px(d.w + SIDE * font_px) };
                let y = b.y + baseline - px(d.base);
                let mut el = div().opacity(opacity).w(px(d.w)).h(px(d.h)).child(img(d.image).size_full()).into_any_element();
                el.prepaint_as_root(point(x, y), size(any, any), window, cx);
                out.push(el);
            }
            Mark::Tip { msg } => {
                let (at, w) = if same_line { (a, b.x - a.x) } else { (point(b.x - px(font_px * 2.), b.y), px(font_px * 2.)) };
                let tid = ElementId::NamedInteger("inline-math-tip".into(), id.wrapping_mul(31).wrapping_add(i as u64));
                let mut el = div()
                    .id(tid)
                    .w(w.max(px(4.)))
                    .h(line_h)
                    .tooltip(folio_ui::primitives::Tooltip::text(msg))
                    .into_any_element();
                el.prepaint_as_root(at, size(any, any), window, cx);
                out.push(el);
            }
        }
    }
    start_jobs(window, cx);
    out
}

// ------------------------------------------------------------------------------- read-only text

/// A formula of a read-only text, in its displayed text.
pub struct Item {
    pub range: Range<usize>,
    pub src: String,
    pub look: ItemLook,
}

#[derive(Clone, PartialEq)]
pub enum ItemLook {
    /// Its placeholder is in the text: its drawing goes over it.
    Drawn,
    /// Its source shows (dimmed) until its drawing arrives.
    Pending,
    /// Its source shows, underlined; this message as a tooltip.
    Failed(SharedString),
    /// Its source shows: it draws, but too wide for a placeholder.
    Source,
}

/// The displayed text of a read-only block with its formulas' placeholders swapped in, and what to
/// draw (`ranges`: the formulas' ranges in `display`, from the core parser's `math` runs).
pub fn read_only(display: &str, ranges: impl Iterator<Item = Range<usize>>) -> (String, Vec<Item>) {
    let widths = last_widths();
    let mut text = display.to_string();
    let mut items = Vec::new();
    for range in ranges {
        let Some(src) = display.get(range.clone()) else { continue };
        let look = match look(src) {
            Look::Ready(w) => match placeholder(src.len(), w, &widths) {
                Some(ph) => {
                    text.replace_range(range.clone(), &ph);
                    ItemLook::Drawn
                }
                None => ItemLook::Source,
            },
            Look::Pending => ItemLook::Pending,
            Look::Failed(m) => ItemLook::Failed(m),
        };
        items.push(Item { range, src: src.to_string(), look });
    }
    (text, items)
}

/// A read-only text (a `StyledText` as `child`, its layout `layout`) with its formulas drawn over it.
pub struct MathText {
    child: AnyElement,
    layout: TextLayout,
    items: Vec<Item>,
    id: u64,
    color: Option<Hsla>,
}

impl MathText {
    /// `id`: tells this text's tooltips apart from other texts'. `color`: the drawings' colour (the
    /// text's when None).
    pub fn new(child: AnyElement, layout: TextLayout, items: Vec<Item>, id: u64, color: Option<Hsla>) -> Self {
        MathText { child, layout, items, id, color }
    }
}

impl gpui::Element for MathText {
    type RequestLayoutState = ();
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        self.child.prepaint(window, cx);
        // The placeholders were made with the widths last measured: measure this font, and draw
        // again once if it was new.
        let family = Some(window.text_style().font_family.clone());
        if !WIDTHS.with(|m| m.borrow().contains_key(&family)) {
            measure(window);
            cx.refresh_windows();
        }
        let style = window.text_style();
        let font_px = f32::from(style.font_size.to_pixels(window.rem_size()));
        let color = self.color.unwrap_or(style.color);
        let line_h = self.layout.line_height();
        let mut marks = Vec::new();
        for it in &self.items {
            let (Some(a), Some(b)) = (self.layout.position_for_index(it.range.start), self.layout.position_for_index(it.range.end)) else { continue };
            match &it.look {
                ItemLook::Drawn => marks.push((a, b, Mark::Draw { src: it.src.clone(), opacity: 1. })),
                ItemLook::Failed(msg) => marks.push((a, b, Mark::Tip { msg: msg.clone() })),
                // Ask for the drawing; the text is refreshed when it arrives.
                ItemLook::Pending => {
                    let _ = image(&it.src, font_px, color, window.scale_factor());
                }
                ItemLook::Source => {}
            }
        }
        overlay(self.id, marks, font_px, line_h, color, window, cx)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        overlay: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
        for el in overlay {
            el.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Widths as measured in Segoe UI on Windows (the long dashes come from a fallback font).
    const SEGOE: Widths = [1.994, 1.488, 1., 0.5, 0.25, 1. / 6.];

    fn width(ph: &str) -> f32 {
        ph.chars().filter_map(|c| GLYPHS.iter().position(|g| *g == c)).map(|i| SEGOE[i]).sum()
    }

    #[test]
    fn placeholders_keep_the_length_and_come_close_to_the_width() {
        for widths in [SEGOE, NOMINAL] {
            for len in 5..80 {
                for tenths in 1..80 {
                    let w = tenths as f32 / 10.;
                    let Some(ph) = placeholder(len, w, &widths) else { continue };
                    assert_eq!(ph.len(), len, "len {len} w {w}");
                    let got: f32 = ph.chars().filter_map(|c| GLYPHS.iter().position(|g| *g == c)).map(|i| widths[i]).sum();
                    assert!((got - w).abs() <= MAX_ERR, "len {len} w {w}: {got}");
                    // Two spaces always have a WORD JOINER between them (no line break inside).
                    let chars: Vec<char> = ph.chars().collect();
                    for p in chars.windows(2) {
                        assert!(!(GLYPHS[DASHES..].contains(&p[0]) && GLYPHS[DASHES..].contains(&p[1])), "{ph:?}");
                    }
                }
            }
        }
        // Usual formulas fit their source: x, x^2, a sum, a fraction, E = mc^2, a long sum.
        for (src, w) in [(r"\(x\)", 0.7), (r"\(x^2\)", 1.2), (r"\(\sum\)", 1.3), (r"\(\frac{a}{b}\)", 0.8), (r"\(E = mc^2\)", 3.6), (r"\(\sum_{i=1}^{n} x_i\)", 3.4)] {
            let ph = placeholder(src.len(), w, &SEGOE).unwrap_or_else(|| panic!("{src}"));
            assert!((width(&ph) - w).abs() <= 0.26, "{src}: {}", width(&ph));
        }
        // Far wider than its source can hold: none (the source shows).
        assert!(placeholder(5, 9., &SEGOE).is_none());
    }
    #[test]
    fn read_only_text_keeps_its_offsets() {
        CACHE.with(|c| {
            c.borrow_mut().metrics.insert(r"\(a\)".into(), Ok(Metrics { w: 0.5, h: 0.7 }));
            c.borrow_mut().metrics.insert(r"\(b\)".into(), Err("Orden desconocida: \\b".into()));
        });
        let display = r"x \(a\) y \(b\) z \(c\)";
        let ranges = vec![2..7, 10..15, 18..23];
        let (text, items) = read_only(display, ranges.into_iter());
        assert_eq!(text.len(), display.len());
        assert_ne!(&text[2..7], r"\(a\)");
        assert_eq!(&text[10..], &display[10..], "the failing and the pending ones keep their source");
        let looks: Vec<_> = items.iter().map(|i| i.look.clone()).collect();
        assert!(looks[0] == ItemLook::Drawn && matches!(looks[1], ItemLook::Failed(_)) && looks[2] == ItemLook::Pending);
        // Tall formulas are drawn smaller to fit the line.
        assert!(fit(&Metrics { w: 1., h: 3. }) < 0.5 && fit(&Metrics { w: 1., h: 0.8 }) == 1.);
    }
}
