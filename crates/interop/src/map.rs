//! The map view of a database in HTML and PDF: its pins over the outline of the world, as SVG.

use folio_core::database::map::{Camera, project};
use folio_core::database::{Database, view_rows};

use crate::chart::{Drawn, esc};

/// `None`: no row says where it is.
pub(crate) fn drawn(db: &Database, width: f32) -> Option<Drawn> {
    let ctx = crate::table::now();
    let v = db.active_view();
    let (pins, _) = db.pins(v, &view_rows(db, v, ctx, ""), ctx);
    if pins.is_empty() {
        return None;
    }
    let (w, h) = (width, (width * 0.55).clamp(180., 420.));
    let (fw, fh) = (f64::from(w), f64::from(h));
    let cam = Camera::fit(&pins.iter().filter_map(|p| p.place.at).collect::<Vec<_>>(), fw, fh);
    let mut o = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" font-family=\"'Inter Variable', Inter, system-ui, 'Segoe UI', sans-serif\"><rect width=\"{w}\" height=\"{h}\" fill=\"#eef2f2\"/><path fill=\"#fbfaf6\" stroke=\"#c9c8bd\" stroke-width=\".7\" d=\"");
    for r in cam.outlines(fw, fh) {
        for (i, p) in r.iter().enumerate() {
            o.push_str(&format!("{}{:.1} {:.1}", if i == 0 { "M" } else { "L" }, p.0, p.1));
        }
        o.push('Z');
    }
    o.push_str("\"/>");
    let mut says = Vec::new();
    let mut taken: Vec<(f64, f64)> = Vec::new();
    for p in &pins {
        let Some(at) = p.place.at else { continue };
        let (x, y) = cam.at(project(at.0, at.1), fw, fh);
        let name = Some(db.row_title(&db.rows[p.row])).filter(|t| !t.is_empty()).unwrap_or_else(|| p.place.label());
        o.push_str(&format!("<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"6\" fill=\"#5f7a3d\" stroke=\"#fff\" stroke-width=\"2\"/>"));
        if !taken.iter().any(|(a, b)| (a - x).abs() < 120. && (b - y).abs() < 16.) {
            taken.push((x, y));
            let short: String = name.chars().take(24).collect();
            o.push_str(&format!("<text x=\"{:.1}\" y=\"{:.1}\" font-size=\"11\" fill=\"#191a16\">{}</text>", x + 10., y + 4., esc(&short)));
        }
        says.push(name);
    }
    o.push_str("</svg>");
    Some(Drawn { svg: o, width: w, height: h, alt: says.join("; ") })
}

#[cfg(test)]
mod tests {
    use folio_core::database::{PropType, ViewType};
    use serde_json::json;

    use super::*;

    #[test]
    fn the_places_are_drawn() {
        let mut db = Database::empty();
        let p = db.add_property("Sitio", PropType::Place);
        db.add_view(ViewType::Map);
        assert!(drawn(&db, 680.).is_none());
        let title = db.title_property().id.clone();
        let rows = [("Uno & dos", (40.4168, -3.7038)), ("Lejos", (35.68, 139.69))];
        for (t, at) in rows {
            let place = folio_core::database::geo::Place::new(t, Some(at));
            db.add_row_with(&[(title.as_str(), json!(t)), (p.as_str(), json!(place.encode()))]);
        }
        let v = db.views.last().unwrap().id.clone();
        db.active_view_id = Some(v.clone());
        db.view_mut(&v).unwrap().map_by = Some(p);
        let d = drawn(&db, 680.).unwrap();
        assert!(d.svg.matches("<circle").count() == 2 && d.svg.contains("Uno &amp; dos") && d.alt == "Uno & dos; Lejos", "{}", d.alt);
    }
}
