//! Quill's drawing: the pieces of the mockup's `<symbol id="quill">` (200×200 units) with the frame's
//! transforms and opacities, as one SVG, rasterised with resvg at the real pixel size.
//!
//! Numbers are rounded to a fraction of a device pixel (`Grid`), so the SVG text of two frames that would look
//! the same is the same: the view only repaints (and only rasterises) when the picture really changes.

use resvg::{tiny_skia, usvg};

use super::engine::Frame;

/// The part of the plane drawn around the 200×200 box: the leaf, the pen and the magnifier go beyond it, as
/// in the mockup (`overflow: visible`). In units: left, top, width, height.
pub const VIEW: (f32, f32, f32, f32) = (-15., -50., 275., 275.);

/// The colours of one appearance (the mockup's: Quill looks the same in dark and light, but the line of ink
/// is light on dark and dark on light).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub ink: &'static str,
    pub body: &'static str,
    pub leaf: &'static str,
    pub feather: &'static str,
    pub barb: &'static str,
    pub pad: &'static str,
    pub inkline: &'static str,
}

impl Palette {
    pub fn new(light: bool) -> Self {
        Self { ink: "#1c1c19", body: "#fbf8f5", leaf: "#95a866", feather: "#f3eedf", barb: "#b9b29c", pad: "#d9e3b8", inkline: if light { "#1c1c19" } else { "#cfcdc2" } }
    }
}

/// How finely numbers are written: `u` units per device pixel.
#[derive(Clone, Copy, Debug)]
pub struct Grid {
    /// Translations (units).
    tr: f32,
    /// Angles (degrees) of pieces about 80 units long.
    deg: f32,
    /// Scales of the whole body (100 units).
    sc: f32,
    /// The eyes' squash (12 units).
    eye: f32,
}

impl Grid {
    /// For a mascot of `size` logical px at `dpr` device px per logical px.
    pub fn new(size: f32, dpr: f32) -> Self {
        let u = 200. / (size * dpr).max(1.);
        let tr = 0.3 * u;
        Self { tr, deg: (tr / 80.).to_degrees(), sc: tr / 100., eye: tr / 12. }
    }
}

fn q(v: f32, step: f32) -> String {
    let r = (v / step).round() * step;
    let s = format!("{r:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() { "0".into() } else { s.to_string() }
}

/// Opacity in 1/40 steps; `None` when it rounds to nothing (the piece is left out).
fn op(v: f32) -> Option<String> {
    let v = (v.clamp(0., 1.) * 40.).round() / 40.;
    (v > 0.).then(|| q(v, 0.025))
}

const LINES: [&str; 3] = ["M44 22 L50 40", "M24 40 L38 51", "M14 64 L31 67"];
pub(super) const LEAF: &str = "M116 70 C110 44 128 22 172 12 C170 34 160 56 142 66 L148 74 C140 76 128 78 116 70 Z";
pub(super) const RIB: &str = "M120 68 C130 52 144 38 158 28";
pub(super) const BODY: &str = "M98 52 C126 52 146 68 156 90 C168 114 178 132 176 150 C173 172 148 181 99 181 C52 181 27 172 24 150 C22 128 37 100 52 78 C63 62 78 52 98 52 Z";
pub(super) const BROW: &str = "M79 92 C83 86 91 85 98 89";
/// The second brow, over the right eye (the eyes sit 24 units apart and 8 lower on the right).
pub(super) const BROW_R: &str = "M106 100 C110 94 118 93 125 97";
/// The smile: a small filled half moon under the eyes, tilted like them (not a stroke, so it never reads as a third brow).
pub(super) const MOUTH: &str = "M92 131 C94 141 106 146 113 138 C106 139 98 137 92 131 Z";
pub(super) const HAPPY: &str = "M80 114 Q88 104 96 114 M104 122 Q112 112 120 122";
pub(super) const CLOSED: &str = "M80 112 Q88 118 96 112 M104 120 Q112 126 120 120";
const INKLINE: &str = "M140 194 q5 -6 10 0 t10 0 t10 0 t10 0";
/// Length of `INKLINE`: four quadratic humps, each ∫√(100 + (24t − 12)²) dt ≈ 12.043.
const INKLINE_LEN: f32 = 48.17;
const FEATHER: &str = "M7 -8 C2 -28 16 -48 40 -58 C44 -40 33 -19 11 -4 Z";
const BARBS: &str = "M14 -16 L22 -20 M18 -26 L28 -31 M23 -36 L33 -42 M14 -16 L11 -24 M19 -27 L16 -36 M25 -38 L23 -47";
const SHAFT: &str = "M6 -6 C15 -22 26 -40 40 -58";

/// A «z» of Georgia bold at `font` px with its baseline at (150, 60), as a path (resvg needs no fonts).
fn z_path(font: f32) -> String {
    let (w, h) = (0.45 * font, 0.48 * font);
    let (x, y) = (150., 60. - h);
    let t = 0.16 * h;
    format!(
        "M{x} {y} H{} V{} L{} {} H{} V{} H{x} V{} L{} {} H{x} Z",
        x + w,
        y + t,
        x + 0.3 * w,
        y + h - t,
        x + w,
        y + h,
        y + h - t,
        x + 0.7 * w,
        y + t
    )
}

/// The SVG of one frame.
pub fn svg(f: &Frame, pal: &Palette, g: &Grid) -> String {
    let (tr, deg, sc) = (|v| q(v, g.tr), |v| q(v, g.deg), |v| q(v, g.sc));
    let Palette { ink, body, leaf, feather, barb, pad, inkline } = *pal;
    let mut s = String::with_capacity(4096);
    let (vx, vy, vw, vh) = VIEW;
    s.push_str(&format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{vw}" height="{vh}" viewBox="{vx} {vy} {vw} {vh}">"#));
    let outline = |w: f32| format!(r#"fill="none" stroke="{ink}" stroke-width="{w}" stroke-linecap="round" stroke-linejoin="round""#);
    // the little lines (outside the body: they do not hop with it)
    for (i, (o, dx, dy)) in f.lines.iter().enumerate() {
        if let Some(o) = op(*o) {
            s.push_str(&format!(
                r#"<path d="{}" fill="none" stroke="{leaf}" stroke-width="7" stroke-linecap="round" opacity="{o}" transform="translate({} {})"/>"#,
                LINES[i],
                tr(*dx),
                tr(*dy)
            ));
        }
    }
    // the body, with everything on it
    s.push_str(&format!(r#"<g transform="translate(0 {}) translate(100 181) rotate({}) scale({} {}) translate(-100 -181)">"#, tr(f.y), deg(f.rot), sc(f.sx), sc(f.sy)));
    s.push_str(&format!(
        r#"<g transform="rotate({} 118 68)"><g transform="translate(118 68) scale(1.3) translate(-118 -68)"><path d="{LEAF}" fill="{leaf}"/><path d="{LEAF}" {}/><path d="{RIB}" fill="none" stroke="{ink}" stroke-width="4" stroke-linecap="round"/></g></g>"#,
        deg(f.leaf),
        outline(7.)
    ));
    s.push_str(&format!(r#"<path d="{BODY}" fill="{body}"/><path d="{BODY}" {}/>"#, outline(7.)));
    s.push_str(&format!(
        r#"<path d="{BROW}" fill="none" stroke="{ink}" stroke-width="4.5" stroke-linecap="round" transform="translate(0 {}) rotate({} 89 89)"/><path d="{BROW_R}" fill="none" stroke="{ink}" stroke-width="4.5" stroke-linecap="round" transform="translate(0 {}) rotate({} 115 97)"/>"#,
        tr(f.brow_y),
        deg(f.brow_r),
        tr(f.brow_y),
        deg(-f.brow_r)
    ));
    if let Some((o, k)) = pop(f.phones) {
        s.push_str(&format!(
            r#"<g opacity="{o}" transform="translate(100 70) scale({}) translate(-100 -70)"><path d="M36 112 C30 22 170 22 164 112" fill="none" stroke="{leaf}" stroke-width="8" stroke-linecap="round"/><rect fill="{ink}" x="24" y="98" width="22" height="34" rx="9"/><rect fill="{pad}" x="30" y="106" width="9" height="18" rx="4"/><rect fill="{ink}" x="154" y="98" width="22" height="34" rx="9"/><rect fill="{pad}" x="161" y="106" width="9" height="18" rx="4"/></g>"#,
            sc(k)
        ));
    }
    s.push_str(&format!(r#"<g transform="translate({} {})">"#, tr(f.gx), tr(f.gy)));
    if let Some(o) = op(f.eyes) {
        let b = q(f.blink, g.eye);
        s.push_str(&format!(
            r#"<g opacity="{o}"><ellipse cx="88" cy="110" rx="6" ry="12" fill="{ink}" transform="translate(88 110) rotate(18) scale(1 {b}) translate(-88 -110)"/><ellipse cx="112" cy="118" rx="6" ry="12" fill="{ink}" transform="translate(112 118) rotate(18) scale(1 {b}) translate(-112 -118)"/></g>"#
        ));
    }
    s.push_str(&format!(r#"<path d="{MOUTH}" fill="{ink}" stroke="{ink}" stroke-width="2" stroke-linejoin="round"/>"#));
    for (v, d) in [(f.happy, HAPPY), (f.closed, CLOSED)] {
        if let Some(o) = op(v) {
            s.push_str(&format!(r#"<path d="{d}" fill="none" stroke="{ink}" stroke-width="4.5" stroke-linecap="round" opacity="{o}"/>"#));
        }
    }
    s.push_str("</g></g>");
    // the quill pen and its line of ink
    if let Some((o, k)) = pop(f.pen) {
        s.push_str(&format!(r#"<g opacity="{o}" transform="translate(170 186) scale({}) translate(-170 -186)">"#, sc(k)));
        let [px, py, rot, drawn] = f.pen_p;
        if f.ink {
            let off = INKLINE_LEN * (1. - drawn.clamp(0., 1.));
            s.push_str(&format!(
                r#"<path d="{INKLINE}" fill="none" stroke="{inkline}" stroke-width="3.5" stroke-linecap="round" stroke-dasharray="{INKLINE_LEN} {INKLINE_LEN}" stroke-dashoffset="{}"/>"#,
                tr(off)
            ));
        }
        s.push_str(&format!(
            r#"<g transform="translate({} {}) rotate({}) scale(1.45)"><path d="{FEATHER}" fill="{feather}"/><path d="{FEATHER}" {}/><path d="{BARBS}" fill="none" stroke="{barb}" stroke-width="2.2" stroke-linecap="round"/><path d="{SHAFT}" fill="none" stroke="{ink}" stroke-width="3" stroke-linecap="round"/><path d="M0 0 L5 -10 L11 -5 Z" fill="{ink}"/></g></g>"#,
            tr(px),
            tr(py),
            deg(rot),
            outline(5.)
        ));
    }
    // the magnifier
    if let Some((o, k)) = pop(f.lupa) {
        let [lx, ly, rot] = f.lupa_p;
        let (lx, ly) = (tr(lx), tr(ly));
        s.push_str(&format!(
            r#"<g opacity="{o}" transform="translate({lx} {ly}) scale({}) translate(-{lx} -{ly})"><g transform="translate({lx} {ly}) rotate({}) scale(1.45)"><path d="M10 10 L24 24" {}/><circle cx="0" cy="0" r="14" fill="white" fill-opacity="0.28"/><circle cx="0" cy="0" r="14" {}/><path d="M-7 -4 A8 8 0 0 1 -2 -8" stroke="white" stroke-width="3" stroke-linecap="round" fill="none"/></g></g>"#,
            sc(k),
            deg(rot),
            outline(8.),
            outline(5.)
        ));
    }
    // «zZ»
    for (i, (o, dx, dy)) in f.zz.iter().enumerate() {
        if let Some(o) = op(*o) {
            s.push_str(&format!(r#"<path d="{}" fill="{leaf}" opacity="{o}" transform="translate({} {})"/>"#, z_path(if i == 0 { 18. } else { 13. }), tr(*dx), tr(*dy)));
        }
    }
    s.push_str("</svg>");
    s
}

/// An accessory popping in: (opacity, scale) or `None` while it is away.
fn pop(v: f32) -> Option<(String, f32)> {
    let k = v.max(0.);
    if k < 0.01 {
        return None;
    }
    Some((op(v * 1.6)?, k))
}

/// Rasterise `svg` (drawn over [`VIEW`]) into a `px`×`px` premultiplied RGBA pixmap.
pub fn pixmap(svg: &str, px: u32) -> Option<tiny_skia::Pixmap> {
    let px = px.clamp(1, 2048);
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(px, px)?;
    let k = px as f32 / VIEW.2;
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut pixmap.as_mut());
    Some(pixmap)
}

/// The picture GPUI paints.
pub fn image(svg: &str, px: u32) -> Option<gpui::RenderImage> {
    let p = pixmap(svg, px)?;
    let (w, h) = (p.width(), p.height());
    let mut buf = image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(w, h, p.take())?;
    for px in buf.chunks_exact_mut(4) {
        gpui::swap_rgba_pa_to_bgra(px);
    }
    Some(gpui::RenderImage::new(smallvec::SmallVec::from_elem(image::Frame::new(buf), 1)))
}

#[cfg(test)]
mod tests {
    use super::super::engine::{Engine, Gesture, Mode};
    use super::*;

    fn frames() -> Vec<Frame> {
        let mut out = Vec::new();
        for mode in [Mode::Idle, Mode::Thinking, Mode::Writing, Mode::Listening, Mode::Sleeping] {
            let mut e = Engine::new(0., 1);
            e.set_mode(mode, 0.);
            e.set_level(0.7);
            let mut t = 0.;
            for i in 0..90 {
                t = i as f64 / 60.;
                e.step(t, 1. / 60., None);
            }
            e.play(Gesture::Happy, t);
            out.push(e.step(t + 0.3, 1. / 60., None));
        }
        out
    }

    #[test]
    fn every_pose_parses_and_draws_something_inside_the_picture() {
        for light in [false, true] {
            for f in frames() {
                let s = svg(&f, &Palette::new(light), &Grid::new(92., 1.5));
                let p = pixmap(&s, 180).expect("draws");
                let alpha: Vec<u8> = p.pixels().iter().map(|c| c.alpha()).collect();
                let covered = alpha.iter().filter(|a| **a > 0).count();
                assert!(covered > 180 * 180 / 8, "drawn: {covered}");
                // nothing touches the edge: the view is big enough for the leaf, the pen and the magnifier
                for i in 0..180 {
                    for (x, y) in [(i, 0), (i, 179), (0, i), (179, i)] {
                        assert_eq!(alpha[y * 180 + x], 0, "cut at ({x},{y}) in {s}");
                    }
                }
            }
        }
    }

    #[test]
    fn rounding_keeps_still_frames_identical() {
        let g = Grid::new(40., 1.);
        let mut e = Engine::new(0., 4);
        e.reduce = true;
        e.set_mode(Mode::Sleeping, 0.); // no blinking: nothing may change
        let a = svg(&e.step(100., 0.016, None), &Palette::new(false), &g);
        let b = svg(&e.step(100.016, 0.016, None), &Palette::new(false), &g);
        assert_eq!(a, b);
        assert_eq!(q(-0.0001, 0.1), "0");
        assert_eq!(q(1.25, 0.5), "1.5");
    }

    /// Pictures of every pose for a look (`FOLIO_MASCOT_PNG_DIR=<carpeta>`; nothing otherwise).
    #[test]
    fn poses_to_png_when_asked() {
        let Some(dir) = std::env::var_os("FOLIO_MASCOT_PNG_DIR") else { return };
        let dir = std::path::PathBuf::from(dir);
        for (i, f) in frames().iter().enumerate() {
            for (light, name) in [(false, "oscuro"), (true, "claro")] {
                for size in [92u32, 40, 20] {
                    let s = svg(f, &Palette::new(light), &Grid::new(size as f32, 2.));
                    let px = (size as f32 * VIEW.2 / 200. * 2.).ceil() as u32;
                    let mut p = pixmap(&s, px).unwrap();
                    // on the app's background, to judge it as it will be seen
                    let mut bg = tiny_skia::Pixmap::new(px, px).unwrap();
                    bg.fill(if light { tiny_skia::Color::from_rgba8(245, 244, 239, 255) } else { tiny_skia::Color::from_rgba8(20, 21, 19, 255) });
                    bg.draw_pixmap(0, 0, p.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None);
                    std::mem::swap(&mut p, &mut bg);
                    p.save_png(dir.join(format!("pose{i}-{name}-{size}.png"))).unwrap();
                }
            }
        }
    }

    /// Not an assertion of speed (machines differ): prints how long a frame takes, for the record.
    #[test]
    fn a_frame_is_cheap() {
        let f = &frames()[2];
        let s = svg(f, &Palette::new(false), &Grid::new(92., 1.5));
        let start = web_time::Instant::now();
        for _ in 0..50 {
            image(&s, 180).expect("image");
        }
        eprintln!("mascota: {:.2} ms por fotograma de 180 px", start.elapsed().as_secs_f64() * 1000. / 50.);
    }
}
