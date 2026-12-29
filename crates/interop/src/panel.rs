//! A panel of a database going out of Folio: each view it shows as a database of its own that shows only that one.

use folio_core::Block;
use folio_core::database::panel::GRID;
use folio_core::database::{TITLE, ViewType};
use serde_json::json;

/// In a block made here: the columns of the panel it takes.
const WIDE: &str = "panelWide";
/// And the block it was.
pub(crate) const OF: &str = "panelOf";

/// The views of the panel `b` shows, row by row, with the columns each takes. `None`: it does not show a panel.
pub(crate) fn rows(b: &Block) -> Option<Vec<Vec<(u8, Block)>>> {
    if b.kind != "database" || !b.text.contains("\"dashboard\"") {
        return None;
    }
    let db = crate::table::read(b)?;
    let v = db.active_view();
    if v.ty != ViewType::Panel {
        return None;
    }
    let one = |wide: u8, view: &str, name: &str| {
        let mut db = db.clone();
        db.active_view_id = Some(view.to_string());
        let mut extra = b.extra.clone();
        extra.insert(TITLE.into(), json!(name));
        extra.insert(WIDE.into(), json!(wide));
        extra.insert(OF.into(), json!(b.id));
        (wide, Block { id: String::new(), kind: b.kind.clone(), text: db.encode(), depth: 0, checked: None, extra })
    };
    Some(db.panel_rows(&v.id, false).into_iter().map(|r| r.into_iter().map(|(w, v)| one(w, &v.id, &v.name)).collect()).collect())
}

/// What of the width of the page `b` takes, if it is a view of a panel. (Those keep their filter: the same rows are in others
/// of the panel; a view alone goes out with all of its rows.)
pub(crate) fn share(b: &Block) -> Option<f32> {
    b.extra.get(WIDE).and_then(|w| w.as_f64()).map(|w| w as f32 / GRID as f32)
}
