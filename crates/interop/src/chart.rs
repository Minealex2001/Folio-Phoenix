//! The chart view of a database in HTML and PDF: the scene of `folio_core::database::chart`, as SVG.

use folio_core::Block;
use folio_core::database::chart::{self, Chart, Figures, Ink, Paint, Scene, Shape, Side};
use folio_core::database::{Ctx, ViewType, view_rows};

/// A chart to put in a page: in CSS pixels, with what it says for who does not see it.
pub struct Drawn {
    pub svg: String,
    pub width: f32,
    pub height: f32,
    pub alt: String,
}

/// Whether the view shown is a chart with something to draw: with nothing, what is written is its rows.
pub fn is_chart(b: &Block) -> bool {
    (b.text.contains("\"chart\"") || b.text.contains("\"map\"")) && drawn(b, 680.).is_some()
}

/// `None`: it is not a database, or it does not show a chart (or it has nothing to draw).
pub fn drawn(b: &Block, width: f32) -> Option<Drawn> {
    if b.kind != "database" {
        return None;
    }
    let db = crate::table::read(b)?;
    let v = db.active_view();
    if v.ty == ViewType::Map {
        return crate::map::drawn(&db, width);
    }
    if v.ty != ViewType::Chart {
        return None;
    }
    let now_ms = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    let ctx = Ctx { now_ms, offset_ms: 0 };
    let f = chart::read(&db, v, &view_rows(&db, v, ctx, ""), ctx);
    if f.is_empty() && v.chart.kind != chart::ChartKind::Number {
        return None;
    }
    let s = chart::scene(&f, &v.chart, width, Paint::PAPER);
    Some(Drawn { svg: svg(&s), width: s.width, height: s.height, alt: alt(&f, &v.chart) })
}

fn alt(f: &Figures, c: &Chart) -> String {
    let each: Vec<String> = f.groups.iter().enumerate().map(|(group, _)| f.tip(c, chart::At { group, serie: None })).collect();
    format!("{}: {}{}{}", f.says, f.say(f.total), if each.is_empty() { "" } else { ". " }, each.join("; "))
}

pub(crate) fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn svg(s: &Scene) -> String {
    let hex = |c: [u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    let ink = |i: Ink| match i {
        Ink::Strong => "#191a16".to_string(),
        Ink::Soft => "#5f6459".to_string(),
        Ink::Grid => "#e6e4da".to_string(),
        Ink::Is(c) => hex(c),
    };
    let path = |p: &[(f32, f32)], close: bool| {
        let mut d = String::new();
        for (i, q) in p.iter().enumerate() {
            d.push_str(&format!("{}{:.1} {:.1}", if i == 0 { "M" } else { "L" }, q.0, q.1));
        }
        if close {
            d.push('Z');
        }
        d
    };
    let (w, h) = (s.width.ceil(), s.height.ceil());
    let mut o = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" font-family=\"'Inter Variable', Inter, system-ui, 'Segoe UI', sans-serif\">");
    for x in &s.shapes {
        o.push_str(&match x {
            Shape::Slice { x, y, outer, inner, from, to, rgb, .. } => {
                let p: Vec<(f32, f32)> = Scene::outline(*outer, *inner, *from, *to, 2.5).into_iter().map(|q| (q.0 + x, q.1 + y)).collect();
                format!("<path d=\"{}\" fill=\"{}\"/>", path(&p, true), hex(*rgb))
            }
            Shape::Block { x, y, w, h, round: [a, b, c, d], rgb, .. } => format!(
                "<path d=\"M{:.1} {y:.1}H{:.1}Q{r:.1} {y:.1} {r:.1} {:.1}V{:.1}Q{r:.1} {u:.1} {:.1} {u:.1}H{:.1}Q{x:.1} {u:.1} {x:.1} {:.1}V{:.1}Q{x:.1} {y:.1} {:.1} {y:.1}Z\" fill=\"{}\"/>",
                x + a, x + w - b, y + b, y + h - c, x + w - c, x + d, y + h - d, y + a, x + a, hex(*rgb), r = x + w, u = y + h,
            ),
            Shape::Line { points, width, ink: i, dashed, .. } => {
                format!("<path d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{width}\" stroke-linejoin=\"round\"{}/>", path(points, false), ink(*i), if *dashed { " stroke-dasharray=\"6 4\"" } else { "" })
            }
            Shape::Area { points, base, rgb } => {
                let mut p = points.clone();
                if let (Some(a), Some(b)) = (points.first(), points.last()) {
                    p.extend([(b.0, *base), (a.0, *base)]);
                }
                format!("<path d=\"{}\" fill=\"{}\" fill-opacity=\".1\"/>", path(&p, true), hex(*rgb))
            }
            Shape::Dot { x, y, r, rgb, .. } => format!("<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"{r}\" fill=\"{}\" stroke=\"#fff\" stroke-width=\"2\"/>", hex(*rgb)),
            Shape::Text { x, y, text, size, serif, ink: i, side, .. } => format!(
                "<text x=\"{x:.1}\" y=\"{:.1}\" font-size=\"{size:.1}\" fill=\"{}\"{}{}>{}</text>",
                y + size * 0.36,
                ink(*i),
                match side {
                    Side::Left => "",
                    Side::Middle => " text-anchor=\"middle\"",
                    Side::Right => " text-anchor=\"end\"",
                },
                if *serif { " font-family=\"Georgia, 'Source Serif 4', serif\"" } else { "" },
                esc(text),
            ),
        });
    }
    o.push_str("</svg>");
    o
}

/// As pixels, for a PDF.
pub fn png(d: &Drawn, scale: f32) -> Option<Vec<u8>> {
    let r = folio_formula::Rendered { svg: d.svg.clone(), width: d.width, height: d.height, baseline: None };
    folio_formula::rasterize(&r, scale).ok()?.flatten(folio_formula::Rgba::new(255, 255, 255, 255)).to_png()
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::database::Database;

    #[test]
    fn a_chart_is_drawn_and_says_what_it_shows() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let mut db = Database::from_records(&s(&["Gasto", "Importe", "Etiqueta"]), &[s(&["Luz", "96.5", "Casa & jardín"]), s(&["Cine", "18", "Ocio"])]);
        let n = db.properties[1].id.clone();
        db.property_mut(&n).unwrap().unit = Some("€".into());
        let mut b = Block { id: "b".into(), kind: "database".into(), text: db.encode(), depth: 0, checked: None, extra: Default::default() };
        assert!(drawn(&b, 600.).is_none(), "a table is a table");
        db.add_view(ViewType::Chart);
        for kind in chart::ChartKind::ALL {
            let id = db.active_view().id.clone();
            db.view_mut(&id).unwrap().chart.kind = *kind;
            b.text = db.encode();
            let d = drawn(&b, 600.).unwrap();
            assert!(d.alt.starts_with("Suma de Importe: 114,50\u{a0}€"), "{}", d.alt);
            assert!(!d.svg.contains("Casa & jardín") && !d.svg.contains("NaN"), "{}", d.svg);
            assert!(png(&d, 2.).is_some_and(|p| p.starts_with(b"\x89PNG")), "{kind:?}");
        }
    }
}
