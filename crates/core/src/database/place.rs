//! One database shown in several places (a linked view): the blocks are synced and say the same, rows and all, and each
//! place has its own views. A view of a place says it (`place`); the first database's own views say nothing.

use serde_json::{Map, Value};

use super::{Database, View, ViewType};

/// The place of a block, in its `extra`.
pub const PLACE: &str = "dbPlace";
/// The place of a view, in the view.
const VIEW_PLACE: &str = "place";
/// The active view of each place, in the database. As `activeViewId`, of each device.
pub const ACTIVE_IN: &str = "activeViewIn";

/// The views of the other places, kept while one of them is worked on.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Elsewhere {
    place: Option<String>,
    /// Those of the others, and where the ones of here go among them.
    views: Vec<View>,
    at: usize,
    /// The active view of the first database.
    active: Option<String>,
}

fn place_of(v: &View) -> Option<&str> {
    v.extra.get(VIEW_PLACE).and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// The place an `extra` says.
pub fn place_in(extra: &Map<String, Value>) -> Option<&str> {
    extra.get(PLACE).and_then(Value::as_str).filter(|s| !s.is_empty())
}

impl Database {
    /// As [`Database::parse`], with the views of `place` only; [`Database::encode`] writes all of them.
    pub fn parse_in(text: &str, place: Option<&str>) -> Option<Self> {
        let mut db = Self::parse(text)?;
        if place.is_none() && db.views.iter().all(|v| place_of(v).is_none()) {
            return Some(db);
        }
        let at = db.views.iter().position(|v| place_of(v) == place);
        let (mine, views): (Vec<View>, Vec<View>) = std::mem::take(&mut db.views).into_iter().partition(|v| place_of(v) == place);
        db.views = mine;
        if db.views.is_empty() {
            db.views.push(View::new(&format!("v_{}", place.unwrap_or("table")), ViewType::Table.label(), ViewType::Table));
        }
        let first = db.active_view_id.take();
        db.active_view_id = match place {
            Some(p) => db.extra.get(ACTIVE_IN).and_then(|a| a[p].as_str()).map(str::to_string),
            None => first.clone(),
        };
        db.elsewhere = Elsewhere { place: place.map(str::to_string), at: at.unwrap_or(views.len()), views, active: first };
        Some(db)
    }

    /// This view is of `place`.
    pub fn set_view_place(&mut self, i: usize, place: &str) {
        self.views[i].extra.insert(VIEW_PLACE.into(), place.into());
    }

    /// The views, the active one and the rest, as they are written.
    pub(super) fn all_places(&self) -> (Vec<View>, Option<String>, Map<String, Value>) {
        let e = &self.elsewhere;
        if *e == Elsewhere::default() {
            return (self.views.clone(), self.active_view_id.clone(), self.extra.clone());
        }
        let mut views = e.views.clone();
        let mut extra = self.extra.clone();
        let mine = self.views.iter().cloned().map(|mut v| {
            match &e.place {
                Some(p) => v.extra.insert(VIEW_PLACE.into(), p.clone().into()),
                None => v.extra.remove(VIEW_PLACE),
            };
            v
        });
        let at = e.at.min(views.len());
        views.splice(at..at, mine);
        let active = match &e.place {
            Some(p) => {
                if let Some(a) = &self.active_view_id {
                    let m = extra.entry(ACTIVE_IN).or_insert_with(|| Value::Object(Map::new()));
                    if !m.is_object() {
                        *m = Value::Object(Map::new());
                    }
                    m[p.as_str()] = a.clone().into();
                }
                e.active.clone()
            }
            None => self.active_view_id.clone(),
        };
        (views, active, extra)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(d: &Database) -> Vec<&str> {
        d.views.iter().map(|v| v.name.as_str()).collect()
    }

    #[test]
    fn each_place_has_its_views_and_the_rows_are_one() {
        let mut d = Database::empty();
        d.views = ["A", "B", "P1", "P2", "Q"].iter().map(|n| View::new(&format!("v_{n}"), n, ViewType::Table)).collect();
        d.active_view_id = Some("v_B".into());
        d.set_view_place(2, "p");
        d.set_view_place(3, "p");
        d.set_view_place(4, "q");
        let text = d.encode();
        assert_eq!(names(&Database::parse_in(&text, None).unwrap()), ["A", "B"]);
        assert_eq!(Database::parse_in(&text, None).unwrap().encode(), text, "reading does not change it");

        let mut p = Database::parse_in(&text, Some("p")).unwrap();
        assert_eq!((names(&p), p.active_view().name.as_str()), (vec!["P1", "P2"], "P1"));
        p.active_view_id = Some("v_P2".into());
        let row = p.add_row(None);
        let new = p.add_view(ViewType::Board);
        let text = p.encode();
        let first = Database::parse_in(&text, None).unwrap();
        assert_eq!((names(&first), first.active_view().name.as_str()), (vec!["A", "B"], "B"));
        assert!(first.row(&row).is_some());
        assert_eq!(names(&Database::parse_in(&text, Some("q")).unwrap()), ["Q"]);
        let p = Database::parse_in(&text, Some("p")).unwrap();
        assert_eq!((p.views.len(), &p.active_view().id), (3, &new));

        // A place nobody has said anything of: a table, and the others stay.
        let n = Database::parse_in(&text, Some("n")).unwrap();
        assert_eq!(n.views.len(), 1);
        assert_eq!(names(&Database::parse_in(&n.encode(), Some("q")).unwrap()), ["Q"]);
    }

    #[test]
    fn a_database_in_one_place_is_written_as_always() {
        let text = Database::empty().encode();
        assert_eq!(Database::parse_in(&text, None).unwrap().encode(), text);
        assert!(!text.contains("place") && !text.contains(ACTIVE_IN));
    }
}
