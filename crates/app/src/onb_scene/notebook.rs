//! The notebook being made, at the right of its steps: a cover with the name as it is written, a strap with
//! a padlock, the sheet of the recovery key coming out from behind, and the copies in a fan.
//!
//! Everything is turned a few degrees at one moment or another and GPUI turns neither text nor pictures,
//! so it is drawn with resvg (like the turned nodes of a canvas, `canvas_raster.rs`) in two pictures: what
//! is behind the notebook and the notebook itself, with GPUI's shadow between them. A picture is drawn
//! again only when its SVG changes: still, the notebook costs nothing.

use std::sync::Arc;
use std::time::Instant;

use folio_ui::{Appearance, IconName, Tokens, mix};
use gpui::prelude::*;
use gpui::{AnyElement, App, BoxShadow, Corners, Hsla, Pixels, RenderImage, SharedString, TextRun, Window, canvas, div, font, point, px, rgb, size};
use resvg::{tiny_skia, usvg};

use super::glide::{Curve, Glide, How, out, since, spring};

/// The notebook, in its own units (px at scale 1).
pub const W: f32 = 264.;
pub const H: f32 = 344.;

// The materials. They are not tokens: a notebook is the same thing in the dark and in the light.
const PAPER: u32 = 0xf6f2e6;
const PAPER_LINE: u32 = 0xc9c3ae;
const PAPER_INK: u32 = 0x22231d;
const PAPER_FAINT: u32 = 0x5b5c50;
const SHEET: u32 = 0xfbf8ee;
const SHEET_LINE: u32 = 0xd9d4c1;
const PAGES: u32 = 0xe9e5d6;
const PAGES_EDGE: u32 = 0xb9b5a4;
const STRAP: u32 = 0x2b2a24;
const STEEL: u32 = 0xd8d3c2;
const BRASS: u32 = 0xe6b65c;
const BRASS_LINE: u32 = 0xc08f36;
const KEYHOLE: u32 = 0x3b2e12;
/// What the accent is mixed with: the lit and the shaded end of the cover, and the copies.
const COVER_LIGHT: u32 = 0x1a1d12;
const COVER_DARK: u32 = 0x161910;
const COPY_DARK: u32 = 0x171a10;

/// The label's text: size, width, and the smallest size a long word may ask for.
const NAME: f32 = 22.;
const NAME_MIN: f32 = 15.;
const NAME_W: f32 = 160.;
const NAME_LINES: usize = 3;
/// A letter lands in this long.
const INK_MS: u64 = 300;

/// What the scene says about it.
#[derive(Clone, PartialEq)]
pub struct Facts {
    pub name: SharedString,
    pub icon: IconName,
    /// The small line under the name.
    pub note: &'static str,
    /// The strap is on, and its padlock shut.
    pub strap: bool,
    pub shut: bool,
    pub sheet: bool,
    /// The fan of copies, oldest first.
    pub fan: bool,
    pub dates: [String; 3],
    /// Slightly turned: it is not locked.
    pub loose: bool,
}

/// A picture and the SVG it was drawn from.
#[derive(Default)]
struct Layer {
    key: String,
    image: Option<Arc<RenderImage>>,
}

pub struct Notebook {
    facts: Option<Facts>,
    letters: Vec<(char, Option<Instant>)>,
    /// Displacement and turn (degrees).
    body: Glide<3>,
    strap: Glide<1>,
    strap_shown: Glide<1>,
    shackle: Glide<1>,
    sheet: Glide<1>,
    fan: Glide<1>,
    fan_shown: Glide<1>,
    icon_pop: Glide<1>,
    back: Layer,
    front: Layer,
    stale: Vec<Arc<RenderImage>>,
}

impl Notebook {
    pub fn new() -> Self {
        let z = Glide::new([0.]);
        Self {
            facts: None,
            letters: Vec::new(),
            body: Glide::new([0.; 3]),
            strap: z,
            strap_shown: z,
            shackle: Glide::new([1.]),
            sheet: z,
            fan: z,
            fan_shown: z,
            icon_pop: Glide::new([1.]),
            back: Layer::default(),
            front: Layer::default(),
            stale: Vec::new(),
        }
    }

    pub fn set(&mut self, f: Facts, still: bool, now: Instant) {
        let first = self.facts.is_none();
        let go = |g: &mut Glide<1>, on: bool, how: How| {
            let to = [if on { 1. } else { 0. }];
            if first || still { g.jump(to) } else { g.go(to, how, now) }
        };
        go(&mut self.strap, f.strap, spring(620));
        go(&mut self.strap_shown, f.strap, out(260));
        go(&mut self.shackle, !f.shut, spring(260));
        go(&mut self.sheet, f.sheet, spring(800));
        go(&mut self.fan, f.fan, spring(700));
        go(&mut self.fan_shown, f.fan, out(260));
        let place = if f.sheet {
            [-24., 34., -2.]
        } else if f.fan {
            [-34., 24., -2.]
        } else {
            [0., 0., if f.loose { -3. } else { 0. }]
        };
        if first || still { self.body.jump(place) } else { self.body.go(place, spring(620), now) }
        let old = self.facts.as_ref();
        if old.is_some_and(|o| o.icon != f.icon) && !still {
            self.icon_pop.jump([0.5]);
            self.icon_pop.go([1.], spring(260), now);
        }
        if old.is_none_or(|o| o.name != f.name) {
            let same = self.letters.iter().zip(f.name.chars()).take_while(|(a, b)| a.0 == *b).count();
            self.letters.truncate(same);
            let birth = (!first && !still).then_some(now);
            self.letters.extend(f.name.chars().skip(same).map(|c| (c, birth)));
        }
        self.facts = Some(f);
    }

    pub fn moving(&self, now: Instant) -> bool {
        self.body.moving(now)
            || [&self.strap, &self.strap_shown, &self.shackle, &self.sheet, &self.fan, &self.fan_shown, &self.icon_pop].iter().any(|g| g.moving(now))
            || self.letters.iter().any(|l| l.1.is_some_and(|b| now.saturating_duration_since(b).as_millis() < u128::from(INK_MS)))
    }

    /// The notebook at scale `k`, in a box of [`W`] x [`H`]; the copies and the sheet stick out of it.
    pub fn element(&mut self, k: f32, t: &Tokens, now: Instant, window: &mut Window, cx: &mut App) -> AnyElement {
        for img in self.stale.drain(..) {
            let _ = window.drop_image(img);
        }
        let Some(f) = self.facts.clone() else { return div().into_any_element() };
        let dpr = window.scale_factor();
        let [dx, dy, turn] = self.body.at(now);
        let [sheet] = self.sheet.at(now);
        let [fan] = self.fan.at(now);
        let [fan_shown] = self.fan_shown.at(now);

        let behind = sheet > 0.01 || fan_shown > 0.01;
        let back = behind.then(|| {
            let mut s = String::new();
            if fan_shown > 0.01 {
                for (i, (x, y, r)) in [(96., -66., 15.), (62., -46., 10.), (26., -24., 5.)].into_iter().enumerate() {
                    s.push_str(&copy_svg(x * fan, y * fan, r * fan, fan_shown, &f.dates[i], t, window));
                }
            }
            if sheet > 0.01 {
                s.push_str(&sheet_svg(sheet, t));
            }
            s
        });
        let front = self.front_svg(&f, (dx, dy, turn), t, now, window, cx);

        // Boxes the pictures cover, in the notebook's units: x, y, width, height.
        const BACK: (f32, f32, f32, f32) = (-20., -130., 440., 520.);
        const FRONT: (f32, f32, f32, f32) = (-60., -30., 480., 440.);
        let back = back.and_then(|s| Self::picture(&mut self.back, &mut self.stale, s, BACK, k * dpr));
        let front = Self::picture(&mut self.front, &mut self.stale, front, FRONT, k * dpr);

        let shadow = BoxShadow { color: gpui::black().opacity(if t.appearance == Appearance::Dark { 0.5 } else { 0.34 }), offset: point(px(16. * k), px(26. * k)), blur_radius: px(23. * k), spread_radius: px(0.), inset: false };
        let paint = move |img: Arc<RenderImage>, area: (f32, f32, f32, f32), b: gpui::Bounds<Pixels>, window: &mut Window| {
            let at = gpui::Bounds::new(b.origin + point(px(area.0 * k), px(area.1 * k)), size(px(area.2 * k), px(area.3 * k)));
            let _ = window.paint_image(at, at, Corners::default(), img, 0, false);
        };
        div()
            .flex_none()
            .relative()
            .w(px(W * k))
            .h(px(H * k))
            .child(
                canvas(
                    |_, _, _| {},
                    move |b, _, window, _| {
                        if let Some(img) = back {
                            paint(img, BACK, b, window);
                        }
                        let book = gpui::Bounds::new(b.origin + point(px(dx * k), px(dy * k)), b.size);
                        window.paint_drop_shadows(book, Corners::all(px(12. * k)), &[shadow]);
                        if let Some(img) = front {
                            paint(img, FRONT, b, window);
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .into_any_element()
    }

    fn picture(layer: &mut Layer, stale: &mut Vec<Arc<RenderImage>>, body: String, area: (f32, f32, f32, f32), scale: f32) -> Option<Arc<RenderImage>> {
        let (x, y, w, h) = area;
        let (pw, ph) = (((w * scale).round() as u32).clamp(1, 4096), ((h * scale).round() as u32).clamp(1, 4096));
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{pw}" height="{ph}" viewBox="{x} {y} {w} {h}" preserveAspectRatio="none">{body}</svg>"#);
        if layer.key != svg {
            let opt = usvg::Options { fontdb: crate::canvas_raster::fontdb(), ..Default::default() };
            let drawn = usvg::Tree::from_str(&svg, &opt).ok().and_then(|tree| {
                let mut pixmap = tiny_skia::Pixmap::new(pw, ph)?;
                resvg::render(&tree, tiny_skia::Transform::identity(), &mut pixmap.as_mut());
                let mut buf = image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(pw, ph, pixmap.take())?;
                for p in buf.chunks_exact_mut(4) {
                    gpui::swap_rgba_pa_to_bgra(p);
                }
                Some(Arc::new(RenderImage::new(smallvec::SmallVec::from_elem(image::Frame::new(buf), 1))))
            });
            if let Some(img) = drawn
                && let Some(old) = layer.image.replace(img)
            {
                stale.push(old);
            }
            layer.key = svg;
        }
        layer.image.clone()
    }

    fn front_svg(&self, f: &Facts, (dx, dy, turn): (f32, f32, f32), t: &Tokens, now: Instant, window: &mut Window, cx: &mut App) -> String {
        let mut s = String::with_capacity(4096);
        let (light, dark) = (mix(t.accent, rgb(COVER_LIGHT).into(), 0.64), mix(t.accent, rgb(COVER_DARK).into(), 0.46));
        s.push_str(&format!(
            r#"<defs><linearGradient id="c" gradientUnits="userSpaceOnUse" x1="-42.3" y1="90.7" x2="306.3" y2="253.3"><stop offset="0" stop-color="{}"/><stop offset="1" stop-color="{}"/></linearGradient></defs>"#,
            hex(light),
            hex(dark)
        ));
        s.push_str(&format!(r#"<g transform="translate({} {}) rotate({} {} {})">"#, n(dx), n(dy), n(turn), W / 2., H / 2.));
        s.push_str(&format!(r#"<path transform="translate(7 6)" d="{}" fill="{}"/>"#, cover_path(0.), css(PAGES_EDGE)));
        s.push_str(&format!(r#"<path transform="translate(6 5)" d="{}" fill="{}"/>"#, cover_path(1.), css(PAGES)));
        s.push_str(&format!(r#"<path d="{}" fill="url(#c)"/>"#, cover_path(0.)));
        s.push_str(&format!(r##"<path d="M24 0h3v{H}h-3z" fill="#000" fill-opacity=".27"/><path d="M27 0h1v{H}h-1z" fill="#fff" fill-opacity=".07"/>"##));
        self.label_svg(f, &mut s, t, now, window);
        // The icon
        let [pop] = self.icon_pop.at(now);
        s.push_str(&format!(
            r#"<g transform="translate(219 301) scale({}) translate(-12 -12)" fill="none" stroke="{}" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" opacity=".75">{}</g>"#,
            n(34. / 24. * pop),
            css(PAPER),
            icon_body(f.icon, cx)
        ));
        s.push_str("</g>");
        // The strap and its padlock: they follow the notebook but stay level.
        let [on] = self.strap.at(now);
        let shown = self.strap_shown.at(now)[0].clamp(0., 1.);
        if shown > 0.01 {
            let away = 1. - on;
            let open = self.shackle.at(now)[0];
            s.push_str(&format!(r#"<g opacity="{}" transform="translate({} {}) rotate({} 134 225)">"#, n(shown), n(dx + 150. * away), n(dy), n(14. * away)));
            s.push_str(&soft_shadow(r#"x="-6" y="219" width="280" height="18" rx="4""#, 6., 0.4));
            s.push_str(&format!(r#"<rect x="-6" y="216" width="280" height="18" rx="4" fill="{}"/>"#, css(STRAP)));
            s.push_str(r#"<g transform="translate(122 190)">"#);
            s.push_str(&soft_shadow(r#"x="6" y="34" width="42" height="33" rx="8""#, 6., 0.45));
            s.push_str(&format!(
                r#"<path transform="translate(0 {})" d="M16 34V22a11 11 0 0 1 22 0v12" fill="none" stroke="{}" stroke-width="5.5" stroke-linecap="round"/><rect x="6" y="30" width="42" height="33" rx="8" fill="{}"/><path d="M6 46h42" stroke="{}" stroke-width="1.5"/><circle cx="27" cy="43" r="4" fill="{}"/><path d="M27 45v8" stroke="{}" stroke-width="3.5" stroke-linecap="round"/></g></g>"#,
                n(-10. * open),
                css(STEEL),
                css(BRASS),
                css(BRASS_LINE),
                css(KEYHOLE),
                css(KEYHOLE)
            ));
        }
        s
    }

    /// The white label with the name (whole words; a long one makes the writing smaller) and its note.
    fn label_svg(&self, f: &Facts, s: &mut String, t: &Tokens, now: Instant, window: &Window) {
        let chars: Vec<char> = self.letters.iter().map(|l| l.0).collect();
        let m = Measure { family: t.serif.clone(), window };
        let wide = |a: usize, b: usize, size: f32| m.width(&chars[a..b].iter().collect::<String>(), size, 600);
        let longest = words(&chars).into_iter().map(|(a, b)| wide(a, b, NAME)).fold(0., f32::max);
        let size = if longest > NAME_W { (NAME * NAME_W / longest).max(NAME_MIN) } else { NAME };
        let (lines, cut) = wrap(&chars, NAME_W, NAME_LINES, |a, b| wide(a, b, size));
        let line_h = size * 1.15;
        let note_h = if f.note.is_empty() { 0. } else { 6. + 11.5 * 1.45 };
        let text_h = lines.len() as f32 * line_h + note_h;
        let h = (28. + text_h).max(96.);
        let (x, y, w) = (52., 58., 184.);
        s.push_str(&format!(
            r#"<rect x="{x}" y="{y}" width="{w}" height="{}" rx="7" fill="{}"/><rect x="{}" y="{}" width="{}" height="{}" rx="4" fill="none" stroke="{}"/>"#,
            n(h),
            css(PAPER),
            x + 3.5,
            y + 3.5,
            w - 7.,
            n(h - 7.),
            css(PAPER_LINE)
        ));
        let (ascent, descent) = m.metrics(size, 600);
        let mut top = y + (h - text_h) / 2.;
        let family = escape(&t.serif);
        s.push_str(&format!(r#"<g font-family="'{family}', serif" font-weight="600" font-size="{}" fill="{}" xml:space="preserve">"#, n(size), css(PAPER_INK)));
        let last = lines.len().saturating_sub(1);
        for (li, &(a, b)) in lines.iter().enumerate() {
            let base = top + (line_h - ascent - descent) / 2. + ascent;
            let dots = if cut && li == last { "…" } else { "" };
            let left = x + (w - m.width(&(chars[a..b].iter().collect::<String>() + dots), size, 600)) / 2.;
            let settled = |i: usize| self.letters[i].1.is_none_or(|birth| since(birth, 0, INK_MS, Curve::Out, now) >= 1.);
            let mut i = a;
            while i < b {
                let at = left + wide(a, i, size);
                if settled(i) {
                    let end = (i..b).find(|&j| !settled(j)).unwrap_or(b);
                    let run: String = chars[i..end].iter().collect();
                    s.push_str(&format!(r#"<text x="{}" y="{}">{}{}</text>"#, n(at), n(base), escape(&run), if end == b { dots } else { "" }));
                    i = end;
                } else {
                    let birth = self.letters[i].1.unwrap_or(now);
                    let (v, o) = (since(birth, 0, INK_MS, Curve::Spring, now), since(birth, 0, INK_MS, Curve::Out, now));
                    s.push_str(&format!(
                        r#"<text x="{}" y="{}" opacity="{}" transform="translate(0 {}) rotate({} {} {})">{}</text>"#,
                        n(at),
                        n(base),
                        n(o),
                        n(8. * (1. - v)),
                        n(6. * (1. - v)),
                        n(at),
                        n(base),
                        escape(&chars[i].to_string())
                    ));
                    i += 1;
                }
            }
            top += line_h;
        }
        s.push_str("</g>");
        if !f.note.is_empty() {
            s.push_str(&format!(
                r#"<text x="{}" y="{}" text-anchor="middle" font-family="'{}', sans-serif" font-size="11.5" fill="{}">{}</text>"#,
                x + w / 2.,
                n(top + 6. + 12.4),
                escape(&t.sans),
                css(PAPER_FAINT),
                f.note
            ));
        }
    }
}

/// Widths of text as GPUI lays it out.
pub(super) struct Measure<'a> {
    pub family: SharedString,
    pub window: &'a Window,

}

impl Measure<'_> {
    fn line(&self, text: &str, size: f32, weight: u16) -> gpui::ShapedLine {
        let mut f = font(self.family.clone());
        f.weight = gpui::FontWeight(f32::from(weight));
        let run = TextRun { len: text.len(), font: f, color: gpui::black(), background_color: None, underline: None, strikethrough: None };
        self.window.text_system().shape_line(SharedString::from(text.to_string()), px(size), &[run], None)
    }
    pub fn width(&self, text: &str, size: f32, weight: u16) -> f32 {
        if text.is_empty() { 0. } else { f32::from(self.line(text, size, weight).width()) * drawn_wider(self, size, weight) }
    }
    fn metrics(&self, size: f32, weight: u16) -> (f32, f32) {
        let l = self.line("H", size, weight);
        (f32::from(l.ascent), f32::from(l.descent))
    }
}

/// resvg and the system do not give a variable font exactly the same widths: how much wider resvg draws it.
fn drawn_wider(m: &Measure, size: f32, weight: u16) -> f32 {
    thread_local!(static KNOWN: std::cell::RefCell<Vec<(String, f32)>> = const { std::cell::RefCell::new(Vec::new()) });
    let key = format!("{}/{size:.1}/{weight}", m.family);
    if let Some(v) = KNOWN.with_borrow(|k| k.iter().find(|k| k.0 == key).map(|k| k.1)) {
        return v;
    }
    const WORD: &str = "cuadernosdeviajes";
    let drawn = |times: usize| {
        let text = WORD.repeat(times);
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><text font-family="'{}', serif" font-weight="{weight}" font-size="{size}">{text}</text></svg>"#,
            escape(&m.family)
        );
        let opt = usvg::Options { fontdb: crate::canvas_raster::fontdb(), ..Default::default() };
        usvg::Tree::from_str(&svg, &opt).ok().map(|t| t.root().abs_bounding_box().width())
    };
    // (the difference of two lengths leaves out the margins of the first and last letters)
    let laid = f32::from(m.line(&WORD.repeat(2), size, weight).width()) / 2.;
    let v = drawn(3).zip(drawn(1)).map(|(a, b)| (a - b) / 2. / laid).filter(|v| (0.8..1.25).contains(v)).unwrap_or(1.);
    KNOWN.with_borrow_mut(|k| k.push((key, v)));
    v
}

/// Where each word starts and ends.
fn words(chars: &[char]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in chars.iter().enumerate() {
        match (c.is_whitespace(), start) {
            (false, None) => start = Some(i),
            (true, Some(a)) => {
                out.push((a, i));
                start = None;
            }
            _ => {}
        }
    }
    out.extend(start.map(|a| (a, chars.len())));
    out
}

/// Break `chars` in at most `max` lines no wider than `room`, between words; only a word wider than a whole
/// line is cut. Returns the lines (ranges) and whether something was left out.
fn wrap(chars: &[char], room: f32, max: usize, width: impl Fn(usize, usize) -> f32) -> (Vec<(usize, usize)>, bool) {
    let mut lines: Vec<(usize, usize)> = Vec::new();
    for (a, b) in words(chars) {
        if let Some(l) = lines.last_mut()
            && width(l.0, b) <= room
        {
            l.1 = b;
            continue;
        }
        let mut a = a;
        while width(a, b) > room {
            let end = (a + 1..b).rev().find(|&e| width(a, e) <= room).unwrap_or(a + 1);
            lines.push((a, end));
            a = end;
        }
        lines.push((a, b));
    }
    let cut = lines.len() > max;
    lines.truncate(max);
    if cut && let Some(l) = lines.last_mut() {
        // Room for the ellipsis.
        while l.1 > l.0 + 1 && width(l.0, l.1) > room * 0.92 {
            l.1 -= 1;
        }
    }
    (lines, cut)
}

/// The cover's outline, `inset` px smaller on each side (the spine's corners are tighter).
fn cover_path(inset: f32) -> String {
    let (x0, y0, x1, y1) = (inset, inset, W - inset, H - inset);
    let (l, r) = (8. - inset, 16. - inset);
    format!(
        "M{} {y0}H{}A{r} {r} 0 0 1 {x1} {}V{}A{r} {r} 0 0 1 {} {y1}H{}A{l} {l} 0 0 1 {x0} {}V{}A{l} {l} 0 0 1 {} {y0}Z",
        x0 + l,
        x1 - r,
        y0 + r,
        y1 - r,
        x1 - r,
        x0 + l,
        y1 - l,
        y0 + l,
        x0 + l
    )
}

/// A soft shadow of a rectangle without a filter: outlines ever wider and fainter.
fn soft_shadow(rect: &str, blur: f32, alpha: f32) -> String {
    shade(&format!("<rect {rect}"), blur, alpha)
}

/// The same for any outline (an element without its end): most of it near the edge, next to nothing far.
fn shade(shape: &str, blur: f32, alpha: f32) -> String {
    const STEPS: usize = 14;
    (0..STEPS)
        .map(|i| {
            let far = (i + 1) as f32 / STEPS as f32;
            // Each adds a little to all that is inside it.
            let each = 2. * alpha * (1. - far + 0.5 / STEPS as f32) / STEPS as f32;
            format!(r##"{shape} fill="#000" stroke="#000" stroke-width="{}" opacity="{each:.4}"/>"##, n(blur * 2. * far))
        })
        .collect()
}


fn copy_svg(x: f32, y: f32, turn: f32, shown: f32, date: &str, t: &Tokens, window: &Window) -> String {
    let w = Measure { family: t.sans.clone(), window }.width(date, 11.5, 400) + 16.;
    // At the left, where the copy in front leaves the most in sight.
    let left = 20.;
    let path = cover_path(0.);
    let mut s = format!(r#"<g opacity="{}" transform="translate({} {}) rotate({} {} {})">"#, n(shown), n(x), n(y), n(turn), W / 2., H / 2.);
    s.push_str(&shade(&format!(r#"<path transform="translate(0 8)" d="{path}""#), 24., back_shade(t)));
    s.push_str(&format!(
        r##"<path d="{path}" fill="{}"/><path d="{}" fill="none" stroke="#fff" stroke-opacity=".13"/><rect x="{}" y="6" width="{}" height="20.7" rx="10.35" fill="#000" fill-opacity=".4"/><text x="{}" y="20.4" text-anchor="middle" font-family="'{}', sans-serif" font-size="11.5" fill="{}">{}</text></g>"##,
        hex(mix(t.accent, rgb(COPY_DARK).into(), 0.38)),
        cover_path(0.5),
        n(left),
        n(w),
        n(left + w / 2.),
        escape(&t.sans),
        css(PAPER),
        escape(date)
    ));
    s
}

/// How dark the shadow of what is behind the notebook gets.
fn back_shade(t: &Tokens) -> f32 {
    if t.appearance == Appearance::Dark { 0.5 } else { 0.28 }
}

/// The sheet of the recovery key: a title and lines, never the key.
fn sheet_svg(up: f32, t: &Tokens) -> String {
    let mut s = format!(r#"<g transform="translate({} {}) rotate({} 138 125)">"#, n(34. * up), n(-92. * up), n(7. * up));
    s.push_str(&shade(r#"<rect x="46" y="28" width="184" height="210" rx="8""#, 22., back_shade(t)));
    s.push_str(&format!(
        r#"<rect x="46" y="20" width="184" height="210" rx="8" fill="{}"/><text x="62" y="50.6" font-family="'{}', serif" font-weight="600" font-size="14" fill="{}">{}</text>"#,
        css(SHEET),
        escape(&t.serif),
        css(PAPER_INK),
        escape(folio_i18n::tr_static!("onb-scene-sheet-title"))
    ));
    for i in 0..6 {
        let w = if i % 2 == 0 { 152. } else { 121.6 };
        s.push_str(&format!(r#"<rect x="62" y="{}" width="{w}" height="7" rx="3.5" fill="{}"/>"#, 64.2 + i as f32 * 16., css(SHEET_LINE)));
    }
    s.push_str("</g>");
    s
}

/// The drawing inside an icon's file.
fn icon_body(icon: IconName, cx: &App) -> String {
    let bytes = cx.asset_source().load(icon.path()).ok().flatten().unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    let Some(svg) = text.find("<svg") else { return String::new() };
    let Some(open) = text[svg..].find('>').map(|i| svg + i + 1) else { return String::new() };
    text.rfind("</svg>").filter(|end| *end > open).map(|end| text[open..end].to_string()).unwrap_or_default()
}

/// A number as short as the drawing needs.
fn n(v: f32) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

fn css(v: u32) -> String {
    format!("#{v:06x}")
}

fn hex(c: Hsla) -> String {
    let c: gpui::Rgba = c.into();
    let b = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Dates of the last three copies made every `minutes`, oldest first, as if it were nine in the morning.
pub fn copy_dates(minutes: u32) -> [String; 3] {
    const DAY: i64 = 1440;
    let every = i64::from(minutes.max(1));
    let day = |n: i64| match n {
        0 => folio_i18n::tr!("onb-scene-ago-today"),
        1 => folio_i18n::tr!("onb-scene-ago-yesterday"),
        2 => folio_i18n::tr!("onb-scene-ago-2days"),
        n if n % 7 == 0 => folio_i18n::tr!("onb-scene-ago-weeks", count = n / 7),
        n => folio_i18n::tr!("onb-scene-ago-days", count = n),
    };
    [2, 1, 0].map(|back| {
        if every % DAY == 0 {
            return day(back * every / DAY);
        }
        let at = 9 * 60 - back * every;
        let (days, minute) = (-at.div_euclid(DAY), at.rem_euclid(DAY));
        folio_i18n::tr!("onb-scene-ago-at", day = day(days), hour = minute / 60, minute = format!("{:02}", minute % 60))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str, max: usize) -> (Vec<String>, bool) {
        let c: Vec<char> = text.chars().collect();
        let (l, cut) = wrap(&c, 10., max, |a, b| (b - a) as f32);
        (l.into_iter().map(|(a, b)| c[a..b].iter().collect()).collect(), cut)
    }

    #[test]
    fn the_name_breaks_between_words() {
        assert_eq!(lines("Cuaderno de Marta", 3), (vec!["Cuaderno".into(), "de Marta".into()], false), "words stay whole");
        assert_eq!(lines("  Mi   casa ", 3).0, ["Mi   casa"]);
        assert_eq!(lines("", 3).0.len(), 0);
        let (l, cut) = lines("uno dos tres cuatro cinco seis siete ocho nueve", 3);
        assert_eq!((l.len(), cut), (3, true));
        // Only a word that fits in no line is cut.
        assert_eq!(lines("electroencefalografista", 3).0, ["electroenc", "efalografi", "sta"]);
    }

    #[test]
    fn copies_are_dated_by_how_often_they_are_made() {
        assert_eq!(copy_dates(360), ["Ayer, 21:00", "Hoy, 3:00", "Hoy, 9:00"]);
        assert_eq!(copy_dates(1440), ["Anteayer", "Ayer", "Hoy"]);
        assert_eq!(copy_dates(10_080), ["Hace 2 semanas", "Hace 1 semana", "Hoy"]);
        assert_eq!(copy_dates(5), ["Hoy, 8:50", "Hoy, 8:55", "Hoy, 9:00"]);
        assert_eq!(copy_dates(3 * 1440), ["Hace 6 días", "Hace 3 días", "Hoy"]);
    }

    #[test]
    fn the_cover_outline_is_a_closed_path() {
        for inset in [0., 1.] {
            let p = cover_path(inset);
            assert!(p.starts_with('M') && p.ends_with('Z') && p.matches('A').count() == 4, "{p}");
        }
        assert_eq!((n(1.50), n(-0.001), n(12.)), ("1.5".into(), "0".into(), "12".into()));
    }
}
