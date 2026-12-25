//! Rotated canvas nodes on screen. GPUI 0.3.0 cannot turn text or pictures: glyphs and images
//! are painted axis-aligned (`Window::paint_glyph` and `paint_image` take no transform; only
//! monochrome SVG sprites do, through `paint_svg`'s `TransformationMatrix`, and those cannot hold
//! text, colour pictures or the app's fonts). So the content of a turned node (its text, the box
//! of a to-do block, its picture) is drawn turned with resvg/tiny-skia, the same renderer as the
//! PNG export, into a transparent picture of the node's on-screen box, at the screen's own pixel
//! density, and that picture is painted where the node is. The outline and fill stay GPUI paths.
//!
//! - Text is laid out by GPUI's text system (same lines as an unturned node) and drawn with Inter,
//!   the app's font, so turning a node does not change its look.
//! - Pictures are cached by everything that changes them (content, size, zoom step, theme
//!   colours, pixel density). The zoom is rounded up to steps of 2^(1/8), so a zoom gesture
//!   reuses pictures a little larger than needed (always sharp) instead of drawing each frame.
//! - A node larger than the screen at a deep zoom is drawn only where the view shows it, in
//!   tiles, so the picture never grows beyond a few megapixels.
//! - Unused pictures leave the cache after a while and are dropped from GPUI's atlas.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};

use folio_core::canvas::Rect;
use gpui::{RenderImage, Window};
use resvg::{tiny_skia, usvg};

/// Inter, the app's font (SIL OFL 1.1), for text drawn turned.
const INTER: &[u8] = include_bytes!("../../ui/assets/fonts/InterVariable.ttf");
/// The serif of titles (SIL OFL 1.1), for the notebook of the first use (`onb_scene/notebook.rs`).
const SERIF: &[u8] = include_bytes!("../../ui/assets/fonts/SourceSerif4Variable-Roman.ttf");
/// Inter's ascent and descent as a share of the font size (hhea: 1984 / 494 of 2048 units).
const ASCENT: f64 = 0.96875;
const DESCENT: f64 = 0.241_210_937_5;
/// Largest picture side, device pixels, before the node is cropped to the view.
const MAX_SIDE: f64 = 2048.;
/// Pictures kept, and frames a picture survives unused.
const MAX_ENTRIES: usize = 96;
const MAX_IDLE_FRAMES: u64 = 240;
/// Largest side of a picture node's image once decoded for turning.
const MAX_SOURCE: u32 = 2048;

/// The fonts resvg uses: Inter first, then the system's (other scripts, emoji).
pub(crate) fn fontdb() -> Arc<usvg::fontdb::Database> {
    static DB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_font_data(INTER.to_vec());
        db.load_font_data(SERIF.to_vec());
        db.load_system_fonts();
        let inter = db.faces().find(|f| f.families.iter().any(|(n, _)| n.starts_with("Inter"))).and_then(|f| f.families.first().map(|(n, _)| n.clone()));
        if let Some(name) = inter {
            db.set_sans_serif_family(name);
        }
        Arc::new(db)
    })
    .clone()
}

/// Load the fonts on a background thread (the first turned node then does not wait for them).
pub fn warm_up() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        crate::threads::Builder::new().name("canvas-fonts".into()).spawn(|| drop(fontdb())).ok();
    });
}

/// An sRGB colour with alpha, 0..=1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba(pub f32, pub f32, pub f32, pub f32);

impl Rgba {
    pub fn of(c: gpui::Hsla) -> Self {
        let r: gpui::Rgba = c.into();
        Self(r.r, r.g, r.b, r.a)
    }
    fn hex(self) -> String {
        let c = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
        format!("#{:02X}{:02X}{:02X}", c(self.0), c(self.1), c(self.2))
    }
    fn hash<H: Hasher>(&self, h: &mut H) {
        for v in [self.0, self.1, self.2, self.3] {
            ((v * 1000.).round() as i32).hash(h);
        }
    }
}

/// The check box of a to-do block, in the node's own frame (canvas units).
#[derive(Clone, Debug, PartialEq)]
pub struct CheckBox {
    pub rect: Rect,
    pub checked: bool,
    pub border: Rgba,
    pub fill: Rgba,
    pub mark: Rgba,
}

/// Text inside a node, already broken into lines (canvas units, the node's own frame).
#[derive(Clone, Debug, PartialEq)]
pub struct TextBlock {
    pub lines: Vec<String>,
    /// Left edge and width of the lines' box.
    pub x: f64,
    pub width: f64,
    /// Top of the first line.
    pub top: f64,
    /// Lines below this are not drawn (the node's bottom, inside the padding).
    pub bottom: f64,
    pub font: f64,
    pub line: f64,
    pub center: bool,
    pub color: Rgba,
    pub struck: bool,
}

/// What to draw turned.
#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    /// Node size, canvas units.
    pub w: f64,
    pub h: f64,
    /// Radians (the node's).
    pub rotation: f64,
    pub text: Option<TextBlock>,
    pub check: Option<CheckBox>,
    /// A picture node: its decoded image, drawn to cover the box with rounded corners.
    pub image: Option<Arc<RenderImage>>,
    pub corner: f64,
}

impl Content {
    fn key(&self, zoom: f64, crop: Option<Rect>) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let f = |v: f64, h: &mut std::collections::hash_map::DefaultHasher| ((v * 64.).round() as i64).hash(h);
        f(self.w, &mut h);
        f(self.h, &mut h);
        f(self.rotation * 1000., &mut h);
        f(zoom * 1000., &mut h);
        f(self.corner, &mut h);
        if let Some(t) = &self.text {
            t.lines.hash(&mut h);
            for v in [t.x, t.width, t.top, t.bottom, t.font, t.line] {
                f(v, &mut h);
            }
            t.center.hash(&mut h);
            t.struck.hash(&mut h);
            t.color.hash(&mut h);
        }
        if let Some(c) = &self.check {
            for v in [c.rect.x, c.rect.y, c.rect.w, c.rect.h] {
                f(v, &mut h);
            }
            c.checked.hash(&mut h);
            c.border.hash(&mut h);
            c.fill.hash(&mut h);
            c.mark.hash(&mut h);
        }
        if let Some(i) = &self.image {
            (Arc::as_ptr(i) as usize).hash(&mut h);
        }
        if let Some(c) = crop {
            for v in [c.x, c.y, c.w, c.h] {
                f(v, &mut h);
            }
        }
        h.finish()
    }

    /// Box around the turned node, relative to its centre (canvas units).
    pub fn local_aabb(&self) -> Rect {
        let (s, c) = self.rotation.sin_cos();
        let (hw, hh) = (self.w / 2., self.h / 2.);
        let ex = (hw * c).abs() + (hh * s).abs();
        let ey = (hw * s).abs() + (hh * c).abs();
        Rect::new(-ex, -ey, 2. * ex, 2. * ey)
    }
}

/// The zoom a picture is drawn at: `zoom` rounded up to a step of 2^(1/8).
pub fn zoom_step(zoom: f64) -> f64 {
    let z = zoom.max(0.01);
    2f64.powf((z.log2() * 8.).ceil() / 8.)
}

/// The part of the node's box (relative to its centre) a picture covers: all of it, or, when that
/// would be too large, the tiles of it the view shows (`view`: also relative to the centre).
pub fn crop_for(aabb: &Rect, view: &Rect, px_per_unit: f64) -> Option<Rect> {
    if aabb.w * px_per_unit <= MAX_SIDE && aabb.h * px_per_unit <= MAX_SIDE {
        return None;
    }
    let tile = 256. / px_per_unit;
    let x0 = (view.x.max(aabb.x) / tile).floor() * tile;
    let y0 = (view.y.max(aabb.y) / tile).floor() * tile;
    let x1 = (view.right().min(aabb.right()) / tile).ceil() * tile;
    let y1 = (view.bottom().min(aabb.bottom()) / tile).ceil() * tile;
    Some(Rect::new(x0, y0, (x1 - x0).max(0.), (y1 - y0).max(0.)))
}

struct Entry {
    image: Arc<RenderImage>,
    /// What part of the node's box the picture covers (relative to its centre).
    covers: Rect,
    used: u64,
}

/// Pictures of turned nodes for one canvas view.
#[derive(Default)]
pub struct RasterCache {
    map: HashMap<u64, Entry>,
    sources: HashMap<usize, (Arc<RenderImage>, Arc<tiny_skia::Pixmap>)>,
    frame: u64,
    dropped: Vec<Arc<RenderImage>>,
}

impl RasterCache {
    /// A new frame starts: forget pictures nobody painted for a while (GPUI's atlas lets them go
    /// at the next [`RasterCache::drop_unused`]).
    pub fn begin_frame(&mut self) {
        self.frame += 1;
        let frame = self.frame;
        let mut stale: Vec<u64> = self.map.iter().filter(|(_, e)| frame - e.used > MAX_IDLE_FRAMES).map(|(k, _)| *k).collect();
        if self.map.len() > MAX_ENTRIES {
            let mut by_age: Vec<(u64, u64)> = self.map.iter().map(|(k, e)| (e.used, *k)).collect();
            by_age.sort();
            stale.extend(by_age.into_iter().take(self.map.len() - MAX_ENTRIES).map(|(_, k)| k));
        }
        for k in stale {
            if let Some(e) = self.map.remove(&k) {
                self.dropped.push(e.image);
            }
        }
        if self.sources.len() > 16 {
            self.sources.clear();
        }
    }

    /// Hand GPUI the pictures this cache let go.
    pub fn drop_unused(&mut self, window: &mut Window) {
        for img in self.dropped.drain(..) {
            let _ = window.drop_image(img);
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// The picture of `content` at `zoom` (screen pixels per canvas unit) and pixel density `dpr`,
    /// and the part of the node's box (relative to its centre, canvas units) it covers. `view`:
    /// the visible canvas, relative to the node's centre.
    pub fn get(&mut self, content: &Content, zoom: f64, dpr: f64, view: &Rect) -> Option<(Arc<RenderImage>, Rect)> {
        let step = zoom_step(zoom);
        let ppu = step * dpr;
        let aabb = content.local_aabb();
        let crop = crop_for(&aabb, view, ppu);
        if crop.is_some_and(|c| c.w <= 0. || c.h <= 0.) {
            return None;
        }
        let key = content.key(ppu, crop);
        let frame = self.frame;
        if let Some(e) = self.map.get_mut(&key) {
            e.used = frame;
            return Some((e.image.clone(), e.covers));
        }
        let source = content.image.as_ref().and_then(|i| self.source(i));
        let covers = crop.unwrap_or(aabb);
        let image = Arc::new(render(content, covers, ppu, source.as_deref())?);
        self.map.insert(key, Entry { image: image.clone(), covers, used: frame });
        Some((image, covers))
    }

    /// A picture node's image as a tiny-skia pixmap (premultiplied RGBA), at most `MAX_SOURCE` wide.
    fn source(&mut self, img: &Arc<RenderImage>) -> Option<Arc<tiny_skia::Pixmap>> {
        let k = Arc::as_ptr(img) as usize;
        if let Some((_, p)) = self.sources.get(&k) {
            return Some(p.clone());
        }
        let p = Arc::new(to_pixmap(img)?);
        self.sources.insert(k, (img.clone(), p.clone()));
        Some(p)
    }
}

/// GPUI's decoded picture (straight BGRA) as a premultiplied RGBA pixmap, shrunk to `MAX_SOURCE`.
fn to_pixmap(img: &RenderImage) -> Option<tiny_skia::Pixmap> {
    let size = img.size(0);
    let (w, h) = (size.width.0.max(0) as u32, size.height.0.max(0) as u32);
    let bytes = img.as_bytes(0)?;
    if w == 0 || h == 0 || bytes.len() < (w * h * 4) as usize {
        return None;
    }
    let mut full = tiny_skia::Pixmap::new(w, h)?;
    for (dst, src) in full.pixels_mut().iter_mut().zip(bytes.chunks_exact(4)) {
        *dst = tiny_skia::ColorU8::from_rgba(src[2], src[1], src[0], src[3]).premultiply();
    }
    let k = (MAX_SOURCE as f32 / w.max(h) as f32).min(1.);
    if k >= 1. {
        return Some(full);
    }
    let (sw, sh) = (((w as f32) * k).round().max(1.) as u32, ((h as f32) * k).round().max(1.) as u32);
    let mut small = tiny_skia::Pixmap::new(sw, sh)?;
    let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };
    small.draw_pixmap(0, 0, full.as_ref(), &paint, tiny_skia::Transform::from_scale(k, k), None);
    Some(small)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The SVG of a node's text and check box, in the node's own frame (pure, tested).
pub fn content_svg(c: &Content) -> Option<String> {
    use std::fmt::Write;
    let mut body = String::new();
    if let Some(b) = &c.check {
        let r = &b.rect;
        let rad = (r.w * 0.22).max(2.);
        if b.checked {
            let _ = write!(body, r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{rad}" fill="{}" fill-opacity="{}"/>"#, r.x, r.y, r.w, r.h, b.fill.hex(), b.fill.3);
            let (x, y, w, h) = (r.x, r.y, r.w, r.h);
            let _ = write!(
                body,
                r#"<path d="M {} {} L {} {} L {} {}" fill="none" stroke="{}" stroke-opacity="{}" stroke-width="{}" stroke-linecap="round" stroke-linejoin="round"/>"#,
                x + w * 0.24,
                y + h * 0.52,
                x + w * 0.43,
                y + h * 0.72,
                x + w * 0.77,
                y + h * 0.3,
                b.mark.hex(),
                b.mark.3,
                w * 0.12
            );
        } else {
            let _ = write!(body, r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{rad}" fill="none" stroke="{}" stroke-opacity="{}" stroke-width="1.5"/>"#, r.x + 0.75, r.y + 0.75, r.w - 1.5, r.h - 1.5, b.border.hex(), b.border.3);
        }
    }
    if let Some(t) = &c.text {
        let baseline0 = t.top + (t.line - t.font * (ASCENT + DESCENT)) / 2. + t.font * ASCENT;
        let (x, anchor) = if t.center { (t.x + t.width / 2., "middle") } else { (t.x, "start") };
        let mut spans = String::new();
        for (i, l) in t.lines.iter().enumerate() {
            let top = t.top + i as f64 * t.line;
            if top + t.line * 0.5 > t.bottom && i > 0 {
                break;
            }
            if l.trim().is_empty() {
                continue;
            }
            let _ = write!(spans, r#"<tspan x="{x}" y="{}">{}</tspan>"#, baseline0 + i as f64 * t.line, esc(l.trim_end()));
        }
        if !spans.is_empty() {
            let deco = if t.struck { r#" text-decoration="line-through""# } else { "" };
            let _ = write!(
                body,
                r#"<text xml:space="preserve" font-family="Inter, sans-serif" font-size="{}" text-anchor="{anchor}" fill="{}" fill-opacity="{}"{deco}>{spans}</text>"#,
                t.font,
                t.color.hex(),
                t.color.3
            );
        }
    }
    if body.is_empty() {
        return None;
    }
    let (w, h) = (c.w.max(1.), c.h.max(1.));
    // A clip keeps text inside the node, as on an unturned one.
    Some(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><clipPath id="c"><rect x="2" y="2" width="{}" height="{}"/></clipPath><g clip-path="url(#c)">{body}</g></svg>"#,
        (w - 4.).max(0.),
        (h - 4.).max(0.)
    ))
}

/// A rounded rectangle path.
fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.).min(h / 2.).max(0.);
    let mut pb = tiny_skia::PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

/// Draw `c` turned into a transparent picture covering `covers` (relative to the node's centre)
/// at `ppu` device pixels per canvas unit.
fn render(c: &Content, covers: Rect, ppu: f64, source: Option<&tiny_skia::Pixmap>) -> Option<RenderImage> {
    let pw = (covers.w * ppu - 1e-6).ceil().clamp(1., 8192.) as u32;
    let ph = (covers.h * ppu - 1e-6).ceil().clamp(1., 8192.) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(pw, ph)?;
    // Node frame (top-left origin) -> picture pixels.
    let t = tiny_skia::Transform::from_scale(ppu as f32, ppu as f32)
        .pre_translate(-covers.x as f32, -covers.y as f32)
        .pre_rotate(c.rotation.to_degrees() as f32)
        .pre_translate(-(c.w / 2.) as f32, -(c.h / 2.) as f32);
    if let Some(src) = source {
        let (w, h) = (c.w as f32, c.h as f32);
        let (iw, ih) = (src.width() as f32, src.height() as f32);
        // Cover the box, keeping the picture's proportions.
        let k = (w / iw).max(h / ih);
        let (dw, dh) = (iw * k, ih * k);
        let place = tiny_skia::Transform::from_translate((w - dw) / 2., (h - dh) / 2.).pre_scale(k, k);
        let mut mask = tiny_skia::Mask::new(pw, ph)?;
        if let Some(path) = rounded(0., 0., w, h, c.corner as f32) {
            mask.fill_path(&path, tiny_skia::FillRule::Winding, true, t);
        }
        let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };
        pixmap.draw_pixmap(0, 0, src.as_ref(), &paint, t.pre_concat(place), Some(&mask));
    }
    if let Some(svg) = content_svg(c) {
        let opt = usvg::Options { fontdb: fontdb(), ..Default::default() };
        let tree = usvg::Tree::from_str(&svg, &opt).ok()?;
        resvg::render(&tree, t, &mut pixmap.as_mut());
    }
    let mut buf = image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(pw, ph, pixmap.take())?;
    for px in buf.chunks_exact_mut(4) {
        gpui::swap_rgba_pa_to_bgra(px);
    }
    Some(RenderImage::new(smallvec::SmallVec::from_elem(image::Frame::new(buf), 1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_content(rotation: f64) -> Content {
        Content {
            w: 200.,
            h: 120.,
            rotation,
            text: Some(TextBlock {
                lines: vec!["Hola <mundo>".into(), "segunda".into()],
                x: 10.,
                width: 180.,
                top: 10.,
                bottom: 110.,
                font: 14.,
                line: 19.,
                center: false,
                color: Rgba(0.1, 0.1, 0.1, 1.),
                struck: false,
            }),
            check: None,
            image: None,
            corner: 8.,
        }
    }

    #[test]
    fn zoom_steps_round_up() {
        assert_eq!(zoom_step(1.), 1.);
        let z = zoom_step(1.05);
        assert!(z >= 1.05 && z < 1.1);
        assert!(zoom_step(0.33) >= 0.33);
    }

    #[test]
    fn svg_has_escaped_lines_and_a_box() {
        let mut c = text_content(0.5);
        c.check = Some(CheckBox { rect: Rect::new(10., 10., 16., 16.), checked: true, border: Rgba(0., 0., 0., 1.), fill: Rgba(0., 0.5, 0., 1.), mark: Rgba(1., 1., 1., 1.) });
        let s = content_svg(&c).unwrap();
        assert!(s.contains("Hola &lt;mundo&gt;"));
        assert!(s.contains("segunda"));
        assert!(s.contains("<path"), "a ticked box has its mark");
        c.text = None;
        c.check = None;
        assert!(content_svg(&c).is_none());
    }

    #[test]
    fn turned_text_is_drawn_turned() {
        // Quarter turn: the picture is taller than wide and has ink in it.
        let c = text_content(std::f64::consts::FRAC_PI_2);
        let aabb = c.local_aabb();
        assert!((aabb.w - 120.).abs() < 1e-6 && (aabb.h - 200.).abs() < 1e-6);
        let img = render(&c, aabb, 1., None).unwrap();
        let s = img.size(0);
        assert_eq!((s.width.0, s.height.0), (120, 200));
        let ink = img.as_bytes(0).unwrap().chunks_exact(4).filter(|p| p[3] > 0).count();
        assert!(ink > 50, "text was drawn ({ink} pixels)");
        // Turned a quarter clockwise, the first line runs down the right-hand side.
        let bytes = img.as_bytes(0).unwrap();
        let col_ink = |x0: usize, x1: usize| (0..200).flat_map(|y| (x0..x1).map(move |x| (y, x))).filter(|(y, x)| bytes[(y * 120 + x) * 4 + 3] > 0).count();
        assert!(col_ink(60, 120) > col_ink(0, 60), "the text sits where the node's top went");
    }

    #[test]
    fn cache_reuses_and_lets_go() {
        let mut cache = RasterCache::default();
        let c = text_content(0.3);
        let view = Rect::new(-1000., -1000., 2000., 2000.);
        let (a, _) = cache.get(&c, 1.02, 1., &view).unwrap();
        let (b, _) = cache.get(&c, 1.06, 1., &view).unwrap();
        assert!(Arc::ptr_eq(&a, &b), "a small zoom change reuses the picture");
        assert_eq!(cache.len(), 1);
        for _ in 0..(MAX_IDLE_FRAMES + 2) {
            cache.begin_frame();
        }
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.dropped.len(), 1);
    }

    #[test]
    fn huge_nodes_are_cropped_to_the_view() {
        let aabb = Rect::new(-2000., -2000., 4000., 4000.);
        assert!(crop_for(&Rect::new(-100., -50., 200., 100.), &aabb, 1.).is_none());
        let crop = crop_for(&aabb, &Rect::new(-100., -100., 300., 200.), 2.).unwrap();
        assert!(crop.w * 2. <= 1024. && crop.contains((0., 0.)));
    }
}
