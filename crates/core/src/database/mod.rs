//! The `database` block: its data (schema v6 of the old app, kept key for key), the value of
//! each cell, formulas, rollups, filters, sorts and what each view shows. Pure: no GPUI, no
//! clock (the caller passes "now"), so all of it is tested here and shared by the app and the
//! exporters.

pub mod chart;
mod edit;
pub mod formula;
mod model;
mod place;
mod records;
pub mod query;
pub mod value;

pub use edit::{BarDrag, rename_in_formula, shift_date};
pub use model::*;
pub use place::{ACTIVE_IN, PLACE, place_in};
pub use query::{BoardColumn, Bar, no_value, rollup_ops, board_columns, cell_text, resolve, row_day, timeline_bars, view_rows};
pub use records::parse_human_date;
pub use value::Ctx;

/// A database as a plain table for exporting: the headers and the text of every cell, in the
/// order of the view shown (its visible properties and sorts; its filter is not applied, so
/// nothing is left out). Dates read as written (`YYYY-MM-DD`), checkboxes as "Sí"/"No".
pub fn export_table(db: &Database, ctx: Ctx) -> (Vec<String>, Vec<Vec<String>>) {
    let mut view = db.active_view().clone();
    view.filter = None;
    let props = db.visible_properties(&view);
    let head = props.iter().map(|p| p.name.clone()).collect();
    let rows = view_rows(db, &view, ctx, "")
        .into_iter()
        .map(|i| {
            let r = &db.rows[i];
            props
                .iter()
                .map(|p| match p.ty {
                    PropType::Date => match resolve(db, r, p, ctx) {
                        Ok(v) => value::display(&v),
                        Err(e) => format!("#Error: {e}"),
                    },
                    _ => cell_text(db, r, p, ctx),
                })
                .collect()
        })
        .collect();
    (head, rows)
}

#[cfg(test)]
mod tests;
