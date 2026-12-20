//! Mermaid with mermaid-rs-renderer: parse (with typed errors), lay out, write SVG in Folio's colours.

use folio_i18n::tr;
use mermaid_rs_renderer::{LayoutConfig, ParseError, Theme, compute_layout, parse_mermaid_strict, render_svg};

use crate::{Lang, MAX_MERMAID_BYTES, MAX_MERMAID_LINES, Palette, Problem, ProblemKind, Rendered, Rgba};

/// Font of the labels: the Inter Folio bundles (registered with the rasterizer, see `raster.rs`),
/// then the system's sans-serif for what Inter lacks.
pub(crate) const FONT_FAMILY: &str = "Inter, \"Segoe UI\", \"Helvetica Neue\", \"DejaVu Sans\", sans-serif";

/// The diagram keywords Mermaid has, with whether Folio draws them.
pub const DIAGRAM_TYPES: &[(&str, bool)] = &[
    ("flowchart", true),
    ("graph", true),
    ("sequenceDiagram", true),
    ("classDiagram", true),
    ("stateDiagram", true),
    ("stateDiagram-v2", true),
    ("erDiagram", true),
    ("pie", true),
    ("gantt", true),
    ("journey", true),
    ("gitGraph", true),
    ("mindmap", true),
    ("timeline", true),
    ("quadrantChart", true),
    ("xychart-beta", true),
    ("sankey-beta", true),
    ("requirementDiagram", true),
    ("C4Context", true),
    ("C4Container", true),
    ("C4Component", true),
    ("C4Dynamic", true),
    ("C4Deployment", true),
    ("block-beta", true),
    ("packet-beta", true),
    ("architecture-beta", true),
    ("kanban", true),
    ("radar-beta", true),
    ("treemap-beta", true),
    ("zenuml", true),
];

/// Folio's palette as a Mermaid theme: dark or light base, nodes on a raised surface, the accent
/// on the highlighted parts.
pub(crate) fn theme(pal: &Palette) -> Theme {
    let mut t = if pal.dark { Theme::dark() } else { Theme::modern() };
    let text = pal.text.hex();
    let muted = pal.muted.hex();
    let surface = pal.surface.hex();
    let border = pal.border.hex();
    let soft_accent = pal.surface.mix(pal.accent, 0.28).hex();
    let softer_accent = pal.surface.mix(pal.accent, 0.14).hex();
    t.font_family = FONT_FAMILY.into();
    t.font_size = 14.;
    t.primary_color = surface.clone();
    t.primary_text_color = text.clone();
    t.primary_border_color = pal.border.mix(pal.accent, 0.35).hex();
    t.line_color = muted.clone();
    t.secondary_color = softer_accent.clone();
    t.tertiary_color = pal.background.mix(pal.surface, 0.5).hex();
    t.edge_label_background = pal.background.hex();
    t.cluster_background = pal.background.mix(pal.surface, 0.55).hex();
    t.cluster_border = border.clone();
    t.background = "none".into();
    t.sequence_actor_fill = surface.clone();
    t.sequence_actor_border = t.primary_border_color.clone();
    t.sequence_actor_line = muted.clone();
    t.sequence_note_fill = soft_accent.clone();
    t.sequence_note_border = pal.accent.hex();
    t.sequence_activation_fill = softer_accent;
    t.sequence_activation_border = border;
    t.text_color = text.clone();
    t.pie_colors = pie_colors(pal);
    t.pie_title_text_color = text.clone();
    t.pie_section_text_color = text.clone();
    t.pie_legend_text_color = text;
    t.pie_stroke_color = pal.background.hex();
    t.pie_outer_stroke_color = pal.border.hex();
    t.pie_opacity = 1.0;
    t
}

/// Twelve slice colours: the accent first, then hues spread around it, toned for the theme.
fn pie_colors(pal: &Palette) -> [String; 12] {
    let base: [Rgba; 12] = [
        pal.accent,
        Rgba::new(0x6E, 0x9C, 0xC9, 255),
        Rgba::new(0xD0, 0x9A, 0x5B, 255),
        Rgba::new(0xA8, 0x7F, 0xC4, 255),
        Rgba::new(0xC9, 0x6E, 0x6E, 255),
        Rgba::new(0x5F, 0xAE, 0xA0, 255),
        Rgba::new(0xC9, 0xB8, 0x5B, 255),
        Rgba::new(0x8C, 0x95, 0xA8, 255),
        Rgba::new(0xD4, 0x7F, 0xA6, 255),
        Rgba::new(0x7F, 0xB0, 0x6E, 255),
        Rgba::new(0x6E, 0x7F, 0xC9, 255),
        Rgba::new(0xB0, 0x8C, 0x6E, 255),
    ];
    // Darker on the dark theme so the labels (theme text) stay readable on them.
    base.map(|c| if pal.dark { c.mix(pal.background, 0.35).hex() } else { c.mix(Rgba::new(255, 255, 255, 255), 0.25).hex() })
}

/// The first word of the diagram (after comments, blank lines and an init directive).
pub fn diagram_keyword(src: &str) -> Option<&str> {
    src.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("%%") && *l != "---")
        .and_then(|l| l.split(|c: char| c.is_whitespace() || c == ';').next())
}

fn spanish(e: &ParseError, src: &str) -> Problem {
    match e {
        ParseError::UnknownParticipant { name, line, .. } => {
            Problem::new(ProblemKind::Syntax, tr!("editor-formula-err-mm-undeclared", name = name.as_str())).at_line(src, *line, None)
        }
        ParseError::UnclosedSubgraph { opened_at } => Problem::new(ProblemKind::Syntax, tr!("editor-formula-err-mm-end")).at_line(src, *opened_at, None),
        ParseError::UnexpectedToken { line, col, found, expected } => {
            let known = diagram_keyword(src).is_some_and(|k| DIAGRAM_TYPES.iter().any(|(t, _)| t.eq_ignore_ascii_case(k)));
            if !known && *line <= 1 {
                let k = diagram_keyword(src).unwrap_or("");
                return Problem::new(ProblemKind::Unsupported, tr!("editor-formula-err-mm-unknown-type", kind = k)).at_line(src, 1, None);
            }
            let p = Problem::new(ProblemKind::Syntax, tr!("editor-formula-err-mm-unexpected", found = found.to_string(), expected = expected.to_string()));
            if *line <= 1 && *col <= 1 { p } else { p.at_line(src, *line, Some(*col)) }
        }
        ParseError::InvalidDirective { line, col, directive, reason } => {
            Problem::new(ProblemKind::Syntax, tr!("editor-formula-err-mm-directive", directive = directive.to_string(), reason = reason.to_string())).at_line(src, *line, Some(*col))
        }
        other => Problem::new(ProblemKind::Syntax, other.to_string()),
    }
}

pub(crate) fn render(src: &str, pal: &Palette) -> Result<Rendered, Problem> {
    let src = crate::clean_source(Lang::Mermaid, src);
    if src.trim().is_empty() {
        return Err(Problem::new(ProblemKind::Empty, tr!("editor-formula-err-mm-empty")));
    }
    if src.len() > MAX_MERMAID_BYTES || src.lines().count() > MAX_MERMAID_LINES {
        return Err(Problem::new(
            ProblemKind::TooBig,
            tr!("editor-formula-err-mm-big", kb = (MAX_MERMAID_BYTES / 1024) as i64, lines = MAX_MERMAID_LINES as i64),
        ));
    }
    let parsed = parse_mermaid_strict(src).map_err(|e| spanish(&e, src))?;
    let theme = theme(pal);
    let config = LayoutConfig::default();
    let layout = compute_layout(&parsed.graph, &theme, &config);
    let svg = render_svg(&layout, &theme, &config);
    let (svg, w, h) = sized(svg).ok_or_else(|| Problem::new(ProblemKind::Crashed, tr!("editor-formula-err-mm-no-size")))?;
    Ok(Rendered { svg, width: w, height: h, baseline: None })
}

/// The SVG with a root `width` and `height` in units: some diagram types write `width="100%"` and
/// only a `viewBox` (sized by a browser), which a rasterizer would read as 100 pixels.
fn sized(svg: String) -> Option<(String, f32, f32)> {
    if let Some((w, h)) = svg_size(&svg) {
        return Some((svg, w, h));
    }
    let end = svg.find('>')?;
    let head = &svg[..end];
    let vb = attr(head, "viewBox")?;
    let nums: Vec<f32> = vb.split(|c: char| c.is_whitespace() || c == ',').filter(|s| !s.is_empty()).filter_map(|s| s.parse().ok()).collect();
    let (w, h) = (*nums.get(2)?, *nums.get(3)?);
    if !(w > 0. && h > 0.) {
        return None;
    }
    let mut head = head.to_string();
    // Drop the relative width/height (and the max-width style); the real size goes in below.
    for name in ["width", "height", "style"] {
        let key = format!(" {name}=\"");
        if let Some(i) = head.find(&key) {
            let j = head[i + key.len()..].find('"')? + i + key.len() + 1;
            head.replace_range(i..j, "");
        }
    }
    let fixed = format!("{head} width=\"{w}\" height=\"{h}\"{}", &svg[end..]);
    Some((fixed, w, h))
}

fn attr<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    let i = head.find(&format!(" {name}=\""))? + name.len() + 3;
    let rest = &head[i..];
    Some(&rest[..rest.find('"')?])
}

/// `width` and `height` of the root `<svg>` element.
fn svg_size(svg: &str) -> Option<(f32, f32)> {
    let head = &svg[..svg.find('>')?];
    let num = |name: &str| -> Option<f32> { attr(head, name)?.trim_end_matches("px").parse().ok() };
    Some((num("width")?, num("height")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_a_flowchart_in_theme_colours() {
        let pal = Palette::dark_default();
        let r = render("flowchart TD\n  A[Inicio] --> B{¿Sí?}\n  B -->|no| C[Fin]", &pal).unwrap();
        assert!(r.width > 50. && r.height > 50.);
        assert!(r.svg.contains(&pal.surface.hex()), "nodes on the theme surface");
        assert!(!r.svg.contains("#FFFFFF\"/>"), "no white background");
    }

    #[test]
    fn unknown_types_and_errors_are_explained() {
        let pal = Palette::light_default();
        let e = render("notADiagram\n A-->B", &pal).unwrap_err();
        assert!(matches!(e.kind, ProblemKind::Unsupported | ProblemKind::Syntax), "{e:?}");
        let e = render("flowchart TD\n subgraph X\n A-->B\n", &pal).unwrap_err();
        assert_eq!(e.kind, ProblemKind::Syntax, "{e:?}");
        assert_eq!(e.line_col.map(|l| l.0), Some(2), "{e:?}");
        assert_eq!(diagram_keyword("%% hola\n\ngraph LR; A-->B"), Some("graph"));
    }
}
