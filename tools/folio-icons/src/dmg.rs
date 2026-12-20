//! The background picture of the macOS disk image (`tools/macos/dmg.sh`), drawn from the approved mockup
//! (`crates/ui/mockup/instalador/index.html`, «Ventana del DMG»): the night landscape, stars and moon, the title,
//! the dashed arrow from Folio to Applications, Quill standing still on the hill with a speech bubble in both
//! languages, and the version line.
//!
//! The window of the disk image is Finder's: only this picture, the icons' positions and the window size are
//! ours, so the picture is the same for everybody (no theme, no language) and Quill is one still frame
//! (`folio_ui::mascot`, resting, no blink). Text uses Folio's own fonts (Source Serif 4 and Inter, from
//! `crates/ui/assets/fonts`) loaded into usvg's font database: nothing from the system's fonts, so the
//! picture is the same on every machine.
//!
//! Output: `background.png` at 660x420 points and `background@2x.png` at 1320x840 (`tools/macos/dmg.sh` joins
//! them into one multi-resolution TIFF with `tiffutil -cathidpicheck`, which Finder reads as a Retina background:
//! https://dmgbuild.readthedocs.io/en/latest/settings/ lists «background» as a path to an image file).

use super::Error;
use folio_ui::mascot::{engine::{Engine, Mode}, render};
use resvg::usvg;
use std::path::Path;
use std::sync::Arc;

/// The window's content size in points; `tools/macos/dmg_settings.py` uses the same numbers.
pub const WIDTH: u32 = 660;
pub const HEIGHT: u32 = 420;
/// Where the icons' centres go (points, from the top left): Folio's app and the link to Applications.
/// Read by `tools/macos/dmg_settings.py`, which has the same two points.
pub const APP_CENTRE: (u32, u32) = (182, 148);
pub const APPLICATIONS_CENTRE: (u32, u32) = (478, 148);

const SERIF: &[u8] = include_bytes!("../../../crates/ui/assets/fonts/SourceSerif4Variable-Roman.ttf");
const SANS: &[u8] = include_bytes!("../../../crates/ui/assets/fonts/InterVariable.ttf");

const LINE_ES: &str = "Arrastra Folio a Aplicaciones y nos vemos dentro.";
const LINE_EN: &str = "Drag Folio to Applications and see you inside.";

fn options() -> usvg::Options<'static> {
    let mut o = usvg::Options::default();
    let db = Arc::make_mut(&mut o.fontdb);
    db.load_font_data(SERIF.to_vec());
    db.load_font_data(SANS.to_vec());
    db.set_serif_family("Source Serif 4 Variable");
    db.set_sans_serif_family("Inter Variable");
    o.font_family = "Inter Variable".into();
    o
}

/// Width in points of one line of text, as usvg lays it out.
fn text_width(opt: &usvg::Options, family: &str, size: f32, weight: u32, text: &str) -> f32 {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="2000" height="100"><text x="0" y="50" font-family="'{family}'" font-size="{size}" font-weight="{weight}">{}</text></svg>"#,
        esc(text)
    );
    usvg::Tree::from_str(&svg, opt).map(|t| t.root().abs_bounding_box().width()).unwrap_or(300.)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Quill at rest, as the inside of an SVG: the plane's origin at (0, 0) in 200x200 units.
fn quill_group() -> Result<String, Error> {
    let mut e = Engine::new(0., 7);
    e.reduce = true; // no blinking or fidgeting: a still picture
    e.set_mode(Mode::Idle, 0.);
    let mut t = 0.;
    let mut frame = e.step(t, 1. / 60., None);
    for i in 1..120 {
        t = i as f64 / 60.;
        frame = e.step(t, 1. / 60., None);
    }
    let svg = render::svg(&frame, &render::Palette::new(false), &render::Grid::new(96., 2.));
    let a = svg.find('>').ok_or("mascot svg has no tag")? + 1;
    let b = svg.rfind("</svg>").ok_or("mascot svg is not closed")?;
    Ok(svg[a..b].to_string())
}

/// The whole picture as SVG (660x420 units).
pub fn svg(opt: &usvg::Options, version: &str) -> Result<String, Error> {
    let w = WIDTH as f32;
    let h = HEIGHT as f32;
    // The mockup's landscape is drawn for 660x400 and scaled to cover the 420-point window.
    let k = h / 400.;
    let ox = (w - 660. * k) / 2.;

    // Speech bubble (the mockup's `.dsay`: left 150, top 250, radius 14 with a 4 corner bottom left).
    let l1 = text_width(opt, "Source Serif 4 Variable", 14., 500, LINE_ES);
    let l2 = text_width(opt, "Inter Variable", 12., 400, LINE_EN);
    let (bx, by) = (150., 250.);
    let bw = l1.max(l2).ceil() + 26.;
    let bh = 56.;
    let (r, r2) = (14., 4.);
    let bubble = format!(
        "M{x0} {y1} A{r} {r} 0 0 1 {x1} {y0} H{x2} A{r} {r} 0 0 1 {x3} {y1} V{y2} A{r} {r} 0 0 1 {x2} {y3} H{x4} A{r2} {r2} 0 0 1 {x0} {y2} Z",
        x0 = bx,
        x1 = bx + r,
        x2 = bx + bw - r,
        x3 = bx + bw,
        x4 = bx + r2,
        y0 = by,
        y1 = by + r,
        y2 = by + bh - r,
        y3 = by + bh,
    );

    let (ax, ay) = (240., 116.);
    let quill = quill_group()?;
    Ok(format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">
<defs><linearGradient id="sky" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#1b2533"/><stop offset=".7" stop-color="#2f3b48"/></linearGradient></defs>
<rect width="{w}" height="{h}" fill="#141513"/>
<g transform="translate({ox} 0) scale({k})">
<rect width="660" height="400" fill="url(#sky)"/>
<g fill="#fff" opacity=".55"><circle cx="70" cy="40" r="1"/><circle cx="150" cy="80" r="1.2"/><circle cx="560" cy="50" r="1"/><circle cx="610" cy="110" r="1.2"/><circle cx="480" cy="28" r=".9"/><circle cx="250" cy="22" r=".9"/><circle cx="30" cy="120" r=".8"/><circle cx="330" cy="14" r=".8"/><circle cx="410" cy="60" r="1"/></g>
<circle cx="560" cy="80" r="16" fill="#f1d79b" opacity=".85"/><circle cx="560" cy="80" r="34" fill="#f1d79b" opacity=".08"/>
<path d="M0 318 C140 290 260 312 380 322 S580 300 660 296 V400 H0Z" fill="#2a3324"/>
<path d="M0 352 C160 330 330 350 660 338 V400 H0Z" fill="#202819"/>
<path d="M0 384 C200 368 400 386 660 374 V400 H0Z" fill="#171c13"/>
</g>
<text x="{cx}" y="58" text-anchor="middle" font-family="'Source Serif 4 Variable'" font-size="30" font-weight="600" fill="#f4f3ed" stroke="#f4f3ed" stroke-width=".5" letter-spacing="-.3">Folio</text>
<g transform="translate({ax} {ay})"><g fill="none" stroke="#a9c06a" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="M8 40 C60 4 120 4 166 36" stroke-dasharray="6 8"/><path d="M154 24 L168 37 L150 42"/></g></g>
<g transform="translate(44 238) scale(.48)">{quill}</g>
<path d="{bubble}" fill="#232421" stroke="#3b3c36" stroke-width="1"/>
<text x="{tx}" y="{t1}" font-family="'Source Serif 4 Variable'" font-size="14" font-weight="500" fill="#f4f3ed" stroke="#f4f3ed" stroke-width=".25">{es}</text>
<text x="{tx}" y="{t2}" font-family="Inter Variable" font-size="12" fill="#b4b5ab">{en}</text>
<text x="{cx}" y="{fy}" text-anchor="middle" font-family="Inter Variable" font-size="11.5" fill="#bfc0b6">{ver} · acceso anticipado · early access</text>
</svg>"##,
        cx = w / 2.,
        tx = bx + 13.,
        t1 = by + 24.,
        t2 = by + 43.,
        fy = h - 15.,
        es = esc(LINE_ES),
        en = esc(LINE_EN),
        ver = esc(version),
    ))
}

/// Writes `background.png` and `background@2x.png` into `out`.
pub fn write(out: &Path, version: &str) -> Result<(), Error> {
    std::fs::create_dir_all(out)?;
    let opt = options();
    let svg = svg(&opt, version)?;
    let tree = usvg::Tree::from_str(&svg, &opt)?;
    for (name, scale) in [("background.png", 1u32), ("background@2x.png", 2)] {
        let mut pix = tiny_skia::Pixmap::new(WIDTH * scale, HEIGHT * scale).ok_or("empty picture size")?;
        resvg::render(&tree, tiny_skia::Transform::from_scale(scale as f32, scale as f32), &mut pix.as_mut());
        std::fs::write(out.join(name), pix.encode_png()?)?;
    }
    // The SVG too, to look at in a browser when changing the design.
    std::fs::write(out.join("background.svg"), svg)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sizes_are_written_and_the_text_is_drawn() {
        let d = std::env::temp_dir().join(format!("folio-dmg-bg-{}", std::process::id()));
        write(&d, "0.2.0").unwrap();
        for (name, w, h) in [("background.png", WIDTH, HEIGHT), ("background@2x.png", WIDTH * 2, HEIGHT * 2)] {
            let img = std::fs::read(d.join(name)).unwrap();
            // PNG header: 8 bytes signature, IHDR length+type, then width and height (big endian).
            assert_eq!(&img[1..4], b"PNG");
            assert_eq!(u32::from_be_bytes(img[16..20].try_into().unwrap()), w);
            assert_eq!(u32::from_be_bytes(img[20..24].try_into().unwrap()), h);
        }
        // The fonts loaded: a line of text has a width of its own, not the fallback.
        let w = text_width(&options(), "Source Serif 4 Variable", 14., 500, LINE_ES);
        assert!(w > 200. && w < 450., "{w}");
        std::fs::remove_dir_all(d).ok();
    }
}

