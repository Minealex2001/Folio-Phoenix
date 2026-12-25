//! Image blocks: what a block points at, how big the picture is (read from
//! the file header, no decoding) and how big it is drawn.
//!
//! No GPUI types in here.
//!
//! # The block model (from the Flutter app)
//!
//! `text` holds either a path relative to the vault (`attachments/<name>`) or
//! an `http(s)` URL; `imageWidth` (0.2..=1.0, default 1.0) is the share of the
//! content width the picture takes. Notion imports instead put the caption in
//! `text` and the address in the `url` field, so that is tolerated too.

use serde_json::{Map, Value};

/// Smallest and largest share of the content width (`imageWidth`).
pub const MIN_WIDTH: f32 = 0.2;
pub const MAX_WIDTH: f32 = 1.0;
/// Tallest a picture is drawn, in px: a very tall screenshot should not fill the page.
pub const MAX_HEIGHT: f32 = 640.;
/// Never fetch or read more than this for one picture.
pub const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// Where a picture lives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Nothing set yet.
    Empty,
    /// A blob of the store: `attachments/<64 hex>[.ext]`.
    Attachment(String),
    /// A path of an imported v1 vault (`attachments/<uuid>.png`): the store maps it to a blob.
    V1Path(String),
    Remote(String),
    /// Anything else (an absolute or relative file path).
    File(String),
}

/// What an image block shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageRef {
    pub source: Source,
    pub caption: String,
}

fn is_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Classify one address.
pub fn classify(addr: &str) -> Source {
    let a = addr.trim();
    if a.is_empty() {
        Source::Empty
    } else if a.starts_with("http://") || a.starts_with("https://") {
        Source::Remote(a.to_string())
    } else if let Some(name) = a.strip_prefix("attachments/") {
        match name.split('.').next() {
            Some(stem) if is_hash(stem) => Source::Attachment(stem.to_string()),
            _ => Source::V1Path(a.to_string()),
        }
    } else {
        Source::File(a.to_string())
    }
}

/// What is said under it: its own words or, of one Quill drew that has none, that it is generated.
pub fn caption(r: &ImageRef, extra: &serde_json::Map<String, serde_json::Value>) -> String {
    if r.caption.is_empty() && extra.get("aiGenerated").and_then(|v| v.as_bool()) == Some(true) {
        return folio_i18n::tr!("quillui-draw-badge");
    }
    r.caption.clone()
}

/// Read the block's address and caption from its `text` and `url` field.
pub fn resolve(text: &str, extra: &Map<String, Value>) -> ImageRef {
    let t = text.trim();
    let url = extra.get("url").and_then(Value::as_str).map(str::trim).filter(|u| !u.is_empty());
    match (classify(t), url) {
        // `text` is the address (the Flutter app's own blocks).
        (s, _) if s != Source::Empty && !looks_like_caption(t, url.is_some()) => ImageRef { source: s, caption: String::new() },
        // A Notion import: the address is in `url`, `text` is the caption.
        (_, Some(u)) => ImageRef { source: classify(u), caption: t.to_string() },
        (s, None) => ImageRef { source: s, caption: String::new() },
    }
}

/// With a `url` field present, a `text` that is not itself an address is a caption.
fn looks_like_caption(text: &str, has_url: bool) -> bool {
    has_url && !(text.starts_with("http://") || text.starts_with("https://") || text.starts_with("attachments/"))
}

/// The stored width share, clamped.
pub fn width_factor(extra: &Map<String, Value>) -> f32 {
    extra.get("imageWidth").and_then(Value::as_f64).map(|w| w as f32).unwrap_or(1.0).clamp(MIN_WIDTH, MAX_WIDTH)
}

/// Value to store for a width share: `None` (no key) for the full width, like the old app.
pub fn width_to_store(f: f32) -> Option<f64> {
    let f = f.clamp(MIN_WIDTH, MAX_WIDTH);
    ((f - 1.0).abs() > 0.001).then(|| (f as f64 * 1000.).round() / 1000.)
}

/// Pixel size of a picture of `natural` pixels in a column `content_w` wide:
/// `factor` of the width, keeping the aspect ratio, never upscaled past its
/// natural size and never taller than [`MAX_HEIGHT`].
pub fn display_size(content_w: f32, natural: (u32, u32), factor: f32) -> (f32, f32) {
    let (nw, nh) = (natural.0.max(1) as f32, natural.1.max(1) as f32);
    let mut w = (content_w * factor.clamp(MIN_WIDTH, MAX_WIDTH)).max(1.);
    // Small pictures stay small unless the user stretched them (factor < 1 limits them anyway).
    w = w.min(nw.max(content_w * factor.min(1.0)));
    let mut h = w * nh / nw;
    if h > MAX_HEIGHT {
        w *= MAX_HEIGHT / h;
        h = MAX_HEIGHT;
    }
    (w, h)
}

/// Height guess before the picture's size is known (16:9).
pub fn placeholder_height(content_w: f32, factor: f32) -> f32 {
    (content_w * factor.clamp(MIN_WIDTH, MAX_WIDTH) * 9. / 16.).min(MAX_HEIGHT)
}

/// Pixel size from the first bytes of a PNG, JPEG, GIF, WebP or BMP file.
pub fn natural_size(b: &[u8]) -> Option<(u32, u32)> {
    let be32 = |i: usize| b.get(i..i + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]));
    let le16 = |i: usize| b.get(i..i + 2).map(|x| u16::from_le_bytes([x[0], x[1]]) as u32);
    let le32 = |i: usize| b.get(i..i + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]));
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some((be32(16)?, be32(20)?)).filter(|&(w, h)| w > 0 && h > 0);
    }
    if b.starts_with(b"GIF8") {
        return Some((le16(6)?, le16(8)?)).filter(|&(w, h)| w > 0 && h > 0);
    }
    if b.starts_with(b"BM") {
        let (w, h) = (le32(18)? as i32, le32(22)? as i32);
        return Some((w.unsigned_abs(), h.unsigned_abs())).filter(|&(w, h)| w > 0 && h > 0);
    }
    if b.len() >= 16 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        return match &b[12..16] {
            b"VP8 " => Some((le16(26)? & 0x3fff, le16(28)? & 0x3fff)),
            b"VP8L" => {
                let v = le32(21)?;
                Some(((v & 0x3fff) + 1, ((v >> 14) & 0x3fff) + 1))
            }
            b"VP8X" => {
                let w = u32::from_le_bytes([*b.get(24)?, *b.get(25)?, *b.get(26)?, 0]) + 1;
                let h = u32::from_le_bytes([*b.get(27)?, *b.get(28)?, *b.get(29)?, 0]) + 1;
                Some((w, h))
            }
            _ => None,
        };
    }
    if b.starts_with(&[0xff, 0xd8]) {
        // Walk the segments up to a start-of-frame marker.
        let mut i = 2;
        while i + 4 < b.len() {
            if b[i] != 0xff {
                i += 1;
                continue;
            }
            let m = b[i + 1];
            if m == 0xff {
                i += 1;
                continue;
            }
            if matches!(m, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
                let h = u16::from_be_bytes([*b.get(i + 5)?, *b.get(i + 6)?]) as u32;
                let w = u16::from_be_bytes([*b.get(i + 7)?, *b.get(i + 8)?]) as u32;
                return Some((w, h)).filter(|&(w, h)| w > 0 && h > 0);
            }
            if m == 0xd8 || m == 0x01 || (0xd0..=0xd7).contains(&m) {
                i += 2;
                continue;
            }
            let len = u16::from_be_bytes([*b.get(i + 2)?, *b.get(i + 3)?]) as usize;
            i += 2 + len;
        }
    }
    None
}

/// File name extension for `bytes` (what the store keeps next to the blob).
pub fn extension_for(b: &[u8]) -> &'static str {
    if b.starts_with(b"\x89PNG") {
        "png"
    } else if b.starts_with(&[0xff, 0xd8]) {
        "jpg"
    } else if b.starts_with(b"GIF8") {
        "gif"
    } else if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        "webp"
    } else if b.starts_with(b"BM") {
        "bmp"
    } else {
        "png"
    }
}

/// Whether a file name looks like a picture (for dropped files).
pub fn is_image_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp"].iter().any(|e| n.ends_with(e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn extra(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn classifies_addresses() {
        assert_eq!(classify(""), Source::Empty);
        assert_eq!(classify("  https://x.org/a.png "), Source::Remote("https://x.org/a.png".into()));
        assert_eq!(classify(&format!("attachments/{HASH}.png")), Source::Attachment(HASH.into()));
        assert_eq!(classify(&format!("attachments/{HASH}")), Source::Attachment(HASH.into()));
        assert_eq!(classify("attachments/3f2a-uuid.jpg"), Source::V1Path("attachments/3f2a-uuid.jpg".into()));
        assert_eq!(classify("C:/pics/a.png"), Source::File("C:/pics/a.png".into()));
    }

    #[test]
    fn text_is_the_address_unless_a_url_field_makes_it_a_caption() {
        let r = resolve("attachments/a.png", &Map::new());
        assert_eq!(r.source, Source::V1Path("attachments/a.png".into()));
        assert_eq!(r.caption, "");
        // Notion import: caption in text, address in url
        let r = resolve("Un gato", &extra(json!({"url": "https://x.org/cat.png"})));
        assert_eq!(r.source, Source::Remote("https://x.org/cat.png".into()));
        assert_eq!(r.caption, "Un gato");
        // an address in text wins over url
        let r = resolve("https://a.org/1.png", &extra(json!({"url": "https://b.org/2.png"})));
        assert_eq!(r.source, Source::Remote("https://a.org/1.png".into()));
        assert_eq!(resolve("", &Map::new()).source, Source::Empty);
    }

    #[test]
    fn width_factor_is_clamped_and_stored_like_the_old_app() {
        assert_eq!(width_factor(&Map::new()), 1.0);
        assert_eq!(width_factor(&extra(json!({"imageWidth": 0.05}))), 0.2);
        assert_eq!(width_factor(&extra(json!({"imageWidth": 7}))), 1.0);
        assert_eq!(width_factor(&extra(json!({"imageWidth": 0.6}))), 0.6);
        assert_eq!(width_to_store(1.0), None);
        assert_eq!(width_to_store(0.6), Some(0.6));
        assert_eq!(width_to_store(0.0), Some(0.2));
    }

    #[test]
    fn display_size_keeps_aspect_and_limits() {
        // wide picture, full width column
        let (w, h) = display_size(700., (1400, 700), 1.0);
        assert_eq!((w, h), (700., 350.));
        // 60% of the width
        let (w, h) = display_size(700., (1400, 700), 0.6);
        assert!((w - 420.).abs() < 0.01 && (h - 210.).abs() < 0.01);
        // small picture is not blown up at full width
        let (w, h) = display_size(700., (100, 50), 1.0);
        assert_eq!((w, h), (700., 350.), "stored width 1.0 means the full column, like the old app");
        // very tall picture is capped in height, aspect kept
        let (w, h) = display_size(700., (500, 5000), 1.0);
        assert_eq!(h, MAX_HEIGHT);
        assert!((w / h - 0.1).abs() < 0.001);
        // degenerate size
        let (w, h) = display_size(700., (0, 0), 1.0);
        assert!(w > 0. && h > 0.);
    }

    #[test]
    fn placeholder_is_sixteen_by_nine() {
        assert!((placeholder_height(640., 1.0) - 360.).abs() < 0.01);
        assert!((placeholder_height(640., 0.5) - 180.).abs() < 0.01);
    }

    #[test]
    fn reads_sizes_from_headers() {
        // PNG 3x2
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend([0, 0, 0, 3, 0, 0, 0, 2]);
        assert_eq!(natural_size(&png), Some((3, 2)));
        // GIF 5x4
        let mut gif = b"GIF89a".to_vec();
        gif.extend([5, 0, 4, 0]);
        assert_eq!(natural_size(&gif), Some((5, 4)));
        // JPEG with an APP0 segment before the SOF0 (height 10, width 20)
        let jpg = [0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 11, 8, 0, 10, 0, 20, 3, 1, 0x22, 0];
        assert_eq!(natural_size(&jpg), Some((20, 10)));
        // BMP 6x-4 (negative height = top-down)
        let mut bmp = vec![0u8; 26];
        bmp[0] = b'B';
        bmp[1] = b'M';
        bmp[18..22].copy_from_slice(&6u32.to_le_bytes());
        bmp[22..26].copy_from_slice(&(-4i32).to_le_bytes());
        assert_eq!(natural_size(&bmp), Some((6, 4)));
        // WebP lossless 16x8
        let mut webp = b"RIFF\0\0\0\0WEBPVP8L\0\0\0\0\x2f".to_vec();
        let v: u32 = 15 | (7 << 14);
        webp.extend(v.to_le_bytes());
        assert_eq!(natural_size(&webp), Some((16, 8)));
        // WebP extended 100x50
        let mut x = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0".to_vec();
        x.extend([99, 0, 0, 49, 0, 0]);
        assert_eq!(natural_size(&x), Some((100, 50)));
    }

    #[test]
    fn unreadable_headers_give_none() {
        assert_eq!(natural_size(b""), None);
        assert_eq!(natural_size(b"hello world, not a picture"), None);
        assert_eq!(natural_size(b"\x89PNG\r\n\x1a\n"), None);
        assert_eq!(natural_size(&[0xff, 0xd8, 0xff]), None);
    }

    #[test]
    fn extensions_and_names() {
        assert_eq!(extension_for(b"\x89PNG..."), "png");
        assert_eq!(extension_for(&[0xff, 0xd8, 0xff]), "jpg");
        assert!(is_image_name("Foto.JPEG"));
        assert!(!is_image_name("doc.pdf"));
    }
}
