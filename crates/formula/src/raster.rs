//! SVG to pixels with resvg, at the screen's scale, within a pixel budget.

use folio_i18n::tr;
use std::sync::{Arc, OnceLock};

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{self, ImageHrefResolver, fontdb};

use crate::{Problem, ProblemKind, Rendered};

/// Largest side of a bitmap (device pixels); larger drawings are drawn at a smaller scale.
pub const MAX_BITMAP_SIDE: u32 = 8_192;
/// Largest bitmap (device pixels, 4 bytes each: 128 MB at most).
pub const MAX_BITMAP_PIXELS: u64 = 32 * 1024 * 1024;

const INTER: &[u8] = include_bytes!("../../ui/assets/fonts/InterVariable.ttf");
const INTER_ITALIC: &[u8] = include_bytes!("../../ui/assets/fonts/InterVariable-Italic.ttf");

/// The fonts the labels can use: Folio's Inter first, then the system's (CJK, emoji, ...).
/// Loaded once (the system scan takes tens of milliseconds).
pub(crate) fn fonts() -> Arc<fontdb::Database> {
    static DB: OnceLock<Arc<fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        db.load_font_data(INTER.to_vec());
        db.load_font_data(INTER_ITALIC.to_vec());
        // The name the file gives itself: with «Inter» nothing matched, and without system fonts (the web) there was no text.
        db.set_sans_serif_family("Inter Variable");
        Arc::new(db)
    })
    .clone()
}

/// A drawing in pixels: RGBA, straight (not premultiplied) alpha, row by row.
#[derive(Clone, Debug)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Device pixels per SVG unit actually used (lower than asked when the budget cut it).
    pub scale: f32,
}

impl Bitmap {
    /// The same pixels as BGRA (what GPUI's `RenderImage` takes).
    pub fn to_bgra(&self) -> Vec<u8> {
        let mut out = self.rgba.clone();
        for px in out.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        out
    }

    /// The same picture over an opaque background (copying, the PDF).
    pub fn flatten(&self, bg: crate::Rgba) -> Bitmap {
        let mut rgba = self.rgba.clone();
        for px in rgba.chunks_exact_mut(4) {
            let a = px[3] as u32;
            for (c, b) in px.iter_mut().take(3).zip([bg.r, bg.g, bg.b]) {
                *c = ((*c as u32 * a + b as u32 * (255 - a) + 127) / 255) as u8;
            }
            px[3] = 255;
        }
        Bitmap { width: self.width, height: self.height, rgba, scale: self.scale }
    }

    /// PNG bytes (for copying as an image and for the PDF).
    pub fn to_png(&self) -> Option<Vec<u8>> {
        let mut pm = Pixmap::new(self.width, self.height)?;
        for (dst, src) in pm.pixels_mut().iter_mut().zip(self.rgba.chunks_exact(4)) {
            *dst = resvg::tiny_skia::ColorU8::from_rgba(src[0], src[1], src[2], src[3]).premultiply();
        }
        pm.encode_png().ok()
    }
}

fn options() -> usvg::Options<'static> {
    usvg::Options {
        fontdb: fonts(),
        font_family: "Inter".into(),
        // Only images embedded as data are drawn: never a file or an address named in the source.
        image_href_resolver: ImageHrefResolver { resolve_data: ImageHrefResolver::default_data_resolver(), resolve_string: Box::new(|_, _| None) },
        ..usvg::Options::default()
    }
}

/// Parse an SVG the way [`rasterize`] does (for the PDF export).
pub fn parse_svg(svg: &str) -> Result<usvg::Tree, Problem> {
    usvg::Tree::from_str(svg, &options()).map_err(|e| Problem::new(ProblemKind::Crashed, tr!("editor-formula-err-bad-svg", detail = e.to_string())))
}

/// The scale to use for a `w`×`h` drawing asked at `scale`, within the budget.
pub fn fit_scale(w: f32, h: f32, scale: f32) -> f32 {
    let mut s = scale.clamp(0.05, 16.);
    let side = (w.max(h) * s).ceil();
    if side > MAX_BITMAP_SIDE as f32 {
        s *= MAX_BITMAP_SIDE as f32 / side;
    }
    let area = (w * s).ceil() as f64 * (h * s).ceil() as f64;
    if area > MAX_BITMAP_PIXELS as f64 {
        s *= (MAX_BITMAP_PIXELS as f64 / area).sqrt() as f32;
    }
    s
}

/// Draw `r` at `scale` device pixels per unit (reduced if the bitmap would be too large).
pub fn rasterize(r: &Rendered, scale: f32) -> Result<Bitmap, Problem> {
    let tree = parse_svg(&r.svg)?;
    let size = tree.size();
    let s = fit_scale(size.width(), size.height(), scale);
    let w = (size.width() * s).ceil().max(1.) as u32;
    let h = (size.height() * s).ceil().max(1.) as u32;
    let mut pm = Pixmap::new(w, h).ok_or_else(|| Problem::new(ProblemKind::TooBig, tr!("editor-formula-err-too-big")))?;
    resvg::render(&tree, Transform::from_scale(s, s), &mut pm.as_mut());
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for p in pm.pixels() {
        let c = p.demultiply();
        rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    Ok(Bitmap { width: w, height: h, rgba, scale: s })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_font_is_the_sans_serif() {
        let mut db = fontdb::Database::new();
        db.load_font_data(INTER.to_vec());
        let all = fonts();
        let name = all.family_name(&fontdb::Family::SansSerif);
        assert!(db.faces().any(|f| f.families.iter().any(|(n, _)| n == name)), "{name}");
    }

    #[test]
    fn budget_lowers_the_scale() {
        assert_eq!(fit_scale(100., 50., 2.), 2.);
        let s = fit_scale(20_000., 100., 2.);
        assert!(20_000. * s <= MAX_BITMAP_SIDE as f32 + 1.);
        let s = fit_scale(6_000., 6_000., 2.);
        assert!((6_000. * s).powi(2) <= MAX_BITMAP_PIXELS as f32 * 1.01);
    }

    #[test]
    fn external_images_are_never_loaded() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10"><image width="10" height="10" xlink:href="/etc/hostname"/></svg>"#;
        let r = Rendered { svg: svg.into(), width: 10., height: 10., baseline: None };
        let b = rasterize(&r, 1.).unwrap();
        assert!(b.rgba.chunks(4).all(|p| p[3] == 0));
    }
}
