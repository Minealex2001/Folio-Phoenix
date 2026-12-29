//! The `database` block: a table of rows with typed properties and several views (table,
//! list, board, calendar, gallery, timeline). The data model (schema v6 of the old app, the
//! formulas, rollups, filters and sorts) is pure and lives in `folio_core::database`; this
//! module is the component and its place in the page.
//!
//! - `view.rs`: the component (state, editing, keyboard, header and toolbar).
//! - `table.rs`, `cards.rs` (list, gallery), `board.rs` (and the pointer drags), `calendar.rs`,
//!   `timeline.rs`: the views. `sheet.rs`: the row panel. `menus.rs`: every popover.
//! - `host.rs`: the page side (one component per block, writes, full screen).

pub(crate) mod around;
mod board;
mod calendar;
mod cards;
mod cells;
pub(crate) mod chart;
mod form;
mod groups;
pub mod host;
mod map;
pub(crate) mod media;
mod menus;
mod panel;
mod pick;
mod sheet;
mod table;
mod timeline;
pub(crate) mod ui;
pub mod view;

pub use media::DbHost;

use folio_core::database::{Ctx, Database, export_table};

use crate::model::{DocBlock, Kind};

/// Height of the block inside the page (it scrolls inside).
pub const BLOCK_H: f32 = 480.;

/// About how tall it is before it is laid out (the list measures it then): as tall as what it shows.
pub fn height(b: &DocBlock) -> f32 {
    use folio_core::database::{ViewType, layout::PAGE_ROWS};
    // (the text of a big table is not read just for this)
    let Some(db) = (b.source.len() < 200_000).then(|| Database::parse_in(&b.source, folio_core::database::place_in(&b.extra))).flatten() else { return BLOCK_H };
    let view = db.active_view();
    if view.ty == ViewType::Panel {
        let rows = db.panel_rows(&view.id, false);
        return 100. + rows.iter().map(|r| r.iter().map(|(_, v)| 60. + tall(&db, v, panel::ROWS)).fold(0., f32::max)).sum::<f32>();
    }
    tall(&db, view, PAGE_ROWS)
}

fn tall(db: &Database, view: &folio_core::database::View, first: usize) -> f32 {
    use folio_core::database::ViewType;
    let rows = db.rows.len().min(first) as f32;
    match view.ty {
        ViewType::Panel => 0.,
        ViewType::Chart => 330.,
        ViewType::Table | ViewType::List => 140. + rows * table::ROW_H,
        ViewType::Gallery => 60. + (rows / 4.).ceil().max(1.) * (view.card().picture() + 90.),
        ViewType::Board => 380.,
        ViewType::Calendar | ViewType::Timeline | ViewType::Map => BLOCK_H,
        ViewType::Form => 160. + db.questions(view).len() as f32 * 76.,
    }
}

pub fn is_database(b: &DocBlock) -> bool {
    matches!(&b.kind, Kind::Other(n) if &**n == "database")
}

fn now_ctx() -> Ctx {
    let c = crate::clock::Clock::now();
    Ctx { now_ms: c.now_ms, offset_ms: c.offset_ms }
}

/// The active view as a header and rows of text (for copying and the history preview).
pub fn table_of(source: &str) -> Option<(Vec<String>, Vec<Vec<String>>)> {
    let db = Database::parse(source)?;
    Some(export_table(&db, now_ctx()))
}

/// The block as a Markdown table (copying a selection of blocks).
pub fn copy_text(source: &str, pad: &str) -> String {
    let Some((head, rows)) = table_of(source) else { return String::new() };
    let esc = |s: &String| s.replace('\n', " ").replace('|', "\\|");
    let mut out = vec![format!("{pad}| {} |", head.iter().map(esc).collect::<Vec<_>>().join(" | ")), format!("{pad}|{}|", vec![" --- "; head.len()].join("|"))];
    for r in &rows {
        out.push(format!("{pad}| {} |", r.iter().map(esc).collect::<Vec<_>>().join(" | ")));
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_the_active_view_as_markdown() {
        let mut db = Database::empty();
        let title = db.title_property().id.clone();
        let r = db.add_row(None);
        db.set_value(&r, &title, serde_json::Value::String("Uno | dos".into()));
        let md = copy_text(&db.encode(), "");
        let lines: Vec<&str> = md.lines().collect();
        assert!(lines[0].starts_with("| Nombre |"), "{md}");
        assert!(lines[1].contains("---"));
        assert!(lines[2].contains("Uno \\| dos"), "{md}");
        assert_eq!(copy_text("no es json", ""), "");
    }
}
