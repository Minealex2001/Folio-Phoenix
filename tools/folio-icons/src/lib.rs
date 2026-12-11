//! Folio's app icon from its one source, `assets/icon/folio.svg` (provisional: see `assets/icon/LEEME.md`).
//!
//! - [`png`]: the icon as a square PNG of any size (resvg).
//! - [`ico`]: a Windows icon with PNG-compressed images (16 to 256 px). The ICO layout (ICONDIR, one
//!   16-byte ICONDIRENTRY per image, then the images; width/height 0 means 256; PNG images allowed since
//!   Windows Vista) is Microsoft's: <https://learn.microsoft.com/en-us/previous-versions/ms997538(v=msdn.10)>
//!   and <https://learn.microsoft.com/en-us/windows/win32/uxguide/vis-icons>.
//! - [`write_all`]: everything the packaging scripts need, in one folder (see its docs).

use std::path::Path;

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

/// Writes into `out`:
/// - `folio.ico` (Windows: the installer's own icon);
/// - `folio.png` (256 px: the AppImage's top-level icon);
/// - `hicolor/<n>x<n>/apps/folio.png` (Linux icon theme);
/// - `folio.iconset/` (macOS: `iconutil -c icns folio.iconset` makes `folio.icns`).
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
        std::fs::remove_dir_all(&d).unwrap();
    }
}
