//! Changing one occurrence of a recurring series: only this one, this and the following ones, or all
//! of them. Pure functions over [`ItemData`]; the caller stores what they return.

use super::model::{ItemData, Wall};

/// Which part of a series a change applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Only the occurrence acted on: it leaves the series (an `EXDATE`) and becomes its own event.
    One,
    /// That occurrence and every later one: the series ends the day before, and a new series starts there.
    Following,
    /// The whole series.
    All,
}

/// What to store after a change to a series.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeriesEdit {
    /// The series as it must be stored; `None`: delete it (nothing of it is left).
    pub master: Option<ItemData>,
    /// A new event to create (the detached occurrence, or the new series from that day on); `None`: nothing.
    pub extra: Option<ItemData>,
}

/// Apply `changed` (the occurrence that originally started at `occ_start`, as it must now be: moved,
/// resized, retitled, with another rule…) to the series `master` with `scope`. With `Scope::All`, a move
/// shifts the whole series by the same amount (and its weekdays with it) and other fields replace the
/// series' own. `offset_at` as in [`super::expand`].
pub fn edit_occurrence(master: &ItemData, occ_start: Wall, changed: &ItemData, scope: Scope, offset_at: &dyn Fn(i64) -> i64) -> SeriesEdit {
    let _ = (master, occ_start, changed, scope, offset_at);
    unimplemented!()
}

/// Remove the occurrence that started at `occ_start` with `scope`.
pub fn delete_occurrence(master: &ItemData, occ_start: Wall, scope: Scope, offset_at: &dyn Fn(i64) -> i64) -> SeriesEdit {
    let _ = (master, occ_start, scope, offset_at);
    unimplemented!()
}
