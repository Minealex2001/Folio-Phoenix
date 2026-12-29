//! The `database` block: its data (schema v6 of the old app, kept key for key), the value of
//! each cell, formulas, rollups, filters, sorts and what each view shows. Pure: no GPUI, no
//! clock (the caller passes "now"), so all of it is tested here and shared by the app and the
//! exporters.

pub mod around;
pub mod chart;
mod edit;
pub mod filter;
pub mod form;
pub mod formula;
pub mod geo;
pub mod layout;
pub mod map;

/// What a block says of itself: the name its database has where it is shown.
pub const TITLE: &str = "title";
mod model;
pub mod panel;
mod place;
mod records;
pub mod query;
pub mod rollup;
pub mod stamp;
pub mod value;

pub use edit::{BarDrag, rename_in_formula, shift_date};
pub use layout::{Card, Section};
pub use model::*;
pub use panel::Tile;
pub use place::{ACTIVE_IN, PLACE, place_in};
pub use query::{BoardColumn, Bar, no_value, computed, id_text, row_days, board_columns, cell_text, resolve, row_day, timeline_bars, view_rows};
pub use around::{Around, LOCAL, Echo, Linked, EMAILS, ME, Scope};
pub use records::parse_human_date;
pub use rollup::{rollup_fits, rollup_ops, unit_of};
pub use value::{Ctx, When};

/// A database as a plain table for exporting: the headers and the text of every cell, in the
/// order of the view shown (its visible properties and sorts; its filter is not applied, so
/// nothing is left out). Dates read as written (`YYYY-MM-DD`), checkboxes as "Sí"/"No".
pub fn export_table(db: &Database, ctx: Ctx) -> (Vec<String>, Vec<Vec<String>>) {
    let mut view = db.active_view().clone();
    view.filter = None;
    let rows = view_rows(db, &view, ctx, "");
    let head = db.visible_properties(&view).iter().map(|p| p.name.clone()).collect();
    (head, export_rows(db, &rows, ctx))
}

/// Some rows of the active view as text, with its columns.
pub fn export_rows(db: &Database, rows: &[usize], ctx: Ctx) -> Vec<Vec<String>> {
    let props = db.visible_properties(db.active_view());
    rows.iter()
        .map(|&i| {
            let r = &db.rows[i];
            props
                .iter()
                .map(|p| match p.ty {
                    PropType::Date | PropType::CreatedTime | PropType::EditedTime => match resolve(db, r, p, ctx) {
                        Ok(v) => value::display(&v),
                        Err(e) => format!("#Error: {e}"),
                    },
                    _ => cell_text(db, r, p, ctx),
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_more;
