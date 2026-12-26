//! Folio's app icon from its one source, `assets/icon/folio.svg` (provisional: see `assets/icon/LEEME.md`).
//!
//! - [`png`]: the icon as a square PNG of any size (resvg).
//! - [`ico`]: a Windows icon with PNG-compressed images (16 to 256 px). The ICO layout (ICONDIR, one
//!   16-byte ICONDIRENTRY per image, then the images; width/height 0 means 256; PNG images allowed since
//!   Windows Vista) is Microsoft's: <https://learn.microsoft.com/en-us/previous-versions/ms997538(v=msdn.10)>
//!   and <https://learn.microsoft.com/en-us/windows/win32/uxguide/vis-icons>.
//! - [`rgba`]: the icon as raw pixels, for the tray / menu-bar icon (`crates/app/src/tray.rs`), so the
//!   app and its tray show the same image on every system.
//! - [`icon_composer`]: the icon as an Icon Composer document (`AppIcon.icon`), which Xcode 26's `actool`
//!   compiles into the `Assets.car` macOS 26 and later draw app icons from (`tools/macos/icons.sh`).
//! - [`write_all`]: everything the packaging scripts need, in one folder (see its docs).

use std::path::Path;

#[cfg(feature = "dmg")]
pub mod dmg;

/// The source image, compiled in so a change to it rebuilds whatever uses this crate.
pub const SOURCE: &str = include_str!("../../../assets/icon/folio.svg");

/// Sizes inside `folio.ico`: what Explorer, the taskbar and the title bar ask for at 100 % to 200 %.
pub const ICO_SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];
/// `usr/share/icons/hicolor/<n>x<n>/apps/folio.png` (freedesktop Icon Theme Specification).
pub const HICOLOR_SIZES: [u32; 8] = [16, 24, 32, 48, 64, 128, 256, 512];
/// The macOS iconset (`iconutil -c icns`): file name and pixel size. Names from Apple's
/// «Human Interface Guidelines › App icons» and `man iconutil`.
pub const ICONSET: [(&str, u32); 10] = [
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024),
];

pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// The icon as an `n`×`n` PNG.
pub fn png(n: u32) -> Result<Vec<u8>, Error> {
    let tree = resvg::usvg::Tree::from_str(SOURCE, &resvg::usvg::Options::default())?;
    let mut pixmap = tiny_skia::Pixmap::new(n, n).ok_or("empty icon size")?;
    let s = tree.size();
    let t = tiny_skia::Transform::from_scale(n as f32 / s.width(), n as f32 / s.height());
    resvg::render(&tree, t, &mut pixmap.as_mut());
    Ok(pixmap.encode_png()?)
}

/// The icon as `n`×`n` straight (not premultiplied) RGBA pixels, row by row.
pub fn rgba(n: u32) -> Result<Vec<[u8; 4]>, Error> {
    let tree = resvg::usvg::Tree::from_str(SOURCE, &resvg::usvg::Options::default())?;
    let mut pixmap = tiny_skia::Pixmap::new(n, n).ok_or("empty icon size")?;
    let s = tree.size();
    resvg::render(&tree, tiny_skia::Transform::from_scale(n as f32 / s.width(), n as f32 / s.height()), &mut pixmap.as_mut());
    Ok(pixmap.pixels().iter().map(|p| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    }).collect())
}

/// The plate colour of the icon: the `fill` of the source's first `<rect>`, as `#rrggbb`.
fn plate_colour() -> Result<&'static str, Error> {
    let rect = &SOURCE[SOURCE.find("<rect").ok_or("folio.svg has no <rect>")?..];
    let at = rect.find("fill=\"#").ok_or("the first <rect> of folio.svg has no fill colour")? + 6;
    let c = rect.get(at..at + 7).ok_or("short fill colour")?;
    if c.len() == 7 && c[1..].chars().all(|h| h.is_ascii_hexdigit()) { Ok(c) } else { Err("the plate fill is not #rrggbb".into()) }
}

/// The element `<g id="glyph" …>…</g>` of the source (the drawing on the plate).
fn glyph_element() -> Result<&'static str, Error> {
    let start = SOURCE.find("<g id=\"glyph\"").ok_or("folio.svg has no <g id=\"glyph\">")?;
    let len = SOURCE[start..].find("</g>").ok_or("unclosed glyph group")? + "</g>".len();
    Ok(&SOURCE[start..start + len])
}

/// An Icon Composer document (the `.icon` folder Xcode 26 opens and `actool` compiles), as
/// `(relative path, contents)`: `icon.json` and the glyph as one PNG layer (1024 px, transparent around
/// it) in `Assets/`. Not an SVG layer: actool cut an SVG layer to its paths' geometry, leaving out the
/// half of the stroke (and the round caps) that lies outside it. The plate is
/// not a layer: on macOS 26+ the system draws the icon's shape and fills it with `fill`, so the glyph is
/// scaled to keep its size against the shape (in `folio.svg` the plate is 896 px of the 1024 canvas).
/// No Liquid Glass and no shadow, so it looks like the icon of the other systems. The keys are the
/// ones Icon Composer writes (`fill.solid`, `groups[].layers[].image-name`/`glass`, `shadow`,
/// `translucency`, `supported-platforms.squares`).
pub fn icon_composer() -> Result<Vec<(&'static str, Vec<u8>)>, Error> {
    let hex = plate_colour()?;
    let ch = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map(|v| v as f64 / 255.0);
    let (r, g, b) = (ch(1)?, ch(3)?, ch(5)?);
    let json = format!(
        r#"{{
  "fill" : {{
    "solid" : "srgb:{r:.5},{g:.5},{b:.5},1.00000"
  }},
  "groups" : [
    {{
      "layers" : [
        {{
          "glass" : false,
          "image-name" : "glyph.png",
          "name" : "glyph"
        }}
      ],
      "shadow" : {{
        "kind" : "none",
        "opacity" : 0.5
      }},
      "translucency" : {{
        "enabled" : false,
        "value" : 0.5
      }}
    }}
  ],
  "supported-platforms" : {{
    "squares" : [
      "macOS"
    ]
  }}
}}
"#
    );
    let k = 1024.0 / 896.0;
    let shift = 512.0 * (1.0 - k);
    let glyph = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1024\" height=\"1024\" viewBox=\"0 0 1024 1024\">\n  <g transform=\"translate({shift:.3} {shift:.3}) scale({k:.6})\">\n    {}\n  </g>\n</svg>\n",
        glyph_element()?
    );
    let tree = resvg::usvg::Tree::from_str(&glyph, &resvg::usvg::Options::default())?;
    let mut pixmap = tiny_skia::Pixmap::new(1024, 1024).ok_or("empty icon size")?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut pixmap.as_mut());
    Ok(vec![("icon.json", json.into_bytes()), ("Assets/glyph.png", pixmap.encode_png()?)])
}

/// A `.ico` holding the given PNG images (each `(size, png bytes)`, size at most 256).
pub fn ico_from(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    // ICONDIR: reserved, type 1 (icon), image count.
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (n, data) in images {
        let side = if *n >= 256 { 0 } else { *n as u8 };
        out.extend_from_slice(&[side, side, 0, 0]); // width, height, palette colours, reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // colour planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in images {
        out.extend_from_slice(data);
    }
    out
}

/// Folio's `.ico`.
pub fn ico() -> Result<Vec<u8>, Error> {
    let images = ICO_SIZES.iter().map(|&n| png(n).map(|p| (n, p))).collect::<Result<Vec<_>, _>>()?;
    Ok(ico_from(&images))
}

/// The icon with no corners of its own, for whoever cuts it to a shape (Android, iPhone): the dark goes to the edge.
fn full(n: u32) -> Result<Vec<u8>, Error> {
    let svg = SOURCE.replacen("rx=\"200\"", "", 1).replacen("<rect x=\"64\" y=\"64\" width=\"896\" height=\"896\"", "<rect width=\"1024\" height=\"1024\"", 1);
    let svg: String = svg.lines().filter(|l| !l.contains("fill=\"none\" stroke=\"#33342f\"")).collect();
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default())?;
    let mut pixmap = tiny_skia::Pixmap::new(n, n).ok_or("empty icon size")?;
    let t = tiny_skia::Transform::from_scale(n as f32 / tree.size().width(), n as f32 / tree.size().height());
    resvg::render(&tree, t, &mut pixmap.as_mut());
    Ok(pixmap.encode_png()?)
}

/// The icons Folio's page names (`crates/app/web/folio.webmanifest`, `index.html`).
pub fn write_web(out: &Path) -> Result<(), Error> {
    std::fs::create_dir_all(out)?;
    for n in [192, 512] {
        std::fs::write(out.join(format!("icon-{n}.png")), png(n)?)?;
    }
    std::fs::write(out.join("icon-full-512.png"), full(512)?)?;
    std::fs::write(out.join("icon-full-180.png"), full(180)?)?;
    Ok(())
}

/// The logos of the Microsoft Store package, by the names Windows looks for
/// (https://learn.microsoft.com/windows/apps/design/iconography/app-icon-construction): each at its scales, and the one of
/// the taskbar at its exact sizes, without the plate Windows would put behind it.
pub fn write_store(out: &Path) -> Result<(), Error> {
    std::fs::create_dir_all(out)?;
    for (name, side) in [("Square44x44Logo", 44), ("Square150x150Logo", 150), ("StoreLogo", 50)] {
        for scale in [100, 125, 150, 200, 400] {
            std::fs::write(out.join(format!("{name}.scale-{scale}.png")), png((side * scale + 50) / 100)?)?;
        }
    }
    for n in [16, 20, 24, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96, 256] {
        let data = png(n)?;
        for plate in ["", "_altform-unplated", "_altform-lightunplated"] {
            std::fs::write(out.join(format!("Square44x44Logo.targetsize-{n}{plate}.png")), &data)?;
        }
    }
    Ok(())
}

/// Writes into `out`:
/// - `folio.ico` (Windows: the installer's own icon);
/// - `folio.png` (256 px: the AppImage's top-level icon);
/// - `hicolor/<n>x<n>/apps/folio.png` (Linux icon theme);
/// - `folio.iconset/` (macOS: `iconutil -c icns folio.iconset` makes `folio.icns`);
/// - `AppIcon.icon/` (macOS 26+: `actool` makes `Assets.car`, see [`icon_composer`]).
pub fn write_all(out: &Path) -> Result<(), Error> {
    std::fs::create_dir_all(out)?;
    std::fs::write(out.join("folio.ico"), ico()?)?;
    std::fs::write(out.join("folio.png"), png(256)?)?;
    for n in HICOLOR_SIZES {
        let d = out.join(format!("hicolor/{n}x{n}/apps"));
        std::fs::create_dir_all(&d)?;
        std::fs::write(d.join("folio.png"), png(n)?)?;
    }
    let set = out.join("folio.iconset");
    std::fs::create_dir_all(&set)?;
    for (name, n) in ICONSET {
        std::fs::write(set.join(name), png(n)?)?;
    }
    let doc = out.join("AppIcon.icon");
    let _ = std::fs::remove_dir_all(&doc);
    for (rel, data) in icon_composer()? {
        let p = doc.join(rel);
        std::fs::create_dir_all(p.parent().unwrap())?;
        std::fs::write(p, data)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_has_the_asked_size_and_is_not_blank() {
        let p = png(64).unwrap();
        assert_eq!(&p[..8], b"\x89PNG\r\n\x1a\n");
        // IHDR: width and height right after the chunk header.
        assert_eq!(u32::from_be_bytes(p[16..20].try_into().unwrap()), 64);
        assert_eq!(u32::from_be_bytes(p[20..24].try_into().unwrap()), 64);
        let pm = tiny_skia::Pixmap::decode_png(&p).unwrap();
        let centre = pm.pixel(32, 32).unwrap();
        let corner = pm.pixel(0, 0).unwrap();
        assert_eq!(corner.alpha(), 0, "the corners are transparent (rounded square)");
        assert_eq!(centre.alpha(), 255);
    }

    #[test]
    fn the_full_one_has_no_transparent_corner() {
        let pm = tiny_skia::Pixmap::decode_png(&full(64).unwrap()).unwrap();
        for (x, y) in [(0, 0), (63, 0), (0, 63), (63, 63)] {
            assert_eq!(pm.pixel(x, y).unwrap().alpha(), 255);
        }
        assert_eq!(pm.pixel(0, 0), pm.pixel(6, 32), "no border is left");
    }

    #[test]
    fn ico_directory_points_at_each_png() {
        let ico = ico().unwrap();
        assert_eq!(&ico[..6], &[0, 0, 1, 0, ICO_SIZES.len() as u8, 0]);
        for (i, &n) in ICO_SIZES.iter().enumerate() {
            let e = &ico[6 + 16 * i..6 + 16 * (i + 1)];
            assert_eq!(e[0], if n == 256 { 0 } else { n as u8 });
            let len = u32::from_le_bytes(e[8..12].try_into().unwrap()) as usize;
            let at = u32::from_le_bytes(e[12..16].try_into().unwrap()) as usize;
            assert_eq!(&ico[at..at + 8], b"\x89PNG\r\n\x1a\n");
            assert!(at + len <= ico.len());
        }
    }

    #[test]
    fn write_all_writes_every_file() {
        let d = std::env::temp_dir().join(format!("folio-icons-test-{}", std::process::id()));
        write_all(&d).unwrap();
        assert!(d.join("folio.ico").is_file());
        assert!(d.join("folio.png").is_file());
        assert!(d.join("hicolor/512x512/apps/folio.png").is_file());
        assert!(d.join("folio.iconset/icon_512x512@2x.png").is_file());
        assert!(d.join("AppIcon.icon/icon.json").is_file());
        assert!(d.join("AppIcon.icon/Assets/glyph.png").is_file());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn rgba_matches_the_png() {
        let px = rgba(32).unwrap();
        assert_eq!(px.len(), 32 * 32);
        assert_eq!(px[0][3], 0, "transparent corner");
        assert_eq!(px[16 * 32 + 3][3], 255, "opaque plate");
        // some pixels are the moss green of the glyph
        assert!(px.iter().any(|p| p[3] == 255 && p[1] > 150 && p[0] < 200 && p[2] < 140));
    }

    #[test]
    fn icon_composer_document_is_valid() {
        let doc = icon_composer().unwrap();
        let json = std::str::from_utf8(&doc[0].1).unwrap();
        // #1b1c19, the plate of folio.svg
        assert!(json.contains("\"solid\" : \"srgb:0.10588,0.10980,0.09804,1.00000\""), "{json}");
        assert!(json.contains("\"image-name\" : \"glyph.png\""));
        assert_eq!(doc[1].0, "Assets/glyph.png");
        // the layer: 1024 px, no plate (transparent corners and centre background), the whole glyph
        // with its round caps inside the canvas, centred
        let pm = tiny_skia::Pixmap::decode_png(&doc[1].1).unwrap();
        assert_eq!((pm.width(), pm.height()), (1024, 1024));
        assert_eq!(pm.pixel(0, 0).unwrap().alpha(), 0);
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for y in 0..1024 {
            for x in 0..1024 {
                if pm.pixel(x, y).unwrap().alpha() > 0 {
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                }
            }
        }
        assert!(x0 > 40 && y0 > 40 && x1 < 984 && y1 < 984, "{x0} {y0} {x1} {y1}");
        let (cx, cy) = ((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0);
        assert!((cx - 512.0).abs() < 20.0 && (cy - 512.0).abs() < 20.0, "{cx} {cy}");
        let w = (x1 - x0) as f32;
        assert!(w > 500.0 && w < 800.0, "{w}");
    }
}
