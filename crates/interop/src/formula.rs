//! Equations (`equation`, LaTeX) and Mermaid diagrams (`mermaid`) in HTML and PDF exports: drawn
//! with folio-formula in the colours of the exported page, never left as source when they can be
//! drawn. A source that cannot be drawn is exported as source, as before.

use folio_formula::{Lang, Palette, Rgba};

/// Whether `kind` is one of the drawn source blocks.
pub fn is_drawn(kind: &str) -> bool {
    matches!(kind, "equation" | "mermaid")
}

fn lang(kind: &str) -> Option<Lang> {
    match kind {
        "equation" => Some(Lang::Tex { display: true }),
        "mermaid" => Some(Lang::Mermaid),
        _ => None,
    }
}

/// The colours of the exported pages (the `:root` of the HTML style sheet).
fn palette() -> Palette {
    Palette {
        text: Rgba::new(0x1b, 0x1e, 0x18, 255),
        muted: Rgba::new(0x5f, 0x64, 0x59, 255),
        accent: Rgba::new(0x54, 0x6a, 0x28, 255),
        background: Rgba::new(0xff, 0xff, 0xff, 255),
        surface: Rgba::new(0xf0, 0xee, 0xe6, 255),
        border: Rgba::new(0xdc, 0xda, 0xd0, 255),
        dark: false,
    }
}

/// The drawing as SVG, with its size in CSS pixels. `em` is the font size of the text around it.
pub fn svg(kind: &str, src: &str, em: f32) -> Option<(String, f32, f32)> {
    let lang = lang(kind)?;
    let src = folio_formula::clean_source(lang, src);
    let (r, _) = folio_formula::render(lang, src, em, &palette(), None).ok()?;
    Some((r.svg, r.width, r.height))
}

/// The drawing as an opaque PNG on white, `scale` device pixels per SVG unit, with the SVG size.
pub fn png(kind: &str, src: &str, em: f32, scale: f32) -> Option<(Vec<u8>, f32, f32)> {
    let lang = lang(kind)?;
    let src = folio_formula::clean_source(lang, src);
    let pal = palette();
    let (r, bmp) = folio_formula::render(lang, src, em, &pal, Some(scale)).ok()?;
    let png = bmp?.flatten(pal.background).to_png()?;
    Some((png, r.width, r.height))
}
