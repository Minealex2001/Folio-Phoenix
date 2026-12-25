//! The canvas block (`canvas`) in exports: a drawing of it (SVG for HTML and Markdown, a PNG for
//! PDF) made with `folio_core::canvas::to_svg`, on a light page. The data itself travels in the
//! Markdown marker, so a re-import gets the canvas back whole.

use std::collections::HashMap;

use anyhow::{Context as _, Result, anyhow};
use base64::Engine as _;
use folio_core::canvas::{CanvasData, NodeType, SvgStyle, to_svg};

/// Inter, so text in the PNG looks the same everywhere (SIL OFL 1.1).
const INTER: &[u8] = include_bytes!("../../ui/assets/fonts/InterVariable.ttf");

fn mime(b: &[u8]) -> Option<&'static str> {
    Some(if b.starts_with(b"\x89PNG") {
        "image/png"
    } else if b.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else if b.starts_with(b"GIF8") {
        "image/gif"
    } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        "image/webp"
    } else {
        return None;
    })
}

/// A `data:` URI for picture bytes.
pub fn data_uri(bytes: &[u8]) -> Option<String> {
    let m = mime(bytes)?;
    Some(format!("data:{m};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// The SVG of a canvas block's text (`None` when it cannot be read). `image` gives the bytes of a
/// picture node's address (attachments); without them a placeholder is drawn.
pub fn svg(text: &str, style: &SvgStyle, image: &mut dyn FnMut(&str) -> Option<Vec<u8>>) -> Option<String> {
    let d = CanvasData::parse(text).ok()?;
    let mut hrefs: HashMap<String, String> = HashMap::new();
    for n in d.nodes.iter().filter(|n| n.ty == NodeType::Image) {
        if let Some(u) = n.image_url.as_deref().filter(|u| !u.is_empty() && !hrefs.contains_key(*u))
            && let Some(uri) = image(u).as_deref().and_then(data_uri)
        {
            hrefs.insert(u.to_string(), uri);
        }
    }
    Some(to_svg(&d, style, 32., &|u| hrefs.get(u).cloned()))
}

/// One line about the canvas ("Lienzo: 4 elementos, 3 conectores").
pub fn summary(text: &str) -> String {
    match CanvasData::parse(text) {
        Ok(d) => folio_i18n::tr!("store-export-canvas-summary", summary = d.summary().to_lowercase()),
        Err(_) => folio_i18n::tr!("store-export-canvas-unreadable"),
    }
}

/// The Markdown of a canvas block: its drawing as an SVG picture (pictures inside it are left as
/// placeholders to keep the file small). The data goes in the exporter's marker.
pub fn markdown(text: &str) -> String {
    match svg(text, &SvgStyle::default(), &mut |_| None) {
        Some(s) => format!("![{}](data:image/svg+xml;base64,{})", summary(text), base64::engine::general_purpose::STANDARD.encode(s)),
        None => format!("*{}*", summary(text)),
    }
}

/// The HTML of a canvas block: the SVG inline, scaled to the column.
pub(crate) fn html(text: &str, links: &mut crate::export::PageLinks) -> String {
    match svg(text, &SvgStyle::default(), &mut |a| links.image_bytes(a)) {
        Some(s) if links.on_web() => {
            let about = crate::html::esc(&summary(text));
            // One with too many pictures goes without them.
            let s = if s.len() <= crate::web::MAX_FILE { s } else { svg(text, &SvgStyle::default(), &mut |_| None).unwrap_or_default() };
            format!("<figure class=\"canvas\"><img alt=\"{about}\" src=\"{}\"></figure>", links.picture(None, "image/svg+xml", s.into_bytes()))
        }
        Some(s) => {
            let body = s.split_once("?>").map(|(_, b)| b.trim_start()).unwrap_or(&s);
            let body = body.replacen("<svg ", "<svg role=\"img\" ", 1);
            format!("<figure class=\"canvas\">{body}<figcaption>{}</figcaption></figure>", crate::html::esc(&summary(text)))
        }
        None => format!("<p class=\"note\">{}</p>", crate::html::esc(&summary(text))),
    }
}

/// Rasterise an SVG (Inter for text) to PNG, the longest side at most `max_side` pixels and at
/// twice the SVG's size when that fits.
pub fn png(svg: &str, max_side: u32) -> Result<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    let mut opt = usvg::Options::default();
    {
        let db = std::sync::Arc::make_mut(&mut opt.fontdb);
        db.load_font_data(INTER.to_vec());
        db.load_system_fonts();
        let inter = db.faces().find(|f| f.families.iter().any(|(n, _)| n.starts_with("Inter"))).and_then(|f| f.families.first().map(|(n, _)| n.clone()));
        if let Some(name) = inter {
            db.set_sans_serif_family(name);
        }
    }
    let tree = usvg::Tree::from_str(svg, &opt).context(folio_i18n::tr!("store-export-err-canvas-svg"))?;
    let s = tree.size();
    let (w, h) = (s.width().max(1.), s.height().max(1.));
    let k = (2.0f32).min(max_side as f32 / w.max(h)).max(0.05);
    let (pw, ph) = ((w * k).ceil() as u32, (h * k).ceil() as u32);
    let mut pixmap = tiny_skia::Pixmap::new(pw.max(1), ph.max(1)).ok_or_else(|| anyhow!("lienzo demasiado grande"))?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut pixmap.as_mut());
    pixmap.encode_png().map_err(|e| anyhow!("PNG: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::canvas::{Template, template};

    #[test]
    fn svg_and_png_of_a_template() {
        let text = template(Template::Swot).encode();
        let s = svg(&text, &SvgStyle::default(), &mut |_| None).unwrap();
        assert!(s.contains("Fortalezas"));
        let p = png(&s, 1200).unwrap();
        assert!(p.starts_with(b"\x89PNG"));
        assert!(svg("{roto", &SvgStyle::default(), &mut |_| None).is_none());
        assert_eq!(summary(&text), "Lienzo: 5 elementos");
    }
}
