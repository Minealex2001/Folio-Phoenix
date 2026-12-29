//! How the rows of a view are laid out: the groups of a table, a list or a gallery, what is worked out under its
//! columns, and the cards and their pictures.

use serde_json::Value;

use super::chart::{Agg, Step, Tall, bins, figure};
use super::model::{Database, PropType, Property, View, ViewType};
use super::query::resolve;
use super::value::Ctx;

/// Rows shown in a page before asking for more (and how many more each time).
pub const PAGE_ROWS: usize = 50;

/// A group of rows with something in common.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// As it is written in a row; empty, those without anything.
    pub key: String,
    pub name: String,
    pub rows: Vec<usize>,
    pub folded: bool,
}

/// What is worked out of a column.
#[derive(Clone, Debug, PartialEq)]
pub struct Total {
    pub prop: String,
    /// `Suma`.
    pub what: &'static str,
    pub value: String,
}

/// The size of a card, and of its picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Card {
    Small,
    Medium,
    Large,
}

impl Card {
    pub const ALL: [Card; 3] = [Card::Small, Card::Medium, Card::Large];

    pub fn stored(self) -> &'static str {
        match self {
            Card::Small => "small",
            Card::Medium => "medium",
            Card::Large => "large",
        }
    }

    pub fn from_stored(s: &str) -> Option<Card> {
        Card::ALL.into_iter().find(|c| c.stored() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Card::Small => Tall::Small.label(),
            Card::Medium => Tall::Medium.label(),
            Card::Large => Tall::Large.label(),
        }
    }

    /// The least it is wide.
    pub fn width(self) -> f32 {
        match self {
            Card::Small => 150.,
            Card::Medium => 210.,
            Card::Large => 300.,
        }
    }

    /// How tall its picture is.
    pub fn picture(self) -> f32 {
        match self {
            Card::Small => 90.,
            Card::Medium => 130.,
            Card::Large => 200.,
        }
    }

    /// How many go side by side in `w`.
    pub fn across(self, w: f32, gap: f32) -> usize {
        (((w + gap) / (self.width() + gap)) as usize).max(1)
    }
}

/// Whether the rows of a view of this type can go in groups.
pub fn groups(ty: ViewType) -> bool {
    matches!(ty, ViewType::Table | ViewType::List | ViewType::Gallery)
}

/// Whether rows can be put together by a property of this type.
pub fn groups_by(ty: PropType) -> bool {
    !matches!(ty, PropType::Files)
}

impl View {
    pub fn card(&self) -> Card {
        self.card_size.unwrap_or(match self.gallery_columns {
            ..=2 => Card::Large,
            3 | 4 => Card::Medium,
            _ => Card::Small,
        })
    }

    /// Fold a group, or unfold it.
    pub fn fold(&mut self, key: &str) {
        match self.folded.iter().position(|k| k == key) {
            Some(i) => drop(self.folded.remove(i)),
            None => self.folded.push(key.to_string()),
        }
    }

    pub fn total_of(&self, prop: &str) -> Option<Agg> {
        self.totals.iter().find(|(p, _)| p == prop).map(|(_, a)| *a)
    }

    pub fn set_total(&mut self, prop: &str, what: Option<Agg>) {
        self.totals.retain(|(p, _)| p != prop);
        self.totals.extend(what.map(|a| (prop.to_string(), a)));
    }
}

/// The groups of `rows` in `view`, if it has them: those of an option, in the order of the options; days, in that of the
/// calendar. A row with several options is in the group of each.
pub fn sections(db: &Database, view: &View, rows: &[usize], ctx: Ctx) -> Option<Vec<Section>> {
    let p = view.rows_by.as_deref().filter(|_| groups(view.ty)).and_then(|p| db.property(p))?;
    let mut all: Vec<Section> = bins(db, p, view.rows_step, false, rows, ctx)
        .into_iter()
        .filter(|b| !b.rows.is_empty())
        .map(|b| Section { folded: view.folded.contains(&b.key), key: b.key, name: b.name, rows: b.rows })
        .collect();
    if !view.hide_empty && matches!(p.ty, PropType::Select | PropType::MultiSelect) {
        for (n, o) in p.options.iter().enumerate() {
            if !all.iter().any(|s| s.key == *o) {
                let at = all.iter().position(|s| p.options.iter().position(|x| *x == s.key).is_none_or(|x| x > n)).unwrap_or(all.len());
                all.insert(at, Section { key: o.clone(), name: o.clone(), rows: Vec::new(), folded: view.folded.contains(o) });
            }
        }
    }
    // What has nothing goes last, wherever it was found.
    if let Some(i) = all.iter().position(|s| s.key.is_empty()) {
        let none = all.remove(i);
        all.push(none);
    }
    Some(all)
}

/// What a row added to the group `key` of `p` starts with (`None`: it is worked out, or nobody can know it).
pub fn value_for(p: &Property, key: &str) -> Option<Value> {
    if p.ty.is_computed() {
        return None;
    }
    Some(match p.ty {
        PropType::Checkbox => Value::Bool(key == super::value::display(&Value::Bool(true))),
        PropType::MultiSelect | PropType::Relation if key.is_empty() => Value::Array(Vec::new()),
        PropType::MultiSelect | PropType::Relation => Value::Array(vec![key.into()]),
        _ => key.into(),
    })
}

/// What a view works out of its columns.
pub fn totals(db: &Database, view: &View, rows: &[usize], ctx: Ctx) -> Vec<Total> {
    let mut out = Vec::new();
    for (id, agg) in &view.totals {
        let Some(p) = db.property(id).filter(|p| *agg == Agg::Count || agg.fits(p.ty)) else { continue };
        let vals: Vec<Value> = rows.iter().map(|&i| resolve(db, &db.rows[i], p, ctx).unwrap_or(Value::Null)).collect();
        out.push(Total { prop: id.clone(), what: agg.label(), value: figure(*agg, p, &vals) });
    }
    out
}

/// What can be worked out of a property: the rows there are, and what says something of its type.
pub fn totals_for(ty: PropType) -> impl Iterator<Item = Agg> {
    Agg::ALL.iter().copied().filter(move |a| *a == Agg::Count || a.fits(ty))
}

/// The step a view puts its dates together by, for the menus.
pub fn steps() -> &'static [Step] {
    Step::ALL
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTX: Ctx = Ctx { now_ms: 0, offset_ms: 0 };

    fn sample() -> Database {
        let mut db = Database::with_chart();
        let tag = db.properties[1].id.clone();
        db.properties[1].options = vec!["Casa".into(), "Viajes".into(), "Comida".into()];
        for (t, k, n) in [("Luz", "Casa", 40.5), ("Pan", "Comida", 3.), ("Agua", "Casa", 20.), ("Otro", "", 1.)] {
            db.add_row_with(&[("p_title", t.into()), (&tag, k.into()), ("p_amount", n.into())]);
        }
        let v = &mut db.views[0];
        v.ty = ViewType::Table;
        v.rows_by = Some(tag);
        db
    }

    #[test]
    fn rows_in_groups_go_by_the_options() {
        let mut db = sample();
        let rows: Vec<usize> = (0..4).collect();
        let of = |db: &Database| sections(db, &db.views[0], &rows, CTX).unwrap().into_iter().map(|s| (s.key, s.rows)).collect::<Vec<_>>();
        assert_eq!(of(&db), [("Casa".into(), vec![0, 2]), ("Viajes".into(), vec![]), ("Comida".into(), vec![1]), (String::new(), vec![3])]);
        db.views[0].hide_empty = true;
        db.views[0].fold("Casa");
        assert_eq!(of(&db).len(), 3);
        assert!(sections(&db, &db.views[0], &rows, CTX).unwrap()[0].folded);
        db.views[0].ty = ViewType::Calendar;
        assert!(sections(&db, &db.views[0], &rows, CTX).is_none());
    }

    #[test]
    fn a_column_has_its_sum_and_all_of_it_is_kept() {
        let mut db = sample();
        let v = &mut db.views[0];
        v.set_total("p_amount", Some(Agg::Sum));
        v.set_total("p_title", Some(Agg::Count));
        v.set_total("p_amount", Some(Agg::Max));
        (v.card_size, v.whole_picture, v.wrap, v.hide_empty, v.rows_step) = (Some(Card::Large), true, true, true, Step::Week);
        v.fold("Casa");
        let t = totals(&db, &db.views[0], &[0, 1, 2, 3], CTX);
        assert_eq!(t.iter().map(|t| t.value.as_str()).collect::<Vec<_>>(), ["4", "40,50"]);
        let back = Database::parse(&db.encode()).unwrap();
        assert_eq!(back.views[0], db.views[0]);
        // Nothing asked for, nothing written.
        let plain = Database::empty().encode();
        assert!(!plain.contains("rowsBy") && !plain.contains("totals") && !plain.contains("cardSize"));
    }

    #[test]
    fn cards_by_their_size() {
        let mut v = View::new("v", "G", ViewType::Gallery);
        assert_eq!(v.card(), Card::Medium);
        v.gallery_columns = 6;
        assert_eq!(v.card(), Card::Small);
        assert_eq!((Card::Medium.across(980., 12.), Card::Large.across(100., 12.)), (4, 1));
    }

    #[test]
    fn what_a_new_row_of_a_group_starts_with() {
        let p = |ty| Property::new("p", "P", ty);
        assert_eq!(value_for(&p(PropType::MultiSelect), "a"), Some(serde_json::json!(["a"])));
        assert_eq!(value_for(&p(PropType::Checkbox), "Sí"), Some(Value::Bool(true)));
        assert_eq!(value_for(&p(PropType::Date), "2026-12-01"), Some("2026-12-01".into()));
        assert_eq!(value_for(&p(PropType::Formula), "3"), None);
    }
}
