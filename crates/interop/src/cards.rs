//! The gallery of a database as HTML: its cards, in their groups, with their pictures.

use folio_core::Block;
use folio_core::database::{Database, ViewType, cell_text, layout, place_in, view_rows};

use crate::export::PageLinks;
use crate::html::{esc, picture_tag};

/// `None`: the block is not a gallery.
pub(crate) fn html(b: &Block, links: &mut PageLinks) -> Option<String> {
    if b.kind != "database" || !b.text.contains("\"gallery\"") {
        return None;
    }
    let db = Database::parse_in(&b.text, place_in(&b.extra))?;
    let mut view = db.active_view().clone();
    if view.ty != ViewType::Gallery {
        return None;
    }
    if crate::panel::share(b).is_none() {
        view.filter = None;
    }
    let ctx = crate::table::now();
    let rows = view_rows(&db, &view, ctx, "");
    let image = view.gallery_image.as_deref().and_then(|p| db.property(p));
    let title = view.gallery_title.as_deref().and_then(|p| db.property(p)).unwrap_or(db.title_property());
    let props: Vec<_> = db.visible_properties(&view).into_iter().filter(|p| p.id != title.id && Some(&p.id) != image.map(|i| &i.id)).collect();
    let cards = |rows: &[usize], links: &mut PageLinks| {
        let mut h = format!("<div class=\"cards {}{}\">", view.card().stored(), if view.whole_picture { " whole" } else { "" });
        for &i in rows {
            let row = &db.rows[i];
            let picture = image.and_then(|p| crate::cell_files::picture_of(row.values.get(&p.id)?, p.ty)).and_then(|a| picture_tag(&a, links)).unwrap_or_default();
            h.push_str(&format!("<div class=\"item\">{picture}<p><strong>{}</strong></p>", esc(&cell_text(&db, row, title, ctx))));
            for p in &props {
                let text = cell_text(&db, row, p, ctx);
                if !text.trim().is_empty() {
                    h.push_str(&format!("<p>{}</p>", esc(&text)));
                }
            }
            h.push_str("</div>");
        }
        h.push_str("</div>");
        h
    };
    Some(match layout::sections(&db, &view, &rows, ctx) {
        None => cards(&rows, links),
        Some(all) => all.iter().filter(|s| !s.rows.is_empty()).map(|s| format!("<p><strong>{}</strong></p>{}", esc(&s.name), cards(&s.rows, links))).collect(),
    })
}
