//! The text of a page and where each letter is.

use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::hayro_syntax::page::Page;
use hayro::hayro_interpret::{BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache, InterpreterSettings, RenderContent, SoftMask, TransformExt, interpret_page};
use hayro::kurbo::{Affine, BezPath, Point};

use crate::Rect;

#[derive(Clone, Debug, Default)]
pub struct PageText {
    /// Letters, with the spaces and line ends that a PDF does not write (those have no size).
    letters: Vec<(char, Rect)>,
    /// The same ones, to be searched.
    folded: Vec<char>,
}

/// Lower case and without accents: what is searched and where it is searched.
pub fn fold(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        c if c.is_whitespace() => ' ',
        c => c,
    }
}

impl PageText {
    fn new(letters: Vec<(char, Rect)>) -> Self {
        let folded = letters.iter().map(|(c, _)| fold(*c)).collect();
        Self { letters, folded }
    }

    pub fn is_empty(&self) -> bool {
        self.letters.is_empty()
    }

    pub fn plain(&self) -> String {
        self.letters.iter().map(|(c, _)| c).collect()
    }

    /// The text as it reads: lines joined, words cut at the end of a line put back together, and a new paragraph where
    /// there is a gap or the size of the letters changes.
    pub fn paragraphs(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut before: Option<Rect> = None;
        for line in self.letters.split(|(c, _)| *c == '\n') {
            let Some(at) = line.iter().map(|(_, r)| *r).find(|r| r.w > 0.) else { continue };
            let text: String = line.iter().map(|(c, _)| c).collect();
            let text = text.trim();
            let goes_on = before.is_some_and(|b| (at.h - b.h).abs() < b.h * 0.15 && (b.y - at.y).abs() < b.h * 1.7 && at.y > b.y - b.h * 0.5);
            before = Some(at);
            match out.last_mut().filter(|_| goes_on) {
                Some(p) if p.ends_with('-') && text.starts_with(char::is_lowercase) => {
                    p.pop();
                    p.push_str(text);
                }
                Some(p) => {
                    p.push(' ');
                    p.push_str(text);
                }
                None => out.push(text.into()),
            }
        }
        out.retain(|p| !p.is_empty());
        out
    }

    /// Where `what` is: each time, a box for every line it takes.
    pub fn find(&self, what: &str) -> Vec<Vec<Rect>> {
        let what: Vec<char> = what.trim().chars().map(fold).collect();
        if what.is_empty() || self.folded.len() < what.len() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut i = 0;
        while i + what.len() <= self.folded.len() {
            if self.folded[i..i + what.len()] == what[..] {
                out.push(lines(&self.letters[i..i + what.len()]));
                i += what.len();
            } else {
                i += 1;
            }
        }
        out
    }

    /// What goes from one point of the page to another, as a mouse selects it, and a box for each line.
    pub fn between(&self, a: (f32, f32), b: (f32, f32)) -> (String, Vec<Rect>) {
        let (Some(a), Some(b)) = (self.nearest(a), self.nearest(b)) else { return Default::default() };
        let part = &self.letters[a.min(b)..=a.max(b)];
        (part.iter().map(|(c, _)| c).collect(), lines(part))
    }

    /// The letter closest to a point; one of the same line before any other.
    fn nearest(&self, (x, y): (f32, f32)) -> Option<usize> {
        let far = |r: &Rect| {
            let out = |v: f32, from: f32, size: f32| (from - v).max(v - from - size).max(0.);
            out(y, r.y, r.h) * 20. + (x - r.x - r.w / 2.).abs()
        };
        self.letters.iter().enumerate().filter(|(_, (_, r))| r.w > 0.).min_by(|(_, (_, a)), (_, (_, b))| far(a).total_cmp(&far(b))).map(|(i, _)| i)
    }

    /// What is written inside these boxes.
    pub fn inside(&self, boxes: &[Rect]) -> String {
        let hit = |r: &Rect| {
            let (x, y) = (r.x + r.w / 2., r.y + r.h / 2.);
            r.w > 0. && boxes.iter().any(|b| x >= b.x && x <= b.x + b.w && y >= b.y && y <= b.y + b.h)
        };
        let mut out = String::new();
        let mut gap = false;
        for (c, r) in &self.letters {
            if c.is_whitespace() {
                gap = true;
            } else if hit(r) {
                if gap && !out.is_empty() {
                    out.push(' ');
                }
                gap = false;
                out.push(*c);
            } else {
                gap = true;
            }
        }
        out
    }
}

/// One box for each line.
fn lines(letters: &[(char, Rect)]) -> Vec<Rect> {
    let mut out: Vec<Rect> = Vec::new();
    for (_, r) in letters.iter().filter(|(_, r)| r.w > 0.) {
        match out.last_mut() {
            Some(l) if (l.y - r.y).abs() < r.h / 2. && r.x >= l.x => l.w = (r.x + r.w - l.x).max(l.w),
            _ => out.push(*r),
        }
    }
    out
}

pub(crate) fn read(page: &Page<'_>) -> PageText {
    let (w, h) = page.render_dimensions();
    let settings = InterpreterSettings { render_content: RenderContent::PAGE, ..Default::default() };
    let cache = InterpreterCache::new();
    let mut state = Context::new(page.initial_transform(true).to_kurbo(), hayro::kurbo::Rect::new(0., 0., w.into(), h.into()), &cache, page.xref(), settings);
    let mut pen = Pen::default();
    interpret_page(page, &mut state, &mut pen);
    PageText::new(pen.letters)
}

/// Writes down the letters instead of painting them.
#[derive(Default)]
struct Pen {
    letters: Vec<(char, Rect)>,
    /// Where the next letter of the line would start, and how big the last one was.
    next: Option<(Point, f32)>,
}

impl Pen {
    fn put(&mut self, glyph: &Glyph<'_>, at: Affine) {
        let Some(text) = glyph.as_unicode() else { return };
        // A glyph is a thousandth of its size.
        let wide = match glyph {
            Glyph::Outline(g) => g.advance_width(),
            Glyph::Type3(g) => g.advance_width(),
        }
        .unwrap_or(500.) as f64;
        let (from, to) = (at * Point::ZERO, at * Point::new(wide, 0.));
        let tall = ((at * Point::new(0., 1000.)) - from).hypot();
        let em = tall as f32;
        if em <= 0. {
            return;
        }
        if let Some((next, _)) = self.next {
            let (dx, dy) = ((from.x - next.x) as f32, (from.y - next.y) as f32);
            if dy.abs() > em * 0.5 || dx < -em * 2. {
                self.letters.push(('\n', Rect::default()));
            } else if dx > em * 0.2 && self.letters.last().is_some_and(|(c, _)| !c.is_whitespace()) {
                self.letters.push((' ', Rect::default()));
            }
        }
        let all = [from, to, at * Point::new(0., 800.), at * Point::new(wide, 800.), at * Point::new(0., -200.), at * Point::new(wide, -200.)];
        let (x0, x1) = all.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.x), b.max(p.x)));
        let (y0, y1) = all.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
        let r = Rect { x: x0 as f32, y: y0 as f32, w: (x1 - x0) as f32, h: (y1 - y0) as f32 };
        let mut push = |c: char| self.letters.push((if c.is_whitespace() { ' ' } else { c }, r));
        match text {
            BfString::Char(c) => push(c),
            BfString::String(s) => s.chars().for_each(push),
        }
        self.next = Some((to, em));
    }
}

impl<'a> Device<'a> for Pen {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode, _: bool, _: bool) {}
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        for g in run.glyphs() {
            self.put(g, props.transform * g.transform());
        }
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}
