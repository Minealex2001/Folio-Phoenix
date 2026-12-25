//! A canvas as SVG (export to a file, HTML and PDF). The look follows the editor: the same
//! outlines, connector paths, arrowheads, text placement and the theme colours in [`SvgStyle`].

use std::fmt::Write;

use super::geom::{self, EdgePath, Rect};
use super::{CanvasData, Node, NodeType, ShapeType, StrokeKind, dark_text_on, luminance, parse_hex};

/// Colours and font of an export (`#RRGGBB`).
#[derive(Clone, Debug, PartialEq)]
pub struct SvgStyle {
    /// Page colour behind the canvas (`None`: transparent).
    pub background: Option<String>,
    /// Fill of nodes without a colour of their own.
    pub node_fill: String,
    pub node_border: String,
    /// Text on nodes without a colour, frame titles, connector labels.
    pub text: String,
    /// Connectors without a colour.
    pub edge: String,
    pub frame_border: String,
    pub font_family: String,
    /// Inks this close to black are drawn in `text` (dark exports keep black ink visible).
    pub dark: bool,
}

impl Default for SvgStyle {
    /// A light page: what HTML and PDF exports use.
    fn default() -> Self {
        Self {
            background: Some("#FFFFFF".into()),
            node_fill: "#F6F7F5".into(),
            node_border: "#C9CEC7".into(),
            text: "#1F2420".into(),
            edge: "#5F6B63".into(),
            frame_border: "#9AA39C".into(),
            font_family: "Inter, 'Segoe UI', Helvetica, Arial, sans-serif".into(),
            dark: false,
        }
    }
}

/// Font size of node text and line height, in canvas units (the editor's).
pub const FONT: f64 = 14.;
pub const LINE: f64 = 19.;
/// Inner padding of text nodes.
pub const PAD: f64 = 10.;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn fmt(v: f64) -> String {
    let r = (v * 100.).round() / 100.;
    if r == r.trunc() { format!("{}", r as i64) } else { format!("{r}") }
}

/// Text wrapped to `width` canvas units, roughly (an average glyph is 0.55 of the font size).
pub fn wrap(text: &str, width: f64, font: f64) -> Vec<String> {
    let max = ((width / (font * 0.55)).floor() as usize).max(1);
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            let wl = word.chars().count();
            let ll = line.chars().count();
            if ll > 0 && ll + 1 + wl > max {
                out.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
            while line.chars().count() > max {
                let head: String = line.chars().take(max).collect();
                line = line.chars().skip(max).collect();
                out.push(head);
            }
        }
        out.push(line);
    }
    out
}

/// A colour the export can show: near-black inks become the text colour on dark exports.
fn ink(c: &str, style: &SvgStyle) -> String {
    match parse_hex(c) {
        Some((r, g, b, _)) if style.dark && luminance(r, g, b) < 0.03 => style.text.clone(),
        Some(_) => c.to_string(),
        None => "#000000".into(),
    }
}

fn opacity(c: &str) -> f32 {
    parse_hex(c).map(|(_, _, _, a)| a).unwrap_or(1.)
}

/// Six-digit colour for SVG attributes (`#AARRGGBB` loses its alpha, given separately).
fn rgb(c: &str) -> String {
    let h = c.trim().trim_start_matches('#');
    if h.len() == 8 { format!("#{}", &h[2..]) } else { c.to_string() }
}

fn poly(pts: &[(f64, f64)], ox: f64, oy: f64) -> String {
    pts.iter().map(|(x, y)| format!("{},{}", fmt(x + ox), fmt(y + oy))).collect::<Vec<_>>().join(" ")
}

fn path_d(p: &EdgePath, ox: f64, oy: f64) -> String {
    let q = |(x, y): (f64, f64)| format!("{} {}", fmt(x + ox), fmt(y + oy));
    match *p {
        EdgePath::Line { a, b } => format!("M {} L {}", q(a), q(b)),
        EdgePath::Quad { a, c, b } => format!("M {} Q {} {}", q(a), q(c), q(b)),
        EdgePath::Cubic { a, c1, c2, b } => format!("M {} C {} {} {}", q(a), q(c1), q(c2), q(b)),
    }
}

/// The canvas as an SVG document, cropped to its content with `pad` around it. `image` turns an
/// image node's address into an `href` (a `data:` URI) or `None` for a placeholder.
pub fn to_svg(d: &CanvasData, style: &SvgStyle, pad: f64, image: &dyn Fn(&str) -> Option<String>) -> String {
    let b = d.content_bounds().unwrap_or(Rect::new(0., 0., 320., 200.)).inflate(pad);
    // Frame titles sit above their frame.
    let b = if d.nodes.iter().any(|n| n.ty == NodeType::Frame && n.visible) { Rect::new(b.x, b.y - 24., b.w, b.h + 24.) } else { b };
    let (w, h) = (b.w.ceil().max(1.), b.h.ceil().max(1.));
    let (ox, oy) = (-b.x, -b.y);
    let mut s = String::new();
    let _ = writeln!(s, r#"<?xml version="1.0" encoding="UTF-8"?>"#);
    let _ = writeln!(
        s,
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{}" height="{}" viewBox="0 0 {} {}" font-family="{}" font-size="{}">"#,
        fmt(w),
        fmt(h),
        fmt(w),
        fmt(h),
        esc(&style.font_family),
        fmt(FONT)
    );
    if let Some(bg) = &style.background {
        let _ = writeln!(s, r#"<rect width="100%" height="100%" fill="{}"/>"#, esc(bg));
    }
    // Frames first (behind everything), then strokes and connectors, then the other nodes.
    for n in d.nodes.iter().filter(|n| n.visible && n.ty == NodeType::Frame) {
        node_svg(&mut s, n, style, ox, oy, image);
    }
    for st in &d.strokes {
        if st.points.is_empty() {
            continue;
        }
        let op = if st.kind == StrokeKind::Highlighter { 0.35 } else { opacity(&st.color) };
        for (w, pts) in st.runs() {
            let mut dd = format!("M {} {}", fmt(pts[0].x + ox), fmt(pts[0].y + oy));
            if pts.len() == 1 {
                dd.push_str(&format!(" L {} {}", fmt(pts[0].x + ox + 0.01), fmt(pts[0].y + oy)));
            }
            for p in pts.iter().skip(1) {
                let _ = write!(dd, " L {} {}", fmt(p.x + ox), fmt(p.y + oy));
            }
            let _ = writeln!(
                s,
                r#"<path d="{dd}" fill="none" stroke="{}" stroke-opacity="{}" stroke-width="{}" stroke-linecap="round" stroke-linejoin="round"/>"#,
                esc(&rgb(&ink(&st.color, style))),
                fmt(op as f64),
                fmt(w)
            );
        }
    }
    for (i, p) in geom::edge_paths(d) {
        let e = &d.edges[i];
        let col = rgb(&e.color.as_deref().map(|c| ink(c, style)).unwrap_or_else(|| style.edge.clone()));
        let _ = writeln!(s, r#"<path d="{}" fill="none" stroke="{}" stroke-width="1.8" stroke-linecap="round"/>"#, path_d(&p, ox, oy), esc(&col));
        let (start, end) = e.arrows();
        if end {
            let _ = writeln!(s, r#"<polygon points="{}" fill="{}"/>"#, poly(&p.arrowhead(10.), ox, oy), esc(&col));
        }
        if start {
            let _ = writeln!(s, r#"<polygon points="{}" fill="{}"/>"#, poly(&p.reversed().arrowhead(10.), ox, oy), esc(&col));
        }
        if !e.label.trim().is_empty() {
            let (mx, my) = p.midpoint();
            let tw = e.label.chars().count() as f64 * 12. * 0.55 + 10.;
            let _ = writeln!(
                s,
                r#"<rect x="{}" y="{}" width="{}" height="18" rx="4" fill="{}" fill-opacity="0.9"/><text x="{}" y="{}" font-size="12" text-anchor="middle" fill="{}">{}</text>"#,
                fmt(mx + ox - tw / 2.),
                fmt(my + oy - 9.),
                fmt(tw),
                esc(style.background.as_deref().unwrap_or(&style.node_fill)),
                fmt(mx + ox),
                fmt(my + oy + 4.),
                esc(&style.text),
                esc(e.label.trim())
            );
        }
    }
    for n in d.nodes.iter().filter(|n| n.visible && n.ty != NodeType::Frame) {
        node_svg(&mut s, n, style, ox, oy, image);
    }
    s.push_str("</svg>\n");
    s
}

/// Fill, border and text colours of a node.
pub fn node_colors<'a>(n: &'a Node, style: &'a SvgStyle) -> (String, f32, String) {
    match n.color.as_deref().and_then(|c| parse_hex(c).map(|p| (c, p))) {
        Some((c, (r, g, b, a))) => {
            let text = if dark_text_on(r, g, b, a) { if a < 0.12 { style.text.clone() } else { "#1F2420".into() } } else { "#FFFFFF".into() };
            (rgb(c), a, text)
        }
        None => (style.node_fill.clone(), 1., style.text.clone()),
    }
}

fn node_svg(s: &mut String, n: &Node, style: &SvgStyle, ox: f64, oy: f64, image: &dyn Fn(&str) -> Option<String>) {
    let r = n.rect();
    let (cx, cy) = r.center();
    let rot = if n.rotation != 0. { format!(r#" transform="rotate({} {} {})""#, fmt(n.rotation.to_degrees()), fmt(cx + ox), fmt(cy + oy)) } else { String::new() };
    let _ = write!(s, "<g{rot}>");
    let (x, y, w, h) = (r.x + ox, r.y + oy, r.w, r.h);
    let (fill, alpha, text_col) = node_colors(n, style);
    match &n.ty {
        NodeType::Frame => {
            let _ = write!(
                s,
                r#"<rect x="{}" y="{}" width="{}" height="{}" rx="10" fill="{}" fill-opacity="{}" stroke="{}" stroke-width="1.2" stroke-dasharray="6 4"/>"#,
                fmt(x),
                fmt(y),
                fmt(w),
                fmt(h),
                esc(&fill),
                fmt(if n.color.is_some() { alpha as f64 } else { 0. }),
                esc(&style.frame_border)
            );
            if !n.text.trim().is_empty() {
                let _ = write!(s, r#"<text x="{}" y="{}" font-size="12.5" font-weight="600" fill="{}">{}</text>"#, fmt(x + 2.), fmt(y - 8.), esc(&style.text), esc(n.text.trim()));
            }
        }
        NodeType::Image => {
            match n.image_url.as_deref().and_then(image) {
                Some(href) => {
                    let _ = write!(
                        s,
                        r#"<image x="{}" y="{}" width="{}" height="{}" preserveAspectRatio="xMidYMid slice" href="{}" xlink:href="{}"/>"#,
                        fmt(x),
                        fmt(y),
                        fmt(w),
                        fmt(h),
                        esc(&href),
                        esc(&href)
                    );
                }
                None => {
                    let _ = write!(
                        s,
                        r#"<rect x="{}" y="{}" width="{}" height="{}" rx="6" fill="{}" stroke="{}"/><text x="{}" y="{}" text-anchor="middle" font-size="12" fill="{}">Imagen</text>"#,
                        fmt(x),
                        fmt(y),
                        fmt(w),
                        fmt(h),
                        esc(&style.node_fill),
                        esc(&style.node_border),
                        fmt(x + w / 2.),
                        fmt(y + h / 2. + 4.),
                        esc(&style.text)
                    );
                }
            }
        }
        NodeType::Shape => {
            let outline = {
                let mut m = n.clone();
                m.rotation = 0.;
                geom::node_outline(&m)
            };
            let border = if n.color.is_some() { "#00000040".to_string() } else { style.node_border.clone() };
            let (bc, bo) = (rgb(&border), opacity(&border));
            match n.shape {
                ShapeType::Ellipse => {
                    let _ = write!(
                        s,
                        r#"<ellipse cx="{}" cy="{}" rx="{}" ry="{}" fill="{}" fill-opacity="{}" stroke="{}" stroke-opacity="{}" stroke-width="1.5"/>"#,
                        fmt(cx + ox),
                        fmt(cy + oy),
                        fmt(w / 2.),
                        fmt(h / 2.),
                        esc(&fill),
                        fmt(alpha as f64),
                        esc(&bc),
                        fmt(bo as f64)
                    );
                }
                _ => {
                    let _ = write!(
                        s,
                        r#"<polygon points="{}" fill="{}" fill-opacity="{}" stroke="{}" stroke-opacity="{}" stroke-width="1.5" stroke-linejoin="round"/>"#,
                        poly(&outline, ox, oy),
                        esc(&fill),
                        fmt(alpha as f64),
                        esc(&bc),
                        fmt(bo as f64)
                    );
                }
            }
            centered_text(s, n.shown_text(), x, y, w, h, &text_col, n);
        }
        _ => {
            let border = if n.color.is_some() { "#00000030".to_string() } else { style.node_border.clone() };
            let _ = write!(
                s,
                r#"<rect x="{}" y="{}" width="{}" height="{}" rx="8" fill="{}" fill-opacity="{}" stroke="{}" stroke-opacity="{}"/>"#,
                fmt(x),
                fmt(y),
                fmt(w),
                fmt(h),
                esc(&fill),
                fmt(alpha as f64),
                esc(&rgb(&border)),
                fmt(opacity(&border) as f64)
            );
            let lines = wrap(&n.card_text(), w - 2. * PAD, FONT);
            let max = (((h - 2. * PAD) / LINE).floor() as usize).max(1);
            let mut t = String::new();
            for (i, l) in lines.iter().take(max).enumerate() {
                let _ = write!(t, r#"<tspan x="{}" y="{}">{}</tspan>"#, fmt(x + PAD), fmt(y + PAD + FONT + i as f64 * LINE - 2.), esc(l));
            }
            if !t.is_empty() {
                let _ = write!(s, r#"<text fill="{}">{t}</text>"#, esc(&text_col));
            }
        }
    }
    s.push_str("</g>\n");
}

#[allow(clippy::too_many_arguments)]
fn centered_text(s: &mut String, text: &str, x: f64, y: f64, w: f64, h: f64, col: &str, n: &Node) {
    // Inside a diamond or a triangle the text has less room.
    let inner = match n.shape {
        ShapeType::Diamond | ShapeType::Triangle => w * 0.6,
        ShapeType::Ellipse => w * 0.75,
        _ => w - 2. * PAD,
    };
    let lines = wrap(text, inner, FONT);
    let max = (((h - 8.) / LINE).floor() as usize).max(1);
    let shown: Vec<&String> = lines.iter().take(max).collect();
    if shown.iter().all(|l| l.is_empty()) {
        return;
    }
    let total = shown.len() as f64 * LINE;
    let top = y + (h - total) / 2. + if n.shape == ShapeType::Triangle { h * 0.15 } else { 0. };
    let mut t = String::new();
    for (i, l) in shown.iter().enumerate() {
        let _ = write!(t, r#"<tspan x="{}" y="{}">{}</tspan>"#, fmt(x + w / 2.), fmt(top + FONT + i as f64 * LINE - 2.), esc(l));
    }
    let _ = write!(s, r#"<text text-anchor="middle" fill="{}">{t}</text>"#, esc(col));
}
