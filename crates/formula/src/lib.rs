//! Equations (LaTeX maths) and Mermaid diagrams as SVG and bitmaps, drawn natively.
//!
//! - LaTeX: [RaTeX](https://github.com/erweixin/RaTeX) (KaTeX-compatible layout in pure Rust, MIT)
//!   gives a display list; `ratex-svg` turns it into SVG with the KaTeX glyphs as outlines.
//! - Mermaid: [mermaid-rs-renderer](https://github.com/1jehuang/mermaid-rs-renderer) (MIT) parses,
//!   lays out and writes SVG; the colours come from Folio's theme ([`Palette`]).
//! - Both SVGs are rasterized with resvg (the same version GPUI uses) at the screen's scale, so the
//!   result is sharp at any interface scale; the exporters use the SVG itself (HTML) or a bitmap at
//!   print resolution (PDF).
//!
//! Hostile input is bounded: the source size is capped, RaTeX validates the amount of drawing it
//! produces, bitmaps have a pixel budget, and [`guard::run`] runs the work on its own thread with
//! a deadline (a panic or an endless loop there never reaches the caller).
//!
//! No GPUI and no I/O: everything here is pure and unit-tested (see `tests/corpus.rs`).

use folio_i18n::tr;
use std::ops::Range;
use web_time::Duration;

#[cfg_attr(target_arch = "wasm32", allow(dead_code, unused_imports))]
pub mod guard;
mod mermaid;
mod raster;
mod tex;

pub use mermaid::{DIAGRAM_TYPES, diagram_keyword};
pub use raster::{Bitmap, MAX_BITMAP_PIXELS, MAX_BITMAP_SIDE, fit_scale, rasterize};

/// Longest LaTeX source drawn (bytes); longer ones show their source and say why.
pub const MAX_TEX_BYTES: usize = 16 * 1024;
/// Longest Mermaid source drawn (bytes and lines).
pub const MAX_MERMAID_BYTES: usize = 64 * 1024;
pub const MAX_MERMAID_LINES: usize = 2_000;
/// Longest SVG accepted from the renderers (bytes): beyond it the drawing is refused.
pub const MAX_SVG_BYTES: usize = 24 * 1024 * 1024;
/// How long one render may take before it is given up (the thread is abandoned, see `guard`).
pub const DEADLINE: Duration = Duration::from_secs(4);

/// A colour, 8 bits per channel, straight alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Rgba { r, g, b, a }
    }

    /// `#rrggbb` (alpha dropped).
    pub fn hex(&self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// `rgba(r,g,b,a)` for SVG/CSS.
    pub fn css(&self) -> String {
        if self.a == 255 {
            self.hex()
        } else {
            format!("rgba({},{},{},{:.3})", self.r, self.g, self.b, self.a as f32 / 255.)
        }
    }

    /// This colour mixed with `other` (`t` = 0: self, 1: other), opaque.
    pub fn mix(&self, other: Rgba, t: f32) -> Rgba {
        let t = t.clamp(0., 1.);
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Rgba::new(m(self.r, other.r), m(self.g, other.g), m(self.b, other.b), 255)
    }
}

/// The theme colours a drawing uses (from Folio's tokens: dark or light theme, chosen accent).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Palette {
    /// Text and the strokes of the formula.
    pub text: Rgba,
    /// Secondary text, edge lines.
    pub muted: Rgba,
    /// The user's accent colour.
    pub accent: Rgba,
    /// The page background behind the drawing.
    pub background: Rgba,
    /// Node fills (a raised surface).
    pub surface: Rgba,
    /// Borders of nodes and clusters.
    pub border: Rgba,
    pub dark: bool,
}

impl Palette {
    /// Folio's dark theme with the moss accent (for tests and exports without a window).
    pub fn dark_default() -> Self {
        Palette {
            text: Rgba::new(0xE6, 0xE4, 0xDF, 255),
            muted: Rgba::new(0x9A, 0x98, 0x92, 255),
            accent: Rgba::new(0x8F, 0xA8, 0x6E, 255),
            background: Rgba::new(0x16, 0x16, 0x17, 255),
            surface: Rgba::new(0x22, 0x22, 0x24, 255),
            border: Rgba::new(0x3A, 0x3A, 0x3D, 255),
            dark: true,
        }
    }

    /// A light, print-friendly palette (exports to HTML and PDF).
    pub fn light_default() -> Self {
        Palette {
            text: Rgba::new(0x1F, 0x1F, 0x1E, 255),
            muted: Rgba::new(0x5E, 0x5D, 0x59, 255),
            accent: Rgba::new(0x5B, 0x7A, 0x3E, 255),
            background: Rgba::new(0xFF, 0xFF, 0xFF, 255),
            surface: Rgba::new(0xF6, 0xF5, 0xF2, 255),
            border: Rgba::new(0xC9, 0xC7, 0xC0, 255),
            dark: false,
        }
    }
}

/// What to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    /// LaTeX maths; `display`: display style (an equation block), else text style (inline).
    Tex { display: bool },
    Mermaid,
}

/// A drawing as SVG, with its size in SVG units (= logical pixels at scale 1).
#[derive(Clone, Debug, PartialEq)]
pub struct Rendered {
    pub svg: String,
    pub width: f32,
    pub height: f32,
    /// Distance from the top to the baseline (LaTeX only), for aligning with text.
    pub baseline: Option<f32>,
}

/// Why a source could not be drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProblemKind {
    /// Nothing to draw (blank source).
    Empty,
    /// A syntax error in the source.
    Syntax,
    /// Valid for Mermaid/LaTeX in general, but not something Folio can draw (yet).
    Unsupported,
    /// Too long, too large or too much drawing.
    TooBig,
    /// It took too long and was given up.
    TimedOut,
    /// The renderer failed (a bug in it, caught).
    Crashed,
}

/// A problem with a source, in Spanish, with where it is when known.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub kind: ProblemKind,
    /// Explanation for the user (Spanish).
    pub message: String,
    /// Byte range of the source the problem points at (may be empty: a position).
    pub span: Option<Range<usize>>,
    /// 1-based line and column (characters) of `span`'s start.
    pub line_col: Option<(u32, u32)>,
}

impl Problem {
    pub fn new(kind: ProblemKind, message: impl Into<String>) -> Self {
        Problem { kind, message: message.into(), span: None, line_col: None }
    }

    /// Point at byte `at` of `src` (clamped), filling line and column.
    pub fn at(mut self, src: &str, at: usize, len: usize) -> Self {
        let at = floor_char(src, at.min(src.len()));
        let end = floor_char(src, (at + len).min(src.len()));
        self.span = Some(at..end);
        self.line_col = Some(line_col(src, at));
        self
    }

    /// Point at 1-based `line` (and `col`, characters) of `src`.
    pub fn at_line(mut self, src: &str, line: u32, col: Option<u32>) -> Self {
        let line = line.max(1);
        let mut start = 0usize;
        for (i, l) in src.split_inclusive('\n').enumerate() {
            if i + 1 == line as usize {
                let body = l.trim_end_matches(['\n', '\r']);
                let off = match col {
                    Some(c) if c > 1 => body.char_indices().nth(c as usize - 1).map(|(o, _)| o).unwrap_or(body.len()),
                    _ => 0,
                };
                let len = if col.is_some() { body[off..].chars().next().map(char::len_utf8).unwrap_or(0) } else { body.len() };
                self.span = Some(start + off..start + off + len);
                self.line_col = Some((line, col.unwrap_or(1)));
                return self;
            }
            start += l.len();
        }
        self.line_col = Some((line, col.unwrap_or(1)));
        self
    }

    /// One line for the block: what went wrong and where.
    pub fn summary(&self) -> String {
        match self.line_col {
            Some((l, c)) => tr!("editor-formula-err-line-col", message = self.message.as_str(), line = l as i64, col = c as i64),
            None => self.message.clone(),
        }
    }
}

fn floor_char(s: &str, mut i: usize) -> usize {
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// 1-based line and character column of byte `at`.
pub fn line_col(src: &str, at: usize) -> (u32, u32) {
    let at = floor_char(src, at.min(src.len()));
    let before = &src[..at];
    let line = before.matches('\n').count() as u32 + 1;
    let col = before.rsplit('\n').next().map(|l| l.chars().count()).unwrap_or(0) as u32 + 1;
    (line, col)
}

/// The source as typed, without a Markdown fence or `$$` around it (pasted from elsewhere).
pub fn clean_source(lang: Lang, src: &str) -> &str {
    let t = src.trim();
    match lang {
        Lang::Mermaid => {
            if let Some(rest) = t.strip_prefix("```mermaid").or_else(|| t.strip_prefix("~~~mermaid")) {
                let rest = rest.trim_end();
                let rest = rest.strip_suffix("```").or_else(|| rest.strip_suffix("~~~")).unwrap_or(rest);
                return rest.trim_matches(['\n', '\r']);
            }
            src
        }
        Lang::Tex { .. } => src,
    }
}

/// Draw `src` as SVG. `em_px`: the font size of a LaTeX formula (ignored for Mermaid). Runs on the
/// calling thread without a deadline: use [`render`] for anything typed by a user.
pub fn render_svg(lang: Lang, src: &str, em_px: f32, pal: &Palette) -> Result<Rendered, Problem> {
    let out = match lang {
        Lang::Tex { display } => tex::render(src, display, em_px, pal)?,
        Lang::Mermaid => mermaid::render(src, pal)?,
    };
    if out.svg.len() > MAX_SVG_BYTES {
        return Err(Problem::new(ProblemKind::TooBig, tr!("editor-formula-err-too-big")));
    }
    if !(out.width.is_finite() && out.height.is_finite()) || out.width <= 0. || out.height <= 0. {
        return Err(Problem::new(ProblemKind::Empty, tr!("editor-formula-err-nothing")));
    }
    Ok(out)
}

/// [`render_svg`] and, with `scale` (device pixels per SVG unit), its bitmap; on a thread of its own
/// with [`DEADLINE`], so a pathological source never blocks or crashes the caller.
pub fn render(lang: Lang, src: &str, em_px: f32, pal: &Palette, scale: Option<f32>) -> Result<(Rendered, Option<Bitmap>), Problem> {
    #[cfg(target_arch = "wasm32")]
    let what = {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        (src, matches!(lang, Lang::Mermaid)).hash(&mut h);
        h.finish()
    };
    let (src, pal) = (src.to_string(), pal.clone());
    let draw = move || -> Result<(Rendered, Option<Bitmap>), Problem> {
        let r = render_svg(lang, &src, em_px, &pal)?;
        let bmp = match scale {
            Some(s) => Some(rasterize(&r, s)?),
            None => None,
        };
        Ok((r, bmp))
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        // Reading the system's fonts for the first time is not the source's fault: it does not count in its time.
        if scale.is_some() {
            raster::fonts();
        }
        return guard::run(DEADLINE, draw)?;
    }
    #[cfg(target_arch = "wasm32")]
    return guard::run_here(what, draw)?;
}

/// Load the fonts (system fonts, the bundled Inter) and the KaTeX tables ahead of the first
/// drawing, so the first equation on screen does not wait for them. Call from a background thread.
pub fn warm_up() {
    raster::fonts();
    let _ = render_svg(Lang::Tex { display: true }, "x", 16., &Palette::dark_default());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_are_reported_in_lines_and_columns() {
        assert_eq!(line_col("ab\ncd", 4), (2, 2));
        assert_eq!(line_col("áb", 2), (1, 2));
        let p = Problem::new(ProblemKind::Syntax, "x").at_line("uno\ndos tres\n", 2, Some(5));
        assert_eq!(p.span, Some(8..9));
        assert_eq!(p.summary(), "x (línea 2, columna 5)");
    }

    #[test]
    fn fences_are_dropped_from_pasted_mermaid() {
        assert_eq!(clean_source(Lang::Mermaid, "```mermaid\ngraph TD\nA-->B\n```"), "graph TD\nA-->B");
        assert_eq!(clean_source(Lang::Mermaid, "graph TD"), "graph TD");
    }
}
