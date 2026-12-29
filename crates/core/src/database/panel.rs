//! A panel: a view that shows other views of the same database, in a grid of twelve columns. The views in it are views
//! as any other, that are not among the tabs; one fills its row from where the one before ends, and what does not fit
//! goes to the next row.

use serde_json::{Map, Value};

use super::model::new_id;
use super::model::{Database, View, ViewType};

/// The columns of the grid.
pub const GRID: u8 = 12;
/// The narrowest a view can be.
pub const NARROW: u8 = 3;

/// A view in a panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub view: String,
    /// Columns it takes, of [`GRID`].
    pub wide: u8,
    extra: Map<String, Value>,
}

impl Tile {
    pub fn new(view: &str, wide: u8) -> Self {
        Self { view: view.into(), wide: wide.clamp(NARROW, GRID), extra: Map::new() }
    }

    pub(super) fn all_from(v: Option<&Value>) -> Vec<Tile> {
        let one = |m: &Map<String, Value>| {
            let mut extra = m.clone();
            let view = extra.remove("view")?.as_str()?.to_string();
            let wide = extra.remove("wide").and_then(|w| w.as_f64()).map_or(GRID, |w| w.round().clamp(NARROW as f64, GRID as f64) as u8);
            Some(Tile { view, wide, extra })
        };
        v.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object).filter_map(one).collect()
    }

    pub(super) fn to_json(&self) -> Value {
        let mut m = self.extra.clone();
        m.insert("view".into(), self.view.clone().into());
        m.insert("wide".into(), self.wide.into());
        Value::Object(m)
    }
}

/// How wide a view starts: what is a figure or a ring needs little.
fn usual(v: &View) -> u8 {
    use super::chart::ChartKind as Kind;
    match (v.ty, v.chart.kind) {
        (ViewType::Chart, Kind::Number) => 4,
        (ViewType::Chart, _) => 6,
        _ => GRID,
    }
}

impl Database {
    /// The panel the view `id` is in.
    pub fn panel_of(&self, id: &str) -> Option<&View> {
        self.views.iter().find(|p| p.ty == ViewType::Panel && p.id != id && p.panel.iter().any(|t| t.view == id))
    }

    /// The views with a tab: those that are in no panel. Never empty.
    pub fn tabs(&self) -> Vec<&View> {
        let all: Vec<&View> = self.views.iter().filter(|v| self.panel_of(&v.id).is_none()).collect();
        if all.is_empty() { self.views.iter().take(1).collect() } else { all }
    }

    /// What a panel shows, row by row: each view with its columns. `narrow`: where there is no room, figures go in pairs
    /// and the rest alone.
    pub fn panel_rows(&self, panel: &str, narrow: bool) -> Vec<Vec<(u8, &View)>> {
        let mut rows: Vec<Vec<(u8, &View)>> = Vec::new();
        let mut left = 0;
        let tiles = self.view(panel).map(|p| p.panel.as_slice()).unwrap_or_default();
        // (a panel is never in another: one inside of the other would have no end)
        for (t, v) in tiles.iter().filter_map(|t| Some((t, self.view(&t.view)?))).filter(|(_, v)| v.ty != ViewType::Panel) {
            let wide = if !narrow { t.wide } else if usual(v) == 4 { GRID / 2 } else { GRID };
            if wide > left {
                rows.push(Vec::new());
                left = GRID;
            }
            left -= wide;
            rows.last_mut().expect("a row").push((wide, v));
        }
        for r in rows.iter_mut().filter(|r| narrow && r.len() == 1) {
            r[0].0 = GRID;
        }
        rows
    }

    /// A new view of `ty` at the end of a panel. Its id; the panel stays as the one shown.
    pub fn add_tile(&mut self, panel: &str, ty: ViewType) -> Option<String> {
        if ty == ViewType::Panel || self.view(panel)?.ty != ViewType::Panel {
            return None;
        }
        let was = self.active_view_id.clone();
        let id = self.add_view(ty);
        self.active_view_id = was;
        let tile = Tile::new(&id, usual(self.view(&id)?));
        self.view_mut(panel)?.panel.push(tile);
        Some(id)
    }

    /// Puts the view `id` of a panel before the one that is at `to` among the others.
    pub fn move_tile(&mut self, panel: &str, id: &str, to: usize) -> bool {
        let Some(p) = self.view_mut(panel) else { return false };
        let Some(from) = p.panel.iter().position(|t| t.view == id) else { return false };
        let t = p.panel.remove(from);
        let to = to.min(p.panel.len());
        p.panel.insert(to, t);
        from != to
    }

    /// How much of the panel a view takes. The one at its right gives or takes the difference, if it can: the row stays full.
    pub fn widen_tile(&mut self, panel: &str, id: &str, wide: u8) -> bool {
        let wide = wide.clamp(NARROW, GRID);
        let rows = self.panel_rows(panel, false);
        let next = rows.iter().find_map(|r| r.iter().skip_while(|t| t.1.id != id).nth(1)).map(|t| (t.1.id.clone(), t.0));
        let Some(p) = self.view_mut(panel) else { return false };
        let Some(t) = p.panel.iter_mut().find(|t| t.view == id) else { return false };
        let was = std::mem::replace(&mut t.wide, wide);
        if let Some((n, has)) = next
            && let Some(left) = (has + was).checked_sub(wide).filter(|l| (NARROW..=GRID).contains(l))
            && let Some(n) = p.panel.iter_mut().find(|t| t.view == n)
        {
            n.wide = left;
        }
        was != wide
    }

    /// The copy of a panel has copies of what is in it.
    pub(super) fn copy_tiles(&mut self, panel: &mut View) {
        for t in &mut panel.panel {
            let Some(mut v) = self.view(&t.view).cloned() else { continue };
            v.id = new_id("v");
            t.view = v.id.clone();
            self.views.push(v);
        }
    }

    /// What a new panel starts with, from the properties there are: how many rows, a chart, and the rows themselves.
    pub(super) fn fill_panel(&self, panel: &mut View) -> Vec<View> {
        use super::chart::{Agg, ChartKind as Kind};
        if !panel.panel.is_empty() {
            return Vec::new();
        }
        let make = |ty: ViewType, name: &str, f: &dyn Fn(&mut View)| {
            let mut v = View::new(&new_id("v"), name, ty);
            self.configure_view(&mut v);
            f(&mut v);
            v
        };
        let chart = ViewType::Chart.label();
        let mut out = vec![make(ViewType::Chart, Kind::Number.label(), &|v| (v.chart.kind, v.chart.agg, v.chart.y) = (Kind::Number, Agg::Count, None))];
        out.push(make(ViewType::Chart, chart, &|v| v.chart.kind = Kind::Donut));
        out.push(make(ViewType::Table, ViewType::Table.label(), &|_| ()));
        panel.panel = out.iter().zip([4, 8, GRID]).map(|(v, w)| Tile::new(&v.id, w)).collect();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wides(db: &Database, p: &str) -> Vec<Vec<u8>> {
        db.panel_rows(p, false).iter().map(|r| r.iter().map(|t| t.0).collect()).collect()
    }

    #[test]
    fn a_panel_holds_views_that_have_no_tab() {
        let mut db = Database::empty();
        let before = db.tabs().len();
        let p = db.add_view(ViewType::Panel);
        assert_eq!((db.tabs().len(), db.views.len(), db.active_view().ty), (before + 1, before + 4, ViewType::Panel));
        assert_eq!(wides(&db, &p), [vec![4, 8], vec![12]]);
        assert_eq!(db.panel_rows(&p, true).iter().map(|r| r[0].0).collect::<Vec<_>>(), [12, 12, 12]);
        let n = db.add_tile(&p, ViewType::Chart).unwrap();
        assert!(db.add_tile(&p, ViewType::Panel).is_none() && db.active_view().id == p);
        assert_eq!(wides(&db, &p), [vec![4, 8], vec![12], vec![6]]);
        assert!(db.move_tile(&p, &n, 0) && !db.move_tile(&p, &n, 0));
        assert_eq!(wides(&db, &p), [vec![6, 4], vec![8], vec![12]]);
        assert!(db.move_view(&n, 1) && db.panel_rows(&p, false)[0][1].1.id == n && db.move_view(&n, -1) && !db.move_view(&n, -1));
        // Its neighbour takes what it leaves, and gives it back.
        assert!(db.widen_tile(&p, &n, 1) && wides(&db, &p)[0] == [3, 7] && db.widen_tile(&p, &n, 6) && wides(&db, &p)[0] == [6, 4]);
        assert!(db.widen_tile(&p, &n, 9) && wides(&db, &p)[0] == [9] && db.widen_tile(&p, &n, 1) && db.panel_rows(&p, false)[0][0].0 == NARROW);
        // As it is kept, and back.
        let again = Database::parse(&db.encode()).unwrap();
        assert_eq!((wides(&again, &p), again.tabs().len()), (wides(&db, &p), before + 1));

        // A copy has its own; one taken away leaves the panel, and the panel takes its own with it.
        let q = db.duplicate_view(&p).unwrap();
        assert_eq!((db.views.len(), db.tabs().len()), (before + 10, before + 2));
        assert!(db.view(&q).unwrap().panel.iter().all(|t| t.view != n));
        assert!(db.delete_view(&n) && wides(&db, &p) == [vec![4, 8], vec![12]] && db.active_view().id == q);
        assert!(db.delete_view(&p) && db.delete_view(&q));
        assert_eq!(db.views.len(), before);
        assert!(db.panel_of(&db.active_view().id).is_none());
        // One that is no more is no panel's: what was in it goes with it.
        let p = db.add_view(ViewType::Panel);
        assert!(db.set_view_type(&p, ViewType::Table));
        assert_eq!(db.views.len(), before + 1);
    }
}
