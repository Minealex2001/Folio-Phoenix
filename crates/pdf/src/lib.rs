//! A PDF, read: pages as pictures, text with its place, and the marks and notes left on it.
//!
//! Everything here may take a while and a damaged file may break it, so it is run off the interface's thread and a panic
//! inside comes out as [`Problem::Damaged`]. Lengths are in points, from the top left corner of the page as it is seen.

mod marks;
mod text;

use std::panic::{AssertUnwindSafe, catch_unwind};

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

pub use marks::{Mark, MarkKind, as_is, written};
pub use text::{PageText, fold};

/// The longest side of a picture, in pixels.
const MAX_SIDE: f32 = 6000.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// It asks for a password.
    Locked,
    Damaged,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Problem::Locked => "the PDF has a password",
            Problem::Damaged => "the PDF cannot be read",
        })
    }
}

impl std::error::Error for Problem {}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Four bytes a pixel: blue, green, red and alpha.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

pub struct Doc {
    pdf: Pdf,
    /// Size of each page, turned as it is seen.
    sizes: Vec<(f32, f32)>,
}

/// Whatever breaks inside is the file's fault.
fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, Problem> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|_| Problem::Damaged)
}

impl Doc {
    pub fn open(bytes: Vec<u8>) -> Result<Self, Problem> {
        let pdf = guarded(|| Pdf::new(bytes))?.map_err(|e| match e {
            LoadPdfError::Decryption(_) => Problem::Locked,
            LoadPdfError::Invalid => Problem::Damaged,
        })?;
        let sizes: Vec<_> = guarded(|| pdf.pages().iter().map(|p| p.render_dimensions()).collect())?;
        if sizes.is_empty() {
            return Err(Problem::Damaged);
        }
        Ok(Self { pdf, sizes })
    }

    pub fn len(&self) -> usize {
        self.sizes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sizes.is_empty()
    }

    /// Width and height of page `i` (from 0).
    pub fn size(&self, i: usize) -> (f32, f32) {
        self.sizes.get(i).copied().unwrap_or((595., 842.))
    }

    /// Page `i`, `scale` pixels a point.
    pub fn draw(&self, i: usize, scale: f32) -> Result<Picture, Problem> {
        let (w, h) = self.size(i);
        let scale = scale.min(MAX_SIDE / w.max(h).max(1.)).max(0.01);
        let map = guarded(|| {
            let page = self.pdf.pages().get(i)?;
            let look = PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE };
            Some(hayro::render(page, &RenderCache::new(), &InterpreterSettings::default(), &RenderSettings::default(), &look))
        })?
        .ok_or(Problem::Damaged)?;
        let (width, height) = (u32::from(map.width()), u32::from(map.height()));
        // (opaque: nothing to undo of the alpha)
        let mut bgra = map.data_as_u8_slice().to_vec();
        bgra.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        Ok(Picture { width, height, bgra })
    }

    /// The text of page `i`, letter by letter.
    pub fn text(&self, i: usize) -> PageText {
        guarded(|| self.pdf.pages().get(i).map(|p| text::read(p))).ok().flatten().unwrap_or_default()
    }

    /// The highlights and notes of the whole document, in reading order.
    pub fn marks(&self) -> Vec<Mark> {
        (0..self.len())
            .flat_map(|i| guarded(|| self.pdf.pages().get(i).map(|p| marks::read(p, i, &self.text(i)))).ok().flatten().unwrap_or_default())
            .collect()
    }
}

#[cfg(test)]
mod tests;
