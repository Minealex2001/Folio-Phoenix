//! LaTeX maths with RaTeX: parse, lay out, check the amount of drawing, write SVG.

use ratex_layout::LayoutOptions;
use ratex_types::color::Color;
use ratex_types::math_style::MathStyle;

use crate::{MAX_TEX_BYTES, Palette, Problem, ProblemKind, Rendered};

/// Padding around the formula, in SVG units (pixels at scale 1): room for antialiasing.
const PAD: f64 = 2.0;

/// The source without the `$…$`, `$$…$$`, `\[…\]` or `\(…\)` a user may have typed around it, and
/// the byte offset of what is left (to map parser positions back).
pub(crate) fn strip_delimiters(src: &str) -> (&str, usize) {
    let lead = src.len() - src.trim_start().len();
    let s = src.trim();
    for (open, close) in [("$$", "$$"), ("\\[", "\\]"), ("\\(", "\\)"), ("$", "$")] {
        if s.len() >= open.len() + close.len() && s.starts_with(open) && s.ends_with(close) {
            let inner = &s[open.len()..s.len() - close.len()];
            let inner_lead = inner.len() - inner.trim_start().len();
            return (inner.trim(), lead + open.len() + inner_lead);
        }
    }
    (s, lead)
}

fn color(c: crate::Rgba) -> Color {
    Color::rgb(c.r as f32 / 255., c.g as f32 / 255., c.b as f32 / 255.)
}

/// The parser's English messages, the common ones in Spanish.
fn spanish(msg: &str) -> String {
    let msg = msg.trim();
    // Messages with a detail: «prefix{detail}» → Spanish with the same detail.
    let with_detail: &[(&str, &str)] = &[
        ("Undefined control sequence: ", "Orden desconocida: "),
        ("No such environment: ", "Entorno desconocido: "),
        ("Unknown column alignment: ", "Alineación de columna desconocida: "),
        ("Invalid color: ", "Color no válido: "),
        ("Invalid unit: ", "Unidad no válida: "),
        ("Invalid size: ", "Tamaño no válido: "),
        ("Expected group after ", "Falta un argumento entre llaves después de "),
        ("Expected argument for ", "Falta el argumento de "),
        ("Mismatched ", "No casa: "),
    ];
    for (en, es) in with_detail {
        if let Some(rest) = msg.strip_prefix(en) {
            return format!("{es}{}", rest.trim_matches('\''));
        }
    }
    if let Some(rest) = msg.strip_prefix("Expected '")
        && let Some((want, got)) = rest.split_once("', got '")
    {
        let got = got.trim_end_matches('\'');
        return match (want, got) {
            ("}", "EOF") => "Falta una llave de cierre «}»".into(),
            ("EOF", "}") => "Sobra una llave de cierre «}»".into(),
            ("EOF", _) => format!("Sobra «{got}» al final"),
            (_, "EOF") => format!("La fórmula termina antes de tiempo: falta «{want}»"),
            _ => format!("Se esperaba «{want}» y hay «{got}»"),
        };
    }
    if let Some(rest) = msg.strip_prefix("Can't use function '")
        && let Some((f, mode)) = rest.split_once("' in ")
    {
        let mode = if mode.starts_with("text") { "en texto" } else { "en una fórmula" };
        return format!("{f} no se puede usar {mode}");
    }
    let plain: &[(&str, &str)] = &[
        ("Unexpected end of input", "La fórmula termina antes de tiempo (¿falta una llave «}»?)"),
        ("Extra }", "Sobra una llave de cierre «}»"),
        ("Expected \\right after \\left", "Falta \\right después de \\left"),
        ("Expected \\end after environment body", "Falta \\end para cerrar el entorno"),
        ("Expected ]", "Falta un corchete de cierre «]»"),
        ("Expected & or", "Falta \\end para cerrar el entorno (o un «&» o «\\\\» antes)"),
        ("Double superscript", "Dos superíndices seguidos: agrúpalos con llaves"),
        ("Double subscript", "Dos subíndices seguidos: agrúpalos con llaves"),
        ("Recursion limit exceeded", "La fórmula está anidada demasiado"),
        ("Too many expansions", "Demasiadas expansiones de macros (¿un bucle?)"),
    ];
    for (en, es) in plain {
        if msg.starts_with(en) {
            return (*es).to_string();
        }
    }
    format!("Error en la fórmula: {msg}")
}

pub(crate) fn render(src: &str, display: bool, em_px: f32, pal: &Palette) -> Result<Rendered, Problem> {
    if src.trim().is_empty() {
        return Err(Problem::new(ProblemKind::Empty, "Ecuación vacía: escribe LaTeX"));
    }
    if src.len() > MAX_TEX_BYTES {
        return Err(Problem::new(ProblemKind::TooBig, format!("La fórmula es demasiado larga para dibujarla (más de {} KB)", MAX_TEX_BYTES / 1024)));
    }
    let (body, offset) = strip_delimiters(src);
    if body.is_empty() {
        return Err(Problem::new(ProblemKind::Empty, "Ecuación vacía: escribe LaTeX"));
    }
    let nodes = ratex_parser::Parser::new(body).parse().map_err(|e| {
        let p = Problem::new(ProblemKind::Syntax, spanish(&e.message));
        match &e.loc {
            Some(loc) => p.at(src, offset + loc.start, loc.end.saturating_sub(loc.start).max(1)),
            None => p,
        }
    })?;
    let opts = LayoutOptions { style: if display { MathStyle::Display } else { MathStyle::Text }, color: color(pal.text), ..LayoutOptions::default() };
    let root = ratex_layout::layout(&nodes, &opts);
    ratex_layout::validate_layout(&root).map_err(|e| Problem::new(ProblemKind::TooBig, format!("La fórmula produce demasiado dibujo ({e})")))?;
    let list = ratex_layout::to_display_list(&root);
    let em = em_px.max(1.) as f64;
    let svg = ratex_svg::render_to_svg(&list, &ratex_svg::SvgOptions { font_size: em, padding: PAD, stroke_width: 1.5, embed_glyphs: true, font_dir: String::new() });
    let width = (list.width * em + 2. * PAD) as f32;
    let height = ((list.height + list.depth) * em + 2. * PAD) as f32;
    Ok(Rendered { svg, width, height, baseline: Some((list.height * em + PAD) as f32) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delimiters_are_stripped_and_offsets_kept() {
        assert_eq!(strip_delimiters("  $$ x^2 $$"), ("x^2", 5));
        assert_eq!(strip_delimiters("\\[a\\]"), ("a", 2));
        assert_eq!(strip_delimiters("a+b"), ("a+b", 0));
    }

    #[test]
    fn draws_and_points_at_errors() {
        let pal = Palette::dark_default();
        let r = render("E = mc^2", true, 20., &pal).unwrap();
        assert!(r.svg.starts_with("<svg") && r.width > 40. && r.height > 10.);
        let b = r.baseline.unwrap();
        assert!(b > 0. && b < r.height);
        let e = render("$$ a + \\foo{b} $$", true, 20., &pal).unwrap_err();
        assert_eq!(e.kind, ProblemKind::Syntax);
        let span = e.span.clone().unwrap();
        assert_eq!(&"$$ a + \\foo{b} $$"[span.start..span.start + 4], "\\foo", "{e:?}");
        assert_eq!(render("  ", true, 20., &pal).unwrap_err().kind, ProblemKind::Empty);
    }

    #[test]
    fn messages_are_in_spanish() {
        let pal = Palette::light_default();
        let msg = |src: &str| render(src, true, 20., &pal).unwrap_err().message;
        assert_eq!(msg("\\foo"), "Orden desconocida: \\foo");
        assert!(msg("\\frac{1}{2").starts_with("La fórmula termina antes de tiempo"), "{}", msg("\\frac{1}{2"));
        assert_eq!(msg("x^2^3"), "Dos superíndices seguidos: agrúpalos con llaves");
        assert_eq!(msg("a}"), "Sobra una llave de cierre «}»");
        assert_eq!(msg("\\begin{foo}x\\end{foo}"), "Entorno desconocido: foo");
        for src in ["\\left( x", "{x", "\\sqrt[3", "\\color{nada}{x}", "\\begin{matrix} a", "\\text{\\frac{1}{2}}"] {
            if let Err(e) = render(src, true, 20., &pal) {
                assert!(!e.message.contains("Expected") && !e.message.contains("Unexpected"), "{src}: {}", e.message);
            }
        }
    }
}
